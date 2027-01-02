// La boîte des demandes envoyées depuis Lueur (page « Signaler »), dans une base SQLite.
// Aucune adresse IP ni identifiant de PC : une demande n'est reliée à personne, sauf à la clé gardée par le Lueur qui l'a envoyée.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export const GENRES = { probleme: 'Un problème', appareil: 'Un appareil à ajouter', carte: 'Une carte mère' };
export const STATUTS = { recue: 'Reçue', cours: 'En cours', question: 'Question posée', prete: 'Prête, attend la prochaine version', faite: 'Faite', refusee: 'Sans suite' };
const CLOSES = ['faite', 'refusee'];
const GARDE_JOURS = 180, PAR_JOUR = 200, TOTAL = 5000, MESSAGES = 30;
const ALPHABET = '23456789ABCDEFGHJKMNPQRSTUVWXYZ';
const sha = (x) => crypto.createHash('sha256').update(x).digest('hex');
const hasard = (n) => Array.from({ length: n }, () => ALPHABET[crypto.randomInt(ALPHABET.length)]).join('');

export class Refus extends Error { constructor(code, message) { super(message); this.code = code; } }

/** Tout vient d'internet : ni caractère de contrôle, ni signe qui change le sens de lecture, longueur bornée. */
export function texte(v, max, obligatoire = true) {
  if (v === undefined && !obligatoire) return '';
  if (typeof v !== 'string') throw new Refus(400, 'texte attendu');
  const t = v.slice(0, max * 2).toWellFormed().replace(/\r\n?/g, '\n').replace(/[^\P{C}\n]/gu, ' ').replace(/\n{4,}/g, '\n\n\n').trim().slice(0, max).toWellFormed();
  if (obligatoire && !t) throw new Refus(400, 'texte vide');
  return t;
}

export function ouvrirMagasin(dossier) {
  fs.mkdirSync(dossier, { recursive: true });
  const db = new DatabaseSync(path.join(dossier, 'demandes.db'));
  db.exec(`PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;
    CREATE TABLE IF NOT EXISTS demandes (id TEXT PRIMARY KEY, cle TEXT NOT NULL, genre TEXT NOT NULL, langue TEXT NOT NULL, lueur TEXT NOT NULL,
      description TEXT NOT NULL, details TEXT NOT NULL, essais INTEGER NOT NULL, statut TEXT NOT NULL, version TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '', creee TEXT NOT NULL, maj TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS messages (n INTEGER PRIMARY KEY, demande TEXT NOT NULL REFERENCES demandes(id) ON DELETE CASCADE, de TEXT NOT NULL, texte TEXT NOT NULL, le TEXT NOT NULL);`);
  const maintenant = () => new Date().toISOString();
  const lire = (id) => db.prepare('SELECT * FROM demandes WHERE id = ?').get(String(id ?? ''));
  const messages = (id) => db.prepare('SELECT de, texte, le FROM messages WHERE demande = ? ORDER BY n').all(id);
  const ajouter = (id, de, t) => db.prepare('INSERT INTO messages (demande, de, texte, le) VALUES (?, ?, ?, ?)').run(id, de, t, maintenant());
  const avec = (d) => d && (({ cle, ...x }) => ({ ...x, essais: !!x.essais, messages: messages(x.id) }))(d);
  function trouver(id) { const d = lire(id); if (!d) throw new Refus(404, `demande inconnue : ${String(id).slice(0, 20)}`); return d; }
  /** La personne qui a la clé. Même réponse pour une demande inconnue et une mauvaise clé. */
  function tenue(x) {
    const d = typeof x?.id === 'string' ? lire(x.id) : null, s = sha(String(x?.cle ?? ''));
    return d && crypto.timingSafeEqual(Buffer.from(d.cle), Buffer.from(s)) ? d : null;
  }
  const tenir = (x) => { const d = tenue(x); if (!d) throw new Refus(404, 'demande inconnue'); return d; };
  const fichier = path.join(dossier, 'connexions.json');

  return {
    creer(x) {
      if (!x || !Object.hasOwn(GENRES, x.genre ?? '')) throw new Refus(400, 'genre inconnu');
      const d = { genre: x.genre, langue: x.langue === 'en' ? 'en' : 'fr', lueur: /^\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(x.lueur) ? x.lueur : '?', description: texte(x.description, 3000), details: texte(x.details, 16000, false), essais: x.essais === true ? 1 : 0 };
      db.prepare(`DELETE FROM demandes WHERE statut IN ('faite', 'refusee') AND maj < ?`).run(new Date(Date.now() - GARDE_JOURS * 864e5).toISOString());
      const { total } = db.prepare('SELECT count(*) total FROM demandes').get(), { jour } = db.prepare('SELECT count(*) jour FROM demandes WHERE creee > ?').get(new Date(Date.now() - 864e5).toISOString());
      if (total >= TOTAL || jour >= PAR_JOUR) throw new Refus(503, 'trop de demandes en ce moment');
      const id = hasard(6), cle = crypto.randomBytes(24).toString('base64url'), le = maintenant();
      db.prepare(`INSERT INTO demandes (id, cle, genre, langue, lueur, description, details, essais, statut, creee, maj) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'recue', ?, ?)`).run(id, sha(cle), d.genre, d.langue, d.lueur, d.description, d.details, d.essais, le, le);
      return { id, cle };
    },
    /** Ce que Lueur affiche à la personne. Une demande effacée rend « statut » vide. */
    suivre(liste) {
      if (!Array.isArray(liste) || liste.length > 50) throw new Refus(400, 'liste attendue');
      return liste.map((x) => { const d = tenue(x); return d ? { id: d.id, statut: d.statut, version: d.version, messages: messages(d.id) } : { id: String(x?.id ?? '').slice(0, 20), statut: '', version: '', messages: [] }; });
    },
    ecrire(x) {
      const d = tenir(x), t = texte(x.texte, 3000);
      if (messages(d.id).length >= MESSAGES) throw new Refus(429, 'trop de messages sur cette demande');
      ajouter(d.id, 'personne', t);
      db.prepare(`UPDATE demandes SET statut = CASE statut WHEN 'cours' THEN 'cours' ELSE 'recue' END, maj = ? WHERE id = ?`).run(maintenant(), d.id);
    },
    retirer(x) { db.prepare('DELETE FROM demandes WHERE id = ?').run(tenir(x).id); },

    // --- côté Lueur : le connecteur et la page protégée
    lister(toutes) { return db.prepare('SELECT * FROM demandes ORDER BY creee').all().filter((d) => toutes || !CLOSES.includes(d.statut)).map(avec); },
    une: (id) => avec(trouver(id)),
    prendre(id) { if (CLOSES.includes(trouver(id).statut)) throw new Refus(409, 'cette demande est déjà close'); db.prepare(`UPDATE demandes SET statut = 'cours', maj = ? WHERE id = ?`).run(maintenant(), id); },
    repondre(id, { statut, reponse, version }) {
      trouver(id);
      if (!['cours', 'question', 'prete', 'faite', 'refusee'].includes(statut)) throw new Refus(400, 'statut inconnu');
      if (version && !/^\d+\.\d+\.\d+$/.test(version)) throw new Refus(400, 'version attendue sous la forme 1.2.3');
      if (statut === 'faite' && !version) throw new Refus(400, '« faite » demande la version déjà publiée qui contient le changement');
      const t = texte(reponse, 3000);
      ajouter(id, 'lueur', t);
      db.prepare('UPDATE demandes SET statut = ?, version = ?, maj = ? WHERE id = ?').run(statut, version ?? '', maintenant(), id);
    },
    noter(id, note) { trouver(id); db.prepare('UPDATE demandes SET note = ? WHERE id = ?').run(texte(note, 4000), id); },
    effacer(id) { db.prepare('DELETE FROM demandes WHERE id = ?').run(trouver(id).id); },
    /** Les assistants reliés : `f` rend la nouvelle liste. */
    connexions(f) {
      const l = fs.existsSync(fichier) ? JSON.parse(fs.readFileSync(fichier, 'utf8')) : [];
      if (!f) return l;
      const n = f(l);
      if (JSON.stringify(n) !== JSON.stringify(l)) { fs.writeFileSync(`${fichier}.tmp`, JSON.stringify(n), { mode: 0o600 }); fs.renameSync(`${fichier}.tmp`, fichier); }
      return n;
    },
    fermer: () => db.close(),
  };
}

/** Modèles vus par OpenRGB et comptés par le service « collecte », les plus fréquents d'abord. */
export function modelesSignales(base) {
  if (!base || !fs.existsSync(base)) return [];
  const db = new DatabaseSync(base, { readOnly: true });
  try { return db.prepare('SELECT modele, nombre, dernier FROM appareils ORDER BY nombre DESC, cle LIMIT 200').all().map((x) => ({ ...JSON.parse(x.modele), nombre: x.nombre, dernier: x.dernier })); } finally { db.close(); }
}
