// Les demandes envoyées depuis Lueur : envoi et suivi (ouverts à tous), page de l'auteur et connecteur (protégés).
//   node serveur.mjs                                  écoute sur le port 8080
//   node serveur.mjs liste                            affiche les demandes ouvertes
//   node serveur.mjs mot-de-passe < fichier           écrit acces.json à partir d'un mot de passe
// Sans acces.json, la page de l'auteur et le connecteur restent fermés ; l'envoi marche quand même.
// Aucun journal des visites, aucune adresse IP gardée : elle ne sert qu'à freiner les abus, en mémoire.
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { nouvelAcces, ouvrirAcces } from './lib/acces.mjs';
import { GENRES, Refus, STATUTS, ouvrirMagasin } from './lib/magasin.mjs';
import { repondreMcp } from './lib/mcp.mjs';
import { nomRetour, ouvrirOauth } from './lib/oauth.mjs';

const SITE = new URL(process.env.SITE_URL ?? 'https://lueur.legeones.fr');
const DONNEES = process.env.DONNEES ?? '/demandes', MODELES = process.env.BASE_MODELES ?? '';
const ACCES = path.join(DONNEES, 'acces.json');

if (process.argv[2] === 'mot-de-passe') {
  const mdp = fs.readFileSync(0, 'utf8').trim();
  if (mdp.length < 12) throw new Error('mot de passe trop court');
  fs.writeFileSync(ACCES, JSON.stringify(await nouvelAcces(mdp)), { mode: 0o600 });
  console.log('Mot de passe enregistré. Redémarre le service pour qu’il serve.');
  process.exit();
}
const magasin = ouvrirMagasin(DONNEES);
if (process.argv[2] === 'liste') {
  const l = magasin.lister(false);
  for (const d of l) console.log(`${d.id}  ${STATUTS[d.statut]}  ${GENRES[d.genre]}  ${d.creee.slice(0, 10)}\n    ${d.description.replace(/\n/g, '\n    ')}`);
  if (!l.length) console.log('Aucune demande ouverte.');
  process.exit();
}
const acces = fs.existsSync(ACCES) ? ouvrirAcces(JSON.parse(fs.readFileSync(ACCES, 'utf8'))) : null;
const oauth = acces && ouvrirOauth({ site: SITE.origin, cle: acces.cle, connexions: magasin.connexions });

// par adresse : nombre d'envois permis, et sur combien de secondes
const FREINS = { '/api/demandes': [5, 3600], '/api/demandes/message': [10, 3600], '/api/demandes/suivi': [60, 3600], '/api/demandes/retrait': [20, 3600], oauth: [60, 3600] };
const vus = new Map();
function frein(quoi, ip) {
  const [permis, duree] = FREINS[quoi], k = `${quoi} ${ip}`, t = Date.now();
  if (vus.size > 20000) vus.clear();
  const l = (vus.get(k) ?? []).filter((x) => t - x < duree * 1000);
  if (l.length >= permis) throw new Refus(429, 'trop d’envois, réessaie plus tard');
  vus.set(k, [...l, t]);
}

const html = (x) => String(x).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const CSP = "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";
const json = (rep, code, x, plus = {}) => { rep.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', ...plus }); rep.end(x === undefined ? undefined : JSON.stringify(x)); };
function page(rep, code, titre, contenu, csp = CSP) {
  rep.writeHead(code, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store', 'X-Robots-Tag': 'noindex', 'Referrer-Policy': 'same-origin', 'Content-Security-Policy': csp });
  rep.end(`<!doctype html><html lang="fr"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>${html(titre)}</title><link rel="stylesheet" href="/demandes/style.css"></head><body><main>${contenu}</main></body></html>`);
}
const vers = (rep, ou, plus = {}) => { rep.writeHead(303, { Location: ou, 'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer', ...plus }); rep.end(); };
function corps(req, max) {
  return new Promise((ok, non) => {
    const m = []; let n = 0;
    req.on('data', (b) => { n += b.length; if (n > max) { req.pause(); non(new Refus(413, 'envoi trop lourd')); } else m.push(b); });
    req.on('end', () => ok(Buffer.concat(m).toString()));
    req.on('error', non);
  });
}
async function lireJson(req, max) { const t = await corps(req, max); try { return JSON.parse(t); } catch { throw new Refus(400, 'JSON illisible'); } }

const porte = (suite, mot = '') => `<h1>Demandes de Lueur</h1>${mot && `<p class="alerte">${html(mot)}</p>`}<form method="post" action="/demandes/connexion"><input type="hidden" name="suite" value="${html(suite)}"><label>Mot de passe<input type="password" name="mdp" autocomplete="current-password" required autofocus></label><button>Entrer</button></form>`;
const pastille = (s) => `<span class="etat ${s}">${STATUTS[s]}</span>`;
function liste(toutes) {
  const l = magasin.lister(toutes), c = oauth.lister();
  return `<header><h1>Demandes</h1><form method="post" action="/demandes/sortir"><button class="leger">Se déconnecter</button></form></header>
<p>${toutes ? '<a href="/demandes">Seulement les ouvertes</a>' : '<a href="/demandes?toutes">Voir aussi les closes</a>'}</p>
${l.length ? l.toReversed().map((d) => `<a class="carte" href="/demandes/${d.id}"><strong>${GENRES[d.genre]}</strong> ${pastille(d.statut)}<small>${d.id} · ${d.creee.slice(0, 10)} · Lueur ${html(d.lueur)}</small><span>${html(d.description.slice(0, 220))}</span></a>`).join('') : '<p class="vide">Aucune demande ouverte.</p>'}
<h2>Claude</h2><p>Connecteur à ajouter dans Claude : <code>${oauth.ressource}</code></p>
${c.map((x) => `<form class="ligne" method="post" action="/demandes/connexions/retirer"><span>${html(x.nom)}, relié le ${x.creeLe.slice(0, 10)}, vu le ${x.vuLe.slice(0, 10)}</span><button class="leger" name="id" value="${html(x.id)}">Retirer l’accès</button></form>`).join('') || '<p class="vide">Aucun assistant relié.</p>'}`;
}
function une(d) {
  return `<p><a href="/demandes">Toutes les demandes</a></p><header><h1>${GENRES[d.genre]}</h1>${pastille(d.statut)}</header>
<p><small>${d.id} · ${d.creee.slice(0, 16).replace('T', ' ')} · Lueur ${html(d.lueur)} · ${d.langue === 'en' ? 'en anglais' : 'en français'} · ${d.essais ? 'veut bien essayer' : 'pas d’essai proposé'}</small></p>
<pre>${html(d.description)}</pre><details open><summary>Détails relevés par Lueur</summary><pre>${html(d.details)}</pre></details>
${d.messages.map((m) => `<section class="${m.de}"><small>${m.de === 'lueur' ? 'Réponse' : 'La personne'}, ${m.le.slice(0, 16).replace('T', ' ')}</small><pre>${html(m.texte)}</pre></section>`).join('')}
${d.note ? `<h2>Note de Claude</h2><pre>${html(d.note)}</pre>` : ''}
<h2>Répondre</h2><form method="post" action="/demandes/${d.id}"><textarea name="reponse" rows="5" maxlength="3000" required aria-label="Réponse"></textarea>
<div class="ligne"><select name="statut" aria-label="État">${['cours', 'question', 'prete', 'faite', 'refusee'].map((s) => `<option value="${s}">${STATUTS[s]}</option>`).join('')}</select><input name="version" placeholder="Version, si « Faite »" aria-label="Version"><button>Envoyer</button></div></form>
<form method="post" action="/demandes/${d.id}/effacer"><label class="coche"><input type="checkbox" required> Effacer définitivement cette demande</label><button class="leger">Effacer</button></form>`;
}
function accord(rep, d, q) {
  const qui = html(nomRetour(d.retour)), local = !d.retour.startsWith('https:');
  // le navigateur applique « form-action » jusqu'à l'adresse de retour
  page(rep, 200, 'Relier Claude', `<h1>Relier ${local ? 'cet assistant' : qui} ?</h1><p>Demandé par <strong>${qui}</strong>.${local ? ' Accepte seulement si tu viens de lancer cette connexion toi-même.' : ''}</p>
<p>Il pourra lire les demandes, y répondre et changer leur état. La personne verra ses réponses dans Lueur.</p><p>Il ne pourra rien effacer, ni publier une version.</p>
<form class="ligne" method="post" action="/oauth/autoriser"><input type="hidden" name="demande" value="${html(q)}"><button name="choix" value="oui">Accepter</button><button class="leger" name="choix" value="non">Refuser</button></form>`, CSP.replace("form-action 'self'", `form-action 'self' ${new URL(d.retour).origin}`));
}
const memeSite = (req) => req.headers.origin === SITE.origin;
function verifierOrigine(req) { if (!memeSite(req)) throw new Refus(403, 'origine refusée'); }

async function publique(req, rep, chemin, ip) {
  if (req.method !== 'POST') return json(rep, 405, { erreur: 'méthode refusée' }, { Allow: 'POST' });
  const x = await lireJson(req, 64 * 1024);
  frein(chemin, ip);
  if (chemin === '/api/demandes') return json(rep, 201, magasin.creer(x));
  if (chemin === '/api/demandes/suivi') return json(rep, 200, magasin.suivre(x?.demandes));
  if (chemin === '/api/demandes/message') magasin.ecrire(x); else magasin.retirer(x);
  return json(rep, 200, { ok: true });
}

async function assistants(req, rep, chemin, url, ip) {
  if (req.method === 'GET' && /^\/\.well-known\/oauth-protected-resource(\/mcp)?$/.test(chemin)) return json(rep, 200, oauth.infosRessource());
  if (req.method === 'GET' && chemin === '/.well-known/oauth-authorization-server') return json(rep, 200, oauth.infosServeur());
  if (chemin === '/oauth/inscription' && req.method === 'POST') { frein('oauth', ip); const r = oauth.inscrire(await lireJson(req, 8000)); return json(rep, r.code, r.corps); }
  if (chemin === '/oauth/jeton' && req.method === 'POST') { const r = oauth.jeton(new URLSearchParams(await corps(req, 8000))); return json(rep, r.code, r.corps); }
  if (chemin === '/oauth/autoriser') {
    const envoi = req.method === 'POST' ? new URLSearchParams(await corps(req, 12000)) : null, q = envoi ? envoi.get('demande') ?? '' : url.search.slice(1);
    if (envoi) verifierOrigine(req);
    const d = oauth.demande(new URLSearchParams(q));
    if (d.fatale) return page(rep, 400, 'Demande refusée', `<p>${html(d.fatale)}</p>`);
    if (d.erreur) return vers(rep, oauth.versRetour(d, { error: d.erreur }));
    if (!acces.entre(req)) return page(rep, 401, 'Demandes de Lueur', porte(`/oauth/autoriser?${q}`));
    if (!envoi) return accord(rep, d, q);
    return vers(rep, oauth.versRetour(d, envoi.get('choix') === 'oui' ? { code: oauth.accorder(d) } : { error: 'access_denied' }));
  }
  if (chemin === '/mcp') {
    if (req.headers.origin && !memeSite(req)) throw new Refus(403, 'origine refusée');
    if (!oauth.porteur(req)) return json(rep, 401, { error: 'invalid_token' }, { 'WWW-Authenticate': `Bearer ${req.headers.authorization ? 'error="invalid_token", ' : ''}resource_metadata="${SITE.origin}/.well-known/oauth-protected-resource/mcp", scope="lueur"` });
    if (req.method !== 'POST') return json(rep, 405, { erreur: 'méthode refusée' }, { Allow: 'POST' });
    const r = repondreMcp(await lireJson(req, 1e6), req.headers, magasin, MODELES);
    return json(rep, r.code, r.corps);
  }
  throw new Refus(404, 'introuvable');
}

async function auteur(req, rep, chemin, url, ip) {
  if (req.method === 'POST') {
    verifierOrigine(req);
    const f = new URLSearchParams(await corps(req, 32000));
    if (chemin === '/demandes/connexion') {
      const x = f.get('suite') ?? '', suite = /^\/(oauth\/autoriser\?|demandes)[!-~]*$/.test(x) ? x : '/demandes';
      const r = await acces.entrer(f.get('mdp') ?? '', ip);
      if (r?.temoin) return vers(rep, suite, { 'Set-Cookie': r.temoin });
      return page(rep, 401, 'Demandes de Lueur', porte(suite, r ? `Trop d’essais. Réessaie dans ${r.attendre} min.` : 'Mot de passe refusé.'));
    }
    if (!acces.entre(req)) throw new Refus(401, 'connexion demandée');
    if (chemin === '/demandes/sortir') return vers(rep, '/demandes', { 'Set-Cookie': acces.sortir });
    if (chemin === '/demandes/connexions/retirer') { oauth.retirer(f.get('id')); return vers(rep, '/demandes'); }
    const [, id, effacer] = /^\/demandes\/([A-Z0-9]{6})(\/effacer)?$/.exec(chemin) ?? [];
    if (!id) throw new Refus(404, 'introuvable');
    if (effacer) { magasin.effacer(id); return vers(rep, '/demandes'); }
    magasin.repondre(id, { statut: f.get('statut'), reponse: f.get('reponse'), version: f.get('version')?.trim() || undefined });
    return vers(rep, `/demandes/${id}`);
  }
  if (!acces.entre(req)) return page(rep, 401, 'Demandes de Lueur', porte(`${chemin}${url.search}`));
  if (chemin === '/demandes') return page(rep, 200, 'Demandes de Lueur', liste(url.searchParams.has('toutes')));
  return page(rep, 200, 'Une demande', une(magasin.une(chemin.slice('/demandes/'.length))));
}

const STYLE = fs.readFileSync(new URL('./style.css', import.meta.url));
http.createServer(async (req, rep) => {
  try {
    const url = new URL(req.url, SITE), chemin = url.pathname;
    if (chemin === '/sante') { rep.writeHead(204); return rep.end(); }
    // l'adresse vient de Traefik, seul chemin jusqu'ici
    const ip = req.headers['x-real-ip'] ?? req.socket.remoteAddress;
    if (Object.hasOwn(FREINS, chemin)) return await publique(req, rep, chemin, ip);
    if (chemin === '/demandes/style.css') { rep.writeHead(200, { 'Content-Type': 'text/css; charset=utf-8', 'Cache-Control': 'max-age=300' }); return rep.end(STYLE); }
    if (!acces) throw new Refus(503, 'pas encore de mot de passe');
    if (chemin === '/demandes' || chemin.startsWith('/demandes/')) return await auteur(req, rep, chemin, url, ip);
    return await assistants(req, rep, chemin, url, ip);
  } catch (e) {
    if (!(e instanceof Refus)) console.error(e.stack);
    const code = e instanceof Refus ? e.code : 500;
    if (!rep.headersSent) json(rep, code, { erreur: e instanceof Refus ? e.message : 'erreur du serveur' }, code === 413 ? { Connection: 'close' } : {});
  }
}).listen(Number(process.env.PORT ?? 8080), process.env.ADRESSE ?? '0.0.0.0');
process.on('SIGTERM', () => process.exit());
