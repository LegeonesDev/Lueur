// Accès à la boîte des demandes : un mot de passe, dont le serveur ne connaît que l'empreinte.
// Changer le mot de passe déconnecte tous les appareils et tous les assistants.
import crypto from 'node:crypto';
import { promisify } from 'node:util';

const scrypt = promisify(crypto.scrypt);
const sha = (...x) => crypto.createHash('sha256').update(x.join('\n')).digest('hex');
const egal = (a, b) => crypto.timingSafeEqual(Buffer.from(sha(a)), Buffer.from(sha(b)));
const DUREE = 90 * 86400, ESSAIS = 8, ATTENTE = 15 * 60e3;

export async function empreinte(mdp, sel = crypto.randomBytes(16).toString('hex')) { return `${sel}.${(await scrypt(mdp.normalize('NFC').trim(), sel, 32)).toString('hex')}`; }

/** Contenu d'acces.json : `mdp` (empreinte) et `cle` (au hasard, pour reconnaître un assistant inscrit). */
export async function nouvelAcces(mdp) { return { mdp: await empreinte(mdp), cle: crypto.randomBytes(32).toString('hex') }; }

export function ouvrirAcces({ mdp, cle }) {
  if (!/^[0-9a-f]{32}\.[0-9a-f]{64}$/.test(mdp ?? '') || !/^[0-9a-f]{64}$/.test(cle ?? '')) throw new Error('acces.json illisible');
  const secret = sha('session', mdp, cle), signer = (x) => crypto.createHmac('sha256', secret).update(String(x)).digest('hex');
  const rates = new Map();
  return {
    cle: (usage) => (usage === 'client' ? sha('client', cle) : sha(usage, secret)),
    entre(req) {
      const [, fin, signature] = /(?:^|; )__Host-lueur=(\d+)\.([0-9a-f]{64})(?:;|$)/.exec(req.headers.cookie ?? '') ?? [];
      return !!fin && Number(fin) > Date.now() / 1000 && egal(signature, signer(fin));
    },
    /** Rend le témoin à poser, null si le mot de passe est faux, ou les minutes à attendre après trop d'essais. */
    async entrer(essai, ip, maintenant = Date.now()) {
      const r = rates.get(ip);
      if (r && r.fin <= maintenant) rates.delete(ip); else if (r?.n >= ESSAIS) return { attendre: Math.ceil((r.fin - maintenant) / 60e3) };
      // compté avant de vérifier : des essais envoyés tous ensemble ne passent pas entre les mailles
      rates.set(ip, { n: (rates.get(ip)?.n ?? 0) + 1, fin: maintenant + ATTENTE });
      if (rates.size > 5000) rates.delete(rates.keys().next().value);
      if (!egal(await empreinte(essai, mdp.split('.')[0]), mdp)) return null;
      rates.delete(ip);
      const fin = Math.floor(maintenant / 1000) + DUREE;
      return { temoin: `__Host-lueur=${fin}.${signer(fin)}; Path=/; Max-Age=${DUREE}; HttpOnly; Secure; SameSite=Lax` };
    },
    sortir: '__Host-lueur=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax',
  };
}
