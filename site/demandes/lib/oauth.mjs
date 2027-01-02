// Connexion d'un assistant IA au site (OAuth 2.1, ce qu'attendent Claude et la norme MCP) :
// l'assistant s'inscrit, la page demande le mot de passe puis l'accord, et l'assistant reçoit un accès qu'on peut lui retirer.
import crypto from 'node:crypto';

const sha = (x) => crypto.createHash('sha256').update(x).digest('base64url');
const hasard = (n = 32) => crypto.randomBytes(n).toString('base64url');
const egal = (a, b) => crypto.timingSafeEqual(Buffer.from(sha(String(a))), Buffer.from(sha(String(b))));
const DUREE = 3600, CODE = 120e3, GRACE = 10 * 60e3;
const SITES = ['claude.ai', 'claude.com'];
const local = (u) => u.protocol === 'http:' && ['localhost', '127.0.0.1', '[::1]'].includes(u.hostname);
/** Où l'assistant peut ramener la personne : les sites connus, ou un programme sur son ordinateur (Claude Code). */
export const retourPermis = (r) => { if (typeof r !== 'string' || r.length > 500 || !URL.canParse(r)) return false; const u = new URL(r); return !u.hash && !u.username && (local(u) || (u.protocol === 'https:' && !u.port && SITES.includes(u.hostname))); };
// Un programme local change de port à chaque fois : le port ne compte pas.
const memeRetour = (a, b) => { if (a === b) return true; const x = new URL(a), y = new URL(b); return local(x) && local(y) && x.hostname === y.hostname && x.pathname === y.pathname && x.search === y.search; };
export const nomRetour = (r) => { const u = new URL(r); return local(u) ? 'un programme sur cet ordinateur' : u.hostname.replace('claude.com', 'claude.ai'); };

/** `cle(usage)` donne des clés de signature ; `connexions(f)` lit la liste des assistants reliés, et l'enregistre si `f` la change. */
export function ouvrirOauth({ site, cle, connexions }) {
  const signer = (usage, x) => crypto.createHmac('sha256', cle(usage)).update(x).digest('base64url');
  const codes = new Map(), ressource = `${site}/mcp`;
  const erreur = (error, error_description) => ({ code: 400, corps: { error, error_description } });

  function client(id) {
    const [x, s] = String(id ?? '').split('.');
    if (!s || !egal(s, signer('client', x))) return null;
    return JSON.parse(Buffer.from(x, 'base64url').toString());
  }
  function donner(c, secret) {
    const fin = Math.floor(Date.now() / 1000) + DUREE, x = `${c}.${fin}`;
    return { code: 200, corps: { access_token: `${x}.${signer('acces', x)}`, token_type: 'Bearer', expires_in: DUREE, refresh_token: `${c}.${secret}`, scope: 'lueur' } };
  }
  return {
    ressource,
    infosRessource: () => ({ resource: ressource, authorization_servers: [site], scopes_supported: ['lueur'], bearer_methods_supported: ['header'], resource_name: 'Lueur, demandes' }),
    infosServeur: () => ({
      issuer: site, authorization_endpoint: `${site}/oauth/autoriser`, token_endpoint: `${site}/oauth/jeton`, registration_endpoint: `${site}/oauth/inscription`,
      response_types_supported: ['code'], grant_types_supported: ['authorization_code', 'refresh_token'], code_challenge_methods_supported: ['S256'], token_endpoint_auth_methods_supported: ['none'], scopes_supported: ['lueur'], authorization_response_iss_parameter_supported: true,
    }),
    /** L'identité rendue contient, signées, les adresses de retour : rien n'est enregistré, une inscription ne remplit pas le disque. */
    inscrire(x) {
      const r = x?.redirect_uris;
      if (!Array.isArray(r) || !r.length || r.length > 5 || !r.every(retourPermis)) return erreur('invalid_redirect_uri', 'adresse de retour refusée');
      const p = Buffer.from(JSON.stringify({ r })).toString('base64url');
      return { code: 201, corps: { client_id: `${p}.${signer('client', p)}`, client_id_issued_at: Math.floor(Date.now() / 1000), redirect_uris: r, grant_types: ['authorization_code', 'refresh_token'], response_types: ['code'], token_endpoint_auth_method: 'none', scope: 'lueur', ...(typeof x.client_name === 'string' && { client_name: x.client_name.slice(0, 80) }) } };
    },
    /** Contrôle une demande d'accès. `fatale` : à montrer ici, sans renvoyer vers une adresse douteuse. */
    demande(q) {
      const c = client(q.get('client_id')), retour = q.get('redirect_uri') ?? c?.r[0];
      if (!c || !retourPermis(retour) || !c.r.some((r) => memeRetour(r, retour))) return { fatale: 'Cette demande de connexion n’est pas valable. Recommence depuis ton assistant.' };
      const d = { client: q.get('client_id'), retour, defi: q.get('code_challenge'), etat: q.get('state') };
      if (q.get('response_type') !== 'code') return { ...d, erreur: 'unsupported_response_type' };
      if (!/^[\w-]{43}$/.test(d.defi ?? '') || q.get('code_challenge_method') !== 'S256') return { ...d, erreur: 'invalid_request' };
      if (q.has('resource') && q.get('resource').replace(/\/$/, '') !== ressource) return { ...d, erreur: 'invalid_target' };
      return d;
    },
    versRetour(d, x) {
      const u = new URL(d.retour);
      for (const [k, v] of Object.entries({ ...x, state: d.etat, iss: site })) if (v != null) u.searchParams.set(k, v);
      return u.href;
    },
    accorder(d) {
      for (const [k, v] of codes) if (v.fin < Date.now()) codes.delete(k);
      const code = hasard();
      codes.set(sha(code), { client: d.client, retour: d.retour, defi: d.defi, fin: Date.now() + CODE });
      return code;
    },
    jeton(q) {
      if (q.get('grant_type') === 'authorization_code') {
        const k = sha(q.get('code') ?? ''), c = codes.get(k);
        if (!c || c.fin < Date.now()) return erreur('invalid_grant', 'code inconnu ou périmé');
        // un code présenté deux fois a fui : l'accès qu'il a donné est retiré
        if (c.connexion) { connexions((l) => l.filter((x) => x.id !== c.connexion)); codes.delete(k); return erreur('invalid_grant', 'code déjà utilisé'); }
        if (c.client !== q.get('client_id') || c.retour !== (q.get('redirect_uri') ?? c.retour) || sha(q.get('code_verifier') ?? '') !== c.defi) { codes.delete(k); return erreur('invalid_grant', 'code refusé'); }
        const secret = hasard(), id = hasard(9).replace(/\W/g, 'x'), le = new Date().toISOString();
        connexions((l) => [...l, { id, nom: nomRetour(c.retour), creeLe: le, vuLe: le, client: sha(c.client), jeton: signer('retour', secret) }].slice(-20));
        c.connexion = id;
        return donner(id, secret);
      }
      if (q.get('grant_type') !== 'refresh_token') return erreur('unsupported_grant_type');
      const [id, secret] = String(q.get('refresh_token') ?? '').split('.'), vu = signer('retour', secret ?? ''), suivant = hasard();
      let ok = false;
      connexions((l) => l.flatMap((x) => {
        if (x.id !== id || (q.get('client_id') && x.client !== sha(q.get('client_id')))) return [x];
        const actuel = egal(vu, x.jeton), dernier = !actuel && x.ancien && egal(vu, x.ancien);
        if (dernier && Date.now() - Date.parse(x.ancienLe) > GRACE) return []; // un vieux jeton rejoué : accès retiré
        if (!actuel && !dernier) return [x];
        ok = true;
        // l'ancien reste bon dix minutes : la réponse a pu se perdre en route
        return [{ ...x, jeton: signer('retour', suivant), ...(actuel && { ancien: x.jeton, ancienLe: new Date().toISOString() }) }];
      }));
      return ok ? donner(id, suivant) : erreur('invalid_grant', 'accès retiré ou périmé');
    },
    /** L'assistant qui présente un accès valable, ou null. */
    porteur(req) {
      const [id, fin, s] = (/^Bearer (.+)$/i.exec(req.headers.authorization ?? '')?.[1] ?? '').split('.');
      if (!s || !egal(s, signer('acces', `${id}.${fin}`)) || Number(fin) * 1000 < Date.now()) return null;
      const c = connexions().find((x) => x.id === id);
      if (c && Date.now() - Date.parse(c.vuLe) > 600e3) connexions((l) => l.map((x) => (x.id === id ? { ...x, vuLe: new Date().toISOString() } : x)));
      return c ?? null;
    },
    lister: () => connexions().map(({ id, nom, creeLe, vuLe }) => ({ id, nom, creeLe, vuLe })),
    retirer: (id) => { connexions((l) => l.filter((x) => x.id !== id)); },
  };
}
