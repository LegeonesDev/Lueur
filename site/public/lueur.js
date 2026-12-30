'use strict';
// Page de Lueur, sans bibliothèque : démonstration, onglets, recherche, sondage.
// Sans ce fichier, la page se lit en entier et le téléchargement fonctionne.
const $ = (s, d = document) => d.querySelector(s);
const $$ = (s, d = document) => [...d.querySelectorAll(s)];
const fr = document.documentElement.lang === 'fr';
const dit = (a, b) => (fr ? a : b);
const calme = matchMedia('(prefers-reduced-motion: reduce)');
const presser = (boutons, choisi) => boutons.forEach(b => b.setAttribute('aria-pressed', b === choisi));

// ---------------------------------------------------------------- effets
// Mêmes formules que src/effects.rs, sur un plan dont la largeur vaut 1.
const TAU = Math.PI * 2;
const reste = (x, n) => ((x % n) + n) % n;
const mele = (a, b, k) => { k = Math.min(1, Math.max(0, k)); return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]; };
const fois = (a, k) => { k = Math.max(0, k); return a.map(v => Math.min(1, v * k)); };
const teinte = h => { h = reste(h, 1) * 6; const f = n => { const k = reste(n + h, 6); return 1 - Math.max(0, Math.min(1, Math.min(k, 4 - k))); }; return [f(5), f(3), f(1)]; };
const lire = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
function hasard(n) {
  n = Math.imul(n ^ (n >>> 16), 0x45d9f3b5);
  n = Math.imul(n ^ (n >>> 16), 0x45d9f3b5);
  return ((n ^ (n >>> 16)) & 0xffffff) / 16777216;
}
function bruit(x, y, t) {
  const xi = Math.floor(x), yi = Math.floor(y), ti = Math.floor(t), lisse = f => f * f * (3 - 2 * f);
  const fx = lisse(x - xi), fy = lisse(y - yi), ft = lisse(t - ti);
  const en = (dx, dy, dt) => hasard(Math.imul(xi + dx, 73856093) ^ Math.imul(yi + dy, 19349663) ^ Math.imul(ti + dt, 83492791));
  const entre = (a, b, k) => a + (b - a) * k;
  const plan = d => entre(entre(en(0, 0, d), en(1, 0, d), fx), entre(en(0, 1, d), en(1, 1, d), fx), fy);
  return entre(plan(0), plan(1), ft);
}
const EFFETS = {
  // vitesse, largeur, angle : les réglages des profils de la démonstration
  fixe: { couleurs: 1, de: ['#ffb45a'], f: e => e.c1 },
  respiration: { couleurs: 1, de: ['#ff5a5a'], v: .5, f: (e, u, v, g, t) => { const x = .5 - .5 * Math.cos(reste(t * .25, 1) * TAU); return fois(e.c1, .04 + .96 * x * x); } },
  arc: { couleurs: 0, v: .45, l: .7, a: 20, f: (e, u, v, g, t) => teinte(e.long(u, v) / e.onde - reste(t * .25, 1)) },
  vague: { couleurs: 2, de: ['#ff3cac', '#2b6bff'], v: .5, l: .35, a: 25, f: (e, u, v, g, t) => mele(e.c1, e.c2, .5 + .5 * Math.sin((e.long(u, v) / e.onde - reste(t * .3, 1)) * TAU)) },
  comete: { couleurs: 2, de: ['#ffffff', '#2f5bff'], v: .5, l: .45, a: 0, f: (e, u, v, g, t) => { const d = reste(reste(t * .3, 1) - e.long(u, v) / (e.onde * 1.2), 1); return mele(fois(e.c2, .25), e.c1, Math.max(0, 1 - d * 2.2) ** 2); } },
  aurore: { couleurs: 2, de: ['#28e6a0', '#7832ff'], v: .5, l: .5, f: (e, u, v, g, t) => { const k = 1.2 / e.onde, n = bruit(u * 3 * k + 7, v * 3 * k, t * .5), m = bruit(u * 5 * k, v * 4 * k + 31, t * .35 + 50); return fois(mele(e.c1, e.c2, (n - .2) * 1.7), .25 + m * 1.1); } },
  feu: { couleurs: 0, v: .5, f: (e, u, v, g, t) => { const h = Math.min(1, Math.max(0, bruit(u * 14, v * 9 + reste(t * 2, 4096), t * 1.5) * 1.25 - .1)); return [Math.min(1, .25 + h * 1.1), h * h * .55, h ** 5 * .12]; } },
  etincelles: { couleurs: 2, de: ['#fff2d0', '#5a46ff'], v: .55, f: (e, u, v, g, t) => { const x = t * .5 + hasard(g) * 17, tour = hasard(g ^ Math.imul(Math.floor(x), 2654435761)), f = Math.sin((x % 1) * Math.PI); return mele(fois(e.c2, .3), e.c1, tour > .6 ? f ** 3 : 0); } },
  temperature: { couleurs: 0, f: e => teinte(.6 * (1 - e.chaleur)) },
};

// ---------------------------------------------------------------- refroidissement simulé
const COURBES = {
  silencieux: [[20, .25], [28, .27], [34, .32], [39, .47], [44, .68], [50, 1]],
  equilibre: [[20, .3], [28, .36], [34, .5], [39, .66], [44, .85], [50, 1]],
  performance: [[20, .45], [28, .55], [34, .74], [39, .9], [44, 1], [50, 1]],
};
function suivre(points, t) {
  for (let i = 1; i < points.length; i++) {
    const [a, x] = points[i - 1], [b, y] = points[i];
    if (t <= b) return x + (y - x) * Math.max(0, (t - a) / (b - a));
  }
  return 1;
}
const pc = { t: 31, force: .3, jeu: false, mode: 'silencieux', vise: 40, trace: [] };
function refroidir(dt) {
  const charge = pc.jeu ? 1 : .3;
  const equilibre = 24 + 9.6 * charge / (.1 + 1.04 * pc.force);
  pc.t += (equilibre - pc.t) * dt / 4;
  const veut = pc.mode === 'cible' ? Math.min(1, Math.max(.25, pc.force + (pc.t - pc.vise) * .06)) : suivre(COURBES[pc.mode], pc.t);
  const pas = .16 * dt;
  pc.force += Math.min(pas, Math.max(-pas, veut - pc.force));
}

// ---------------------------------------------------------------- scène
function demonstration() {
  const toile = $('#toile'), scene = $('#scene'), c = toile.getContext('2d');
  if (!c) return;
  const halo = document.createElement('canvas'), h = halo.getContext('2d');
  const moyen = document.createElement('canvas'), hm = moyen.getContext('2d');
  const trace = $('#courbe'), ct = trace.getContext('2d');
  let L = 1000, H = 440, ech = 1, etroit = null, objets = [], graine = 0;

  const forme = (x, y, l, ha, r) => { c.beginPath(); c.roundRect(x, y, l, ha, r); };
  // chaque objet : place d'origine, taille (pour l'attraper), LED relatives à son centre
  const objet = (nom, x, y, l, ha, e, leds, dessin) => ({ nom, x, y, ox: x, oy: y, l: l * e, h: ha * e, e, leds: leds.map(([a, b, r]) => ({ x: a * e, y: b * e, r: r * e, g: ++graine, c: [0, 0, 0] })), dessin });
  const rond = (n, r, t, d = 0) => Array.from({ length: n }, (_, i) => [Math.cos((i + d) / n * TAU) * r, Math.sin((i + d) / n * TAU) * r, t]);
  const css = (k, a = 1) => `rgba(${k[0] * 255 | 0},${k[1] * 255 | 0},${k[2] * 255 | 0},${a})`;
  const moyenne = o => { const s = [0, 0, 0]; for (const l of o.leds) for (let i = 0; i < 3; i++) s[i] += l.c[i] / o.leds.length; return s; };

  function anneau(o, r, n, epais, debut) { // LED en arc, collées les unes aux autres
    c.lineWidth = epais;
    for (let i = 0; i < n; i++) {
      const a = i / n * TAU, l = o.leds[debut + i];
      c.strokeStyle = eteint ? '#1d2027' : css(l.c);
      c.beginPath(); c.arc(0, 0, r, a - Math.PI / n + .02, a + Math.PI / n - .02); c.stroke();
    }
  }
  function ventilo(o) {
    const e = o.e, tour = o.tour || 0, m = moyenne(o);
    c.fillStyle = '#101217'; c.strokeStyle = '#2a2e38'; c.lineWidth = 1.2;
    forme(-54 * e, -54 * e, 108 * e, 108 * e, 12 * e); c.fill(); c.stroke();
    c.fillStyle = '#07080a'; c.beginPath(); c.arc(0, 0, 49 * e, 0, TAU); c.fill();
    c.save(); c.rotate(tour);
    for (let i = 0; i < 7; i++) {
      c.rotate(TAU / 7);
      c.fillStyle = eteint ? '#15181e' : css(mele([.08, .09, .11], m, .3));
      c.beginPath(); c.moveTo(9 * e, -5 * e); c.quadraticCurveTo(28 * e, -22 * e, 40 * e, -9 * e); c.quadraticCurveTo(30 * e, 3 * e, 11 * e, 7 * e); c.fill();
    }
    c.restore();
    anneau(o, 45 * e, 18, 4.5 * e, 0);
    c.fillStyle = '#0d0f13'; c.beginPath(); c.arc(0, 0, 14 * e, 0, TAU); c.fill();
    anneau(o, 12 * e, 8, 3 * e, 18);
  }
  const VENT = [...rond(18, 45, 9), ...rond(8, 12, 5)];
  function pompe(o) {
    const e = o.e;
    c.fillStyle = '#101217'; c.strokeStyle = '#2a2e38'; c.lineWidth = 1.2;
    forme(-31 * e, -31 * e, 62 * e, 62 * e, 16 * e); c.fill(); c.stroke();
    anneau(o, 23 * e, 16, 4 * e, 0);
    c.strokeStyle = eteint ? '#1d2027' : css(moyenne(o), .9); c.lineWidth = 2 * e;
    c.beginPath(); c.arc(0, 0, 9 * e, -.9, 3.6); c.stroke();
  }
  function barrette(o) {
    const e = o.e;
    c.fillStyle = '#14171d'; forme(-6 * e, -52 * e, 12 * e, 104 * e, 3 * e); c.fill();
    for (const l of o.leds) { c.fillStyle = eteint ? '#1d2027' : css(l.c); c.fillRect(l.x - 4 * e, l.y - 10 * e, 8 * e, 20.5 * e); }
  }
  function carte(o) {
    const e = o.e;
    c.fillStyle = '#14171d'; c.strokeStyle = '#2a2e38'; c.lineWidth = 1.2;
    forme(-112 * e, -22 * e, 224 * e, 44 * e, 7 * e); c.fill(); c.stroke();
    const g = c.createLinearGradient(o.leds[0].x, 0, o.leds.at(-1).x, 0);
    o.leds.forEach((l, i) => g.addColorStop(i / (o.leds.length - 1), eteint ? '#1d2027' : css(l.c)));
    c.fillStyle = g; forme(-96 * e, -6 * e, 150 * e, 5 * e, 2.5 * e); c.fill();
    c.fillStyle = '#3a3f4b'; c.font = `600 ${11 * e}px Bricolage, sans-serif`; c.textAlign = 'right'; c.fillText('GPU', 100 * e, 12 * e);
  }
  // clavier complet : largeurs des touches, une unité = 17
  const RANGS = [[1, -.6, 1, 1, 1, 1, -.4, 1, 1, 1, 1, -.4, 1, 1, 1, 1, -.4, 1, 1, 1], [...Array(13).fill(1), 2, -.4, 1, 1, 1], [1.5, ...Array(12).fill(1), 1.5, -.4, 1, 1, 1], [1.8, ...Array(11).fill(1), 2.2], [2.3, ...Array(10).fill(1), 2.7, -1.4, 1], [1.3, 1.3, 1.3, 6.1, 1.2, 1.2, 1.2, 1.4, -.4, 1, 1, 1]];
  const U = 18.4, TOUCHES = [];
  RANGS.forEach((rang, j) => { let x = 0; for (const l of rang) { if (l > 0) TOUCHES.push([x * U + l * U / 2 - 9.2 * U, (j + (j ? .25 : 0)) * U - 2.62 * U, l * U]); x += Math.abs(l); } });
  function clavier(o) {
    const e = o.e;
    c.fillStyle = '#101217'; c.strokeStyle = '#2a2e38'; c.lineWidth = 1.2;
    forme(-o.l / 2, -o.h / 2, o.l, o.h, 11 * e); c.fill(); c.stroke();
    o.leds.forEach((l, i) => {
      const w = TOUCHES[i][2] * e, k = U * e;
      if (!eteint) { c.fillStyle = css(l.c, .75); c.fillRect(l.x - w / 2, l.y - k / 2, w, k); }
      c.fillStyle = eteint ? '#1a1d24' : css(mele([.075, .085, .105], l.c, .16)); forme(l.x - w / 2 + 1.3 * e, l.y - k / 2 + 1.3 * e, w - 2.6 * e, k - 2.6 * e, 3 * e); c.fill();
      if (!eteint) { c.fillStyle = css(mele(l.c, [1, 1, 1], .25)); c.fillRect(l.x - Math.min(w * .2, 5 * e), l.y - 1.2 * e, Math.min(w * .4, 10 * e), 2.4 * e); }
    });
  }
  function souris(o) {
    const e = o.e;
    c.fillStyle = '#14171d'; c.strokeStyle = '#2a2e38'; c.lineWidth = 1.2;
    c.beginPath(); c.moveTo(-24 * e, -34 * e); c.quadraticCurveTo(-22 * e, -56 * e, 0, -56 * e); c.quadraticCurveTo(24 * e, -56 * e, 26 * e, -32 * e);
    c.quadraticCurveTo(24 * e, 0, 30 * e, 24 * e); c.quadraticCurveTo(28 * e, 56 * e, 0, 56 * e); c.quadraticCurveTo(-30 * e, 56 * e, -31 * e, 18 * e); c.quadraticCurveTo(-25 * e, -6 * e, -24 * e, -34 * e); c.fill(); c.stroke();
    c.fillStyle = '#07080a'; forme(-4 * e, -46 * e, 8 * e, 22 * e, 4 * e); c.fill();
    c.lineCap = 'round'; c.lineWidth = 4 * e;
    for (let i = 1; i < o.leds.length; i++) { const a = o.leds[i - 1], b = o.leds[i]; c.strokeStyle = eteint ? '#1d2027' : css(b.c); c.beginPath(); c.moveTo(a.x, a.y); c.lineTo(b.x, b.y); c.stroke(); }
    c.lineCap = 'butt';
  }

  function placer() {
    const l = scene.clientWidth, neuf = l <= 700;
    H = neuf ? 980 : 440;
    ech = l / L;
    const d = Math.min(2, devicePixelRatio || 1);
    toile.width = l * d; toile.height = l * H / L * d;
    c.setTransform(ech * d, 0, 0, ech * d, 0, 0);
    halo.width = 125; halo.height = Math.round(125 * H / L);
    moyen.width = 500; moyen.height = Math.round(500 * H / L);
    trace.width = trace.clientWidth * d; trace.height = trace.clientHeight * d;
    if (neuf === etroit) return;
    etroit = neuf; graine = 0;
    // boîtier : coin, échelle ; puis clavier et souris
    const [bx, by, e, kx, ky, ke, sx, sy, se] = neuf ? [36, 24, 1.17, 404, 712, 1.98, 862, 712, 1.98] : [66, 12, 1.02, 678, 340, 1, 905, 340, 1];
    const v = (n, x, y, k = 1) => objet(n, bx + x * e, by + y * e, 108 * k, 108 * k, e * k, VENT, ventilo);
    const led = (n, p, r) => Array.from({ length: n }, (_, i) => [...p(i), r]);
    objets = [
      objet('gpu', bx + 146 * e, by + 262 * e, 224, 44, e, led(9, i => [-96 + i * 18.7, -3], 8), carte),
      v('avant 1', 330, 78), v('avant 2', 330, 200), v('avant 3', 330, 322), v('arriere', 74, 104, .92),
      objet('pompe', bx + 172 * e, by + 116 * e, 62, 62, e, rond(16, 23, 7), pompe),
      ...[0, 1, 2, 3].map(i => objet('ram', bx + (222 + i * 15) * e, by + 116 * e, 13, 104, e, led(5, k => [0, -40 + k * 20], 8), barrette)),
      objet('clavier', kx, ky, 18.4 * U + 14, 6.25 * U + 14, ke * .98, TOUCHES.map(([x, y]) => [x, y, 9]), clavier),
      objet('souris', sx, sy, 62, 112, se * .98, [[0, 4], [9, 10], [14, 19], [11, 29], [2, 36], [-8, 33], [-13, 24]].map(p => [...p, 7]), souris),
    ];
    cadre = [bx, by, 404 * e, 400 * e];
    $('#ranger').hidden = true;
  }
  let cadre, eteint = false;

  const etat = { effet: 'aurore', lumieres: true };
  const e = { c1: lire('#28e6a0'), c2: lire('#7832ff'), onde: 1, chaleur: 0, long: null };
  const reglages = { aurore: ['#28e6a0', '#7832ff'] };
  let phase = 12, eclat = 1;
  function eclairer() {
    const m = EFFETS[etat.effet], s = Math.sin((m.a || 0) / 180 * Math.PI), k = Math.cos((m.a || 0) / 180 * Math.PI);
    e.onde = .25 + (m.l ?? .5) * 1.5;
    e.long = (u, v) => u * k + v * s;
    e.chaleur = Math.min(1, Math.max(0, (pc.t - 28) / 16));
    for (const o of objets) for (const l of o.leds) l.c = m.f(e, (o.x + l.x) / L, (o.y + l.y) / L, l.g, phase).map(x => x * eclat);
  }
  function dessiner() {
    eteint = eclat < .02;
    eclairer();
    c.fillStyle = '#0b0c0f'; c.fillRect(0, 0, L, H);
    // boîtier et écran, puis le halo par-dessus le fond, puis les objets
    c.lineWidth = 1.4; c.strokeStyle = '#2a2e38'; c.fillStyle = '#0e1014';
    forme(...cadre, 16); c.fill(); c.stroke();
    if (!etroit) { forme(508, 26, 384, 192, 10); c.fill(); c.stroke(); c.beginPath(); c.moveTo(700, 218); c.lineTo(700, 240); c.moveTo(650, 241); c.lineTo(750, 241); c.stroke(); }
    if (!eteint) {
      const p = halo.width / L;
      h.globalCompositeOperation = 'source-over'; h.fillStyle = '#000'; h.fillRect(0, 0, halo.width, halo.height);
      h.globalCompositeOperation = 'lighter';
      for (const o of objets) for (const l of o.leds) {
        const x = (o.x + l.x) * p, y = (o.y + l.y) * p, r = l.r * p;
        h.fillStyle = css(l.c, .05); h.beginPath(); h.arc(x, y, r * 6.5, 0, TAU); h.fill();
        h.fillStyle = css(l.c, .07); h.beginPath(); h.arc(x, y, r * 3.6, 0, TAU); h.fill();
      }
      hm.imageSmoothingQuality = 'high'; hm.drawImage(halo, 0, 0, moyen.width, moyen.height);
      c.globalCompositeOperation = 'lighter'; c.imageSmoothingQuality = 'high'; c.globalAlpha = .8;
      c.drawImage(moyen, 0, 0, L, H);
      c.globalAlpha = 1; c.globalCompositeOperation = 'source-over';
    }
    for (const o of objets) { c.save(); c.translate(o.x, o.y); if (o === tenu) { c.globalAlpha = .92; } o.dessin(o); c.restore(); }
  }

  // ------------------------------ mesures affichées sur l'écran dessiné
  let dernier = '';
  function afficher() {
    const t = pc.t.toFixed(1).replace('.', dit(',', '.')), r = Math.round(pc.force * 195) * 10;
    if (dernier === t + r) return;
    dernier = t + r; $('#degres').textContent = t; $('#tours').textContent = r;
  }
  function tracer() {
    const l = trace.width, ha = trace.height, d = l / Math.max(1, trace.clientWidth), y = t => ha - 3 * d - (t - 26) / 20 * (ha - 6 * d);
    ct.clearRect(0, 0, l, ha);
    if (pc.mode === 'cible') { ct.strokeStyle = '#6d7383'; ct.lineWidth = d; ct.setLineDash([4 * d, 4 * d]); ct.beginPath(); ct.moveTo(0, y(pc.vise)); ct.lineTo(l, y(pc.vise)); ct.stroke(); ct.setLineDash([]); }
    ct.strokeStyle = '#f1f0ec'; ct.lineWidth = 2 * d; ct.lineJoin = 'round'; ct.beginPath();
    pc.trace.forEach((t, i) => ct.lineTo(l - (pc.trace.length - 1 - i) / 159 * l, y(t)));
    ct.stroke();
  }

  // ------------------------------ boucle, arrêtée quand la scène n'est pas visible
  let visible = true, avant = 0, depuis = 0, attente = 0;
  function image(maintenant) {
    attente = 0;
    const dt = Math.min(.1, (maintenant - avant) / 1000 || .016);
    if (dt >= .015) {
      avant = maintenant;
      const bouge = !calme.matches;
      const voulu = etat.lumieres ? 1 : 0;
      eclat = bouge ? eclat + (voulu - eclat) * Math.min(1, dt * 5) : voulu;
      if (bouge) phase += dt * .1 * 30 ** (EFFETS[etat.effet].v ?? .5);
      refroidir(dt);
      depuis += dt;
      if (depuis > .15) { depuis = 0; pc.trace.push(pc.t); if (pc.trace.length > 160) pc.trace.shift(); afficher(); tracer(); souffler(); }
      if (bouge) for (const o of objets) if (o.dessin === ventilo) o.tour = (o.tour || 0) + dt * (2 + pc.force * 16);
      dessiner();
    }
    relancer();
  }
  const relancer = () => { if (visible && !document.hidden && !attente) attente = requestAnimationFrame(image); };
  new IntersectionObserver(v => { visible = v[0].isIntersecting; if (!visible) taire(); relancer(); }).observe(scene);
  document.addEventListener('visibilitychange', () => { if (document.hidden) taire(); relancer(); });
  new ResizeObserver(() => { placer(); dessiner(); }).observe(scene);

  // ------------------------------ déplacer les objets
  let tenu = null, prise = [0, 0];
  const lieu = ev => { const r = toile.getBoundingClientRect(); return [(ev.clientX - r.left) / r.width * L, (ev.clientY - r.top) / r.height * H]; };
  const sous = ([x, y]) => objets.findLast(o => Math.abs(x - o.x) < o.l / 2 + 4 && Math.abs(y - o.y) < o.h / 2 + 4);
  // les barrettes se déplacent ensemble
  const groupe = o => (o.nom === 'ram' ? objets.filter(x => x.nom === 'ram') : [o]);
  toile.addEventListener('pointerdown', ev => {
    const p = lieu(ev), o = sous(p);
    if (!o) return;
    ev.preventDefault(); toile.setPointerCapture(ev.pointerId);
    tenu = o; prise = [p[0] - o.x, p[1] - o.y];
    const g = groupe(o); objets = [...objets.filter(x => !g.includes(x)), ...g];
    $('#astuce').style.opacity = 0;
  });
  // sur un écran tactile, un doigt posé sur un objet le déplace au lieu de faire défiler
  toile.addEventListener('touchstart', ev => { const t = ev.touches[0]; if (sous(lieu(t))) ev.preventDefault(); }, { passive: false });
  toile.addEventListener('pointermove', ev => {
    const p = lieu(ev);
    if (!tenu) { toile.style.cursor = sous(p) ? 'grab' : ''; return; }
    toile.style.cursor = 'grabbing';
    const x = Math.min(L - tenu.l / 2, Math.max(tenu.l / 2, p[0] - prise[0])), y = Math.min(H - tenu.h / 2, Math.max(tenu.h / 2, p[1] - prise[1]));
    const dx = x - tenu.x, dy = y - tenu.y;
    for (const o of groupe(tenu)) { o.x += dx; o.y += dy; }
    $('#ranger').hidden = false;
  });
  for (const fin of ['pointerup', 'pointercancel']) toile.addEventListener(fin, () => { tenu = null; toile.style.cursor = ''; });
  $('#ranger').addEventListener('click', ev => { for (const o of objets) { o.x = o.ox; o.y = o.oy; } ev.target.hidden = true; });

  // ------------------------------ bruit des ventilateurs : un souffle filtré
  let son = null;
  const taire = () => { if (son) son.volume.gain.setTargetAtTime(0, son.a.currentTime, .1); };
  function souffler() {
    if (!son || !son.actif) return;
    const q = son.a.currentTime;
    son.volume.gain.setTargetAtTime(.012 + pc.force ** 2.2 * .3, q, .2);
    son.filtre.frequency.setTargetAtTime(180 + pc.force * 900, q, .2);
  }
  $('#ecouter').addEventListener('click', ev => {
    if (!son) {
      const a = new AudioContext(), n = a.sampleRate * 3, tampon = a.createBuffer(1, n, a.sampleRate), d = tampon.getChannelData(0);
      for (let i = 0; i < n; i++) d[i] = Math.random() * 2 - 1;
      const source = a.createBufferSource(), filtre = a.createBiquadFilter(), volume = a.createGain();
      source.buffer = tampon; source.loop = true; filtre.type = 'lowpass'; filtre.Q.value = 1.2; volume.gain.value = 0;
      source.connect(filtre).connect(volume).connect(a.destination); source.start();
      son = { a, filtre, volume, actif: false };
    }
    son.actif = !son.actif; son.a.resume();
    ev.target.setAttribute('aria-pressed', son.actif);
    ev.target.textContent = son.actif ? dit('Couper le bruit', 'Mute the noise') : dit('Écouter le bruit', 'Hear the noise');
    son.actif ? souffler() : taire();
  });

  // ------------------------------ commandes
  const PROFILS = {
    gaming: { effet: 'arc', mode: 'performance', nom: 'Gaming' },
    bureau: { effet: 'aurore', mode: 'silencieux', nom: dit('Bureau', 'Desk') },
    nuit: { mode: 'silencieux', nom: dit('Nuit', 'Night'), noir: true },
  };
  const boutons = { profil: $$('#profils button'), effet: $$('#effets button'), mode: $$('#modes button') };
  let profil = 'bureau', garde = null;
  const c1 = $('#c1'), c2 = $('#c2');
  function choisirEffet(nom) {
    const m = EFFETS[nom], [a, b] = reglages[nom] ||= [...(m.de || [])];
    etat.effet = nom; etat.lumieres = true;
    if (a) { c1.value = a; e.c1 = lire(a); }
    if (b) { c2.value = b; e.c2 = lire(b); }
    c1.parentNode.hidden = m.couleurs < 1; c2.parentNode.hidden = m.couleurs < 2;
    presser(boutons.effet, boutons.effet.find(x => x.dataset.effet === nom));
  }
  function choisirMode(nom) {
    pc.mode = nom; $('#cible').hidden = nom !== 'cible';
    presser(boutons.mode, boutons.mode.find(x => x.dataset.mode === nom));
  }
  function choisirProfil(nom, texte) {
    const p = PROFILS[nom]; profil = nom;
    if (p.effet) choisirEffet(p.effet);
    if (p.noir) { etat.lumieres = false; presser(boutons.effet, null); c1.parentNode.hidden = c2.parentNode.hidden = true; }
    choisirMode(p.mode);
    presser(boutons.profil, boutons.profil.find(x => x.dataset.profil === nom));
    $('#etat').textContent = texte || dit(`Profil ${p.nom}`, `${p.nom} profile`);
  }
  // un réglage changé à la main sort du profil, comme dans Lueur
  const libre = () => { profil = null; presser(boutons.profil, null); $('#etat').textContent = dit('Réglages modifiés', 'Settings changed'); };
  for (const b of boutons.profil) b.addEventListener('click', () => { garde = null; choisirProfil(b.dataset.profil); });
  for (const b of boutons.effet) b.addEventListener('click', () => { choisirEffet(b.dataset.effet); libre(); });
  for (const b of boutons.mode) b.addEventListener('click', () => { choisirMode(b.dataset.mode); libre(); });
  c1.addEventListener('input', () => { e.c1 = lire(reglages[etat.effet][0] = c1.value); });
  c2.addEventListener('input', () => { e.c2 = lire(reglages[etat.effet][1] = c2.value); });
  $('#visee').addEventListener('input', ev => { pc.vise = +ev.target.value; $('#vise').textContent = `${pc.vise} °C`; });
  $('#jeu').addEventListener('click', ev => {
    pc.jeu = !pc.jeu;
    ev.target.setAttribute('aria-pressed', pc.jeu);
    ev.target.textContent = pc.jeu ? dit('Fermer le jeu', 'Close the game') : dit('Lancer un jeu', 'Start a game');
    if (pc.jeu) { garde = { profil, effet: etat.effet, mode: pc.mode }; choisirProfil('gaming', dit('Jeu lancé : profil Gaming', 'Game started: Gaming profile')); }
    else if (garde) {
      const p = PROFILS[garde.profil];
      if (p) choisirProfil(garde.profil, dit(`Jeu fermé : retour à ${p.nom}`, `Game closed: back to ${p.nom}`));
      else { choisirEffet(garde.effet); choisirMode(garde.mode); libre(); $('#etat').textContent = dit('Jeu fermé : tes réglages reviennent', 'Game closed: your settings are back'); }
      garde = null;
    }
  });

  $('#commandes').hidden = false;
  for (let i = 0; i < 160; i++) { for (let k = 0; k < 4; k++) refroidir(.1); pc.trace.push(pc.t); }
  placer(); afficher(); tracer(); dessiner(); relancer();
  // la police peut arriver après le premier dessin
  document.fonts?.ready.then(dessiner);
}

// ---------------------------------------------------------------- fonctions, en onglets
function onglets() {
  const bloc = $('#onglets'), pages = $$('article', bloc), liste = document.createElement('div');
  liste.className = 'liste'; liste.setAttribute('role', 'tablist'); liste.setAttribute('aria-label', dit('Fonctions', 'Features'));
  const choisir = (i, focus) => {
    pages.forEach((p, k) => {
      p.hidden = k !== i; const b = liste.children[k];
      b.setAttribute('aria-selected', k === i); b.tabIndex = k === i ? 0 : -1;
    });
    const b = liste.children[i];
    if (focus) b.focus({ preventScroll: true });
    liste.scrollTo({ left: b.offsetLeft - liste.clientWidth / 2 + b.offsetWidth / 2 });
  };
  pages.forEach((p, i) => {
    const b = document.createElement('button');
    b.id = `o-${p.id}`; b.textContent = $('h3', p).textContent; b.setAttribute('role', 'tab'); b.setAttribute('aria-controls', p.id);
    p.setAttribute('role', 'tabpanel'); p.setAttribute('aria-labelledby', b.id);
    b.addEventListener('click', () => { choisir(i); history.replaceState(null, '', `#${p.id}`); });
    liste.append(b);
  });
  liste.addEventListener('keydown', ev => {
    const i = pages.findIndex(p => !p.hidden), n = pages.length;
    const vers = { ArrowDown: i + 1, ArrowRight: i + 1, ArrowUp: i - 1, ArrowLeft: i - 1, Home: 0, End: n - 1 }[ev.key];
    if (vers === undefined) return;
    ev.preventDefault(); choisir((vers + n) % n, true);
  });
  bloc.prepend(liste); bloc.classList.add('actif');
  choisir(Math.max(0, pages.findIndex(p => `#${p.id}` === location.hash)));
}

// ---------------------------------------------------------------- recherche d'un appareil
function recherche() {
  const champ = $('#quoi'), verdict = $('#verdict'), listes = [$('#modeles'), $('#marques')];
  const plat = t => t.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[^a-z0-9]+/g, ' ').trim();
  const [modeles, marques] = listes.map(l => $$('li', l).map(li => ({ li, nom: ($('b', li) || li).textContent, t: plat(`${($('b', li) || li).textContent} ${li.dataset.aussi || ''}`) })));
  champ.addEventListener('input', () => {
    const q = plat(champ.value), mots = q.split(' ');
    listes.forEach(l => l.classList.toggle('filtre', !!q));
    if (!q) { verdict.textContent = ''; return; }
    const m = modeles.filter(x => mots.every(w => x.t.includes(w)));
    // « Razer Huntsman » doit trouver la marque Razer ; « raz » aussi
    const b = marques.filter(x => q.length > 1 && (x.t.startsWith(q) || ` ${q} `.includes(` ${x.t} `)));
    for (const x of [...modeles, ...marques]) x.li.classList.toggle('trouve', m.includes(x) || b.includes(x));
    verdict.textContent = m.length === 1 ? dit(`Oui : ${m[0].nom} est piloté directement.`, `Yes: ${m[0].nom} is driven directly.`)
      : m.length ? dit(`${m.length} modèles pilotés directement.`, `${m.length} models driven directly.`)
      : b.length ? dit(`${b.map(x => x.nom).join(', ')} : les lumières de certains modèles, avec OpenRGB.`, `${b.map(x => x.nom).join(', ')}: lights of some models, with OpenRGB.`)
      : dit('Pas encore. Dis-le-nous dans le sondage plus bas.', 'Not yet. Tell us in the poll below.');
  });
  $('#recherche').hidden = false;
}

// ---------------------------------------------------------------- sondage
const AUTRE = dit('Autre', 'Other');
const REPONSES = { // les mêmes que dans site/collecte/serveur.py
  marques: ['ASRock', 'ASUS', 'Arctic', 'be quiet!', 'Cooler Master', 'Corsair', 'G.Skill', 'Gigabyte', 'HyperX', 'Keychron', 'Kingston', 'Lian Li', 'Logitech', 'MSI', 'NZXT', 'Razer', 'SteelSeries', 'Thermaltake', 'autre'],
  carte: ['ASRock', 'ASUS', 'Gigabyte', 'MSI', 'autre'],
  logiciel: ['iCUE', 'SignalRGB', 'Armoury Crate', 'Synapse', 'G HUB', 'MSI Center', 'CAM', 'OpenRGB', 'autre', 'aucun'],
};
const nommer = r => (r === 'autre' ? AUTRE : r === 'aucun' ? dit('Aucun', 'None') : r);
function barres(titre, compte, total) {
  const lignes = Object.entries(compte).sort((a, b) => b[1] - a[1]).slice(0, 8);
  if (!lignes.length) return null;
  const t = document.createElement('table'), haut = lignes[0][1];
  t.className = 'barres'; t.createCaption().textContent = titre;
  const corps = t.createTBody();
  for (const [nom, n] of lignes) {
    const l = corps.insertRow(), th = document.createElement('th'), td = document.createElement('td'), i = document.createElement('i'), s = document.createElement('span');
    th.scope = 'row'; th.textContent = nommer(nom); i.style.setProperty('--part', n / haut);
    s.textContent = total ? `${Math.round(n / total * 100)}${dit('\u00a0%', '%')}` : n;
    l.title = total ? dit(`${n} sur ${total}`, `${n} of ${total}`) : '';
    td.append(i, s); l.append(th, td);
  }
  return t;
}
async function sondage() {
  const lit = async () => { const r = await fetch('/api/stats'); if (!r.ok) throw 0; return r.json(); };
  let s;
  try { s = await lit(); } catch { return; } // sans le service, la page reste complète
  const form = $('#vote'), retour = $('#retour'), zone = $('#resultats');
  for (const [q, choix] of Object.entries(REPONSES)) for (const r of choix) {
    const l = document.createElement('label'), i = document.createElement('input'), t = document.createElement('span');
    i.type = q === 'marques' ? 'checkbox' : 'radio'; i.name = q; i.value = r; t.textContent = nommer(r);
    l.append(i, t); $(`[data-question=${q}]`, form).append(l);
  }
  const montrer = () => {
    const titre = document.createElement('p'); titre.className = 'discret';
    titre.textContent = !s.votants ? dit('Personne n\'a encore répondu. À toi l\'honneur.', 'Nobody has answered yet. You go first.')
      : s.votants === 1 ? dit('Une seule réponse pour l\'instant.', 'Only one answer so far.')
      : dit(`${s.votants} réponses.`, `${s.votants} answers.`);
    const somme = o => Object.values(o).reduce((a, b) => a + b, 0);
    zone.replaceChildren(titre, ...[
      barres(dit('Marques', 'Brands'), s.votes.marques, s.votants),
      barres(dit('Carte mère', 'Motherboard'), s.votes.carte, somme(s.votes.carte)),
      barres(dit('Logiciel actuel', 'Current software'), s.votes.logiciel, somme(s.votes.logiciel)),
      barres(dit('Modèles signalés par Lueur', 'Models reported by Lueur'), s.signales),
    ].filter(Boolean));
    zone.hidden = false; $('#voir').hidden = true;
  };
  const fini = () => { $$('fieldset', form).forEach(f => f.hidden = true); $('[type=submit]', form).hidden = true; retour.textContent = dit('Merci, c\'est noté.', 'Thanks, noted.'); };
  const memoire = { lire: () => { try { return localStorage.getItem('vote'); } catch { return null; } }, ecrire: () => { try { localStorage.setItem('vote', '1'); } catch { /* navigation privée */ } } };
  $('#voir').addEventListener('click', montrer);
  form.addEventListener('submit', async ev => {
    ev.preventDefault();
    const corps = {};
    for (const q in REPONSES) { const r = $$(`[name=${q}]:checked`, form).map(i => i.value); if (r.length) corps[q] = r; }
    if (!Object.keys(corps).length) { retour.textContent = dit('Choisis au moins une réponse.', 'Pick at least one answer.'); return; }
    const b = $('[type=submit]', form); b.disabled = true;
    try {
      const r = await fetch('/api/vote', { method: 'POST', body: JSON.stringify(corps) });
      if (!r.ok) throw r.status;
      memoire.ecrire(); fini();
      // la réponse vient d'être comptée : l'ajouter ici évite de relire un total gardé en mémoire
      s.votants++; for (const q in corps) for (const x of corps[q]) s.votes[q][x] = (s.votes[q][x] || 0) + 1;
      montrer();
    } catch (x) {
      b.disabled = false;
      retour.textContent = x === 429 ? dit('Trop d\'envois depuis cette connexion. Réessaie dans une heure.', 'Too many answers from this connection. Try again in an hour.') : dit('L\'envoi a échoué. Réessaie.', 'Sending failed. Try again.');
    }
  });
  $('#sondage').hidden = false;
  if (memoire.lire()) { fini(); montrer(); }
}

// les barres poussent quand on arrive dessus
function pousser() {
  if (calme.matches) return;
  const o = new IntersectionObserver(v => { for (const x of v) if (x.isIntersecting) { x.target.classList.remove('attente'); o.unobserve(x.target); } }, { threshold: .3 });
  for (const t of $$('.graphes .barres')) { t.classList.add('attente'); o.observe(t); }
}

for (const partie of [demonstration, onglets, recherche, sondage, pousser]) {
  try { Promise.resolve(partie()).catch(console.error); } catch (x) { console.error(x); } // une partie en panne n'arrête pas les autres
}
