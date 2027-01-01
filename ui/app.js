'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const fenetre = window.__TAURI__.window.getCurrentWindow();
const ouvrir = (url) => window.__TAURI__.opener.openUrl(url);
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const NOTES = ['Do', 'Do♯', 'Ré', 'Ré♯', 'Mi', 'Fa', 'Fa♯', 'Sol', 'Sol♯', 'La', 'La♯', 'Si'];
const GAMMES = { chromatic: [0,1,2,3,4,5,6,7,8,9,10,11], major: [0,2,4,5,7,9,11], minor: [0,2,3,5,7,8,10], pentatonic: [0,3,5,7,10], blues: [0,3,5,6,7,10] };

let E, P; // état complet, réglages courants
const lire = (k) => k.split('.').reduce((o, c) => o[c], P);
const ecrire = (k, v) => { const c = k.split('.'), d = c.pop(); c.reduce((o, x) => o[x], P)[d] = v; };
const el = (tag, props = {}, ...enfants) => { const n = Object.assign(document.createElement(tag), props); n.append(...enfants); return n; };
const nombre = (v, pas = 1) => v.toLocaleString('fr-FR', { maximumFractionDigits: pas < 1 ? 1 : 0 }).replace('-', '−');

let minuterie;
function annoncer(texte) {
  const a = $('#annonce'); a.textContent = texte; a.classList.add('visible');
  clearTimeout(minuterie); minuterie = setTimeout(() => a.classList.remove('visible'), 4200);
}
const erreur = (e) => annoncer(String(e));

let attente = false;
function envoyer() { // regroupe les envois pendant qu'un curseur bouge
  if (attente) return; attente = true;
  requestAnimationFrame(() => { attente = false; invoke('set_params', { params: P }).catch(erreur); });
}
const changer = (k, v) => { ecrire(k, v); if (k.startsWith('fx.')) P.fx.enabled = true; envoyer(); peindre(); };

/* ---------- Composants ---------- */
const peintres = [];
function remplir(r, v) {
  const [a, b] = [+r.min, +r.max], pc = (x) => `${((x - a) / (b - a)) * 100}%`;
  r.value = v; r.style.setProperty('--p', pc(v)); r.style.setProperty('--z', pc(a < 0 && b > 0 ? 0 : a));
}
function curseur(hote) {
  const { reglage: k, nom, min, max, pas, unite, aide } = hote.dataset;
  const val = el('span'), r = el('input', { type: 'range', min, max, step: pas });
  r.setAttribute('aria-label', nom);
  hote.className = 'reglage';
  hote.append(el('div', { className: 'tete' }, el('span', { textContent: nom }), val), r);
  if (aide) hote.append(el('span', { className: 'aide', textContent: aide }));
  const defaut = () => k.split('.').reduce((o, c) => o[c], E.defaults);
  r.oninput = () => changer(k, +r.value);
  r.ondblclick = () => { if (defaut() !== undefined) changer(k, defaut()); };
  r.title = 'Double-clic : valeur de départ';
  peintres.push(() => {
    const v = lire(k); remplir(r, v);
    const t = `${+min < 0 && +max > 0 && v > 0 ? '+' : ''}${nombre(v, +pas)}${unite ? ' ' + unite : ''}`;
    val.textContent = t; r.setAttribute('aria-valuetext', t);
  });
}
function inter(hote, obtenir, poser) {
  const { nom, aide } = hote.dataset;
  const texte = el('span', {}, nom);
  if (aide) texte.append(el('span', { className: 'aide', textContent: aide }));
  const b = el('button', { className: 'inter' }, texte, el('i'));
  b.setAttribute('role', 'switch');
  b.onclick = () => poser(!obtenir());
  hote.append(b);
  peintres.push(() => b.setAttribute('aria-checked', obtenir()));
}
const peindre = () => peintres.forEach((f) => f());

/* ---------- Voix ---------- */
/** Petite onde qui dessine l'effet : hauteur = fréquence, robot/saturation = carré, écho = répétitions. */
function onde(fx) {
  const pts = [], f = 4 * 2 ** ((fx.robot ? 4 : fx.pitch) / 12), dur = fx.robot || fx.drive > 25 || (fx.autotune && fx.tune_speed > 80);
  for (let x = 0; x <= 120; x += 1) {
    const t = x / 120;
    let a = Math.sin(Math.PI * t) ** 0.7;
    if (fx.echo > 20) a = Math.abs(Math.cos(t * Math.PI * 2.5)) * (1 - t * 0.8);
    else if (fx.reverb > 45) a = (1 - t) ** 1.5;
    let y = Math.sin(t * Math.PI * 2 * f * (1 + 0.25 * (fx.vibrato / 100) * Math.sin(t * 20)));
    if (fx.harmony_mix) y = 0.6 * y + 0.4 * Math.sin(t * Math.PI * 2 * f * 1.5);
    if (fx.formant) y += 0.25 * Math.sin(t * Math.PI * 2 * f * (3 + fx.formant / 4));
    if (dur) y = Math.round(y * 1.5) / 1.5;
    if (fx.radio || fx.muffle) a *= 0.55;
    pts.push(`${x} ${(13 - Math.max(-1, Math.min(1, y)) * a * 11).toFixed(1)}`);
  }
  return `<svg viewBox="0 0 120 26" preserveAspectRatio="none" aria-hidden="true"><path vector-effect="non-scaling-stroke" d="M${pts.join('L')}"/></svg>`;
}
function construireVoix() {
  const groupes = {};
  for (const v of E.voices) (groupes[v.group] ??= []).push(v);
  for (const [nom, liste] of Object.entries(groupes)) {
    const grille = el('div');
    for (const v of liste) {
      const b = el('button', { className: 'plaque', innerHTML: onde(v.fx) });
      b.append(el('b', { textContent: v.name }), el('span', { textContent: v.hint }));
      b.onclick = () => { P.fx = structuredClone(v.fx); envoyer(); peindre(); };
      peintres.push(() => b.setAttribute('aria-pressed', P.fx.enabled ? P.fx.voice === v.id : v.id === 'naturelle'));
      grille.append(b);
    }
    $('#voix').append(el('div', { className: 'groupe' }, el('h3', { textContent: nom }), grille));
  }
  const noires = { 1: 1, 3: 2, 6: 4, 8: 5, 10: 6 };
  NOTES.forEach((n, i) => {
    const b = el('button', { textContent: n, className: i in noires ? 'noire' : '' });
    if (i in noires) b.style.left = `${(noires[i] / 7) * 100}%`;
    b.setAttribute('role', 'radio'); b.dataset.note = i;
    b.onclick = () => changer('fx.key', i);
    peintres.push(() => {
      b.setAttribute('aria-checked', P.fx.key === i);
      b.classList.toggle('hors', !GAMMES[P.fx.scale].includes((i - P.fx.key + 12) % 12));
    });
    $('#piano').append(b);
  });
  $('#gamme').onchange = (e) => changer('fx.scale', e.target.value);
  peintres.push(() => { $('#gamme').value = P.fx.scale; });
}

/* ---------- Périphériques ---------- */
function options(sel, liste, choisi, auto) {
  sel.replaceChildren(new Option(auto, ''), ...liste.map((d) => new Option(d.name, d.id)));
  sel.value = liste.some((d) => d.id === choisi) ? choisi : '';
}
function peindreAppareils() {
  const io = E.config.io, s = E.status, m = E.mic;
  const actuel = s.input;
  $('#modele').textContent = m ? m.model : actuel ? actuel.hardware : 'Aucun micro';
  $('#type').textContent = m ? m.kind : actuel ? 'Modèle non répertorié, réglages universels' : 'Branche un micro, il sera reconnu tout seul.';
  $('#conseil').textContent = m ? m.advice : '';
  $('#conseilles').hidden = !m;
  options($('#entree'), E.devices.inputs.filter((d) => !d.cable), io.input, actuel ? `Auto : ${actuel.name}` : 'Automatique');
  options($('#cable'), E.devices.outputs, io.output, 'Automatique');
  options($('#casque'), E.devices.outputs.filter((d) => !d.cable), io.monitor, 'Sortie par défaut de Windows');
  const z = $('#sortie');
  z.classList.toggle('alerte', !s.virtual_mic || !!s.error);
  if (s.error) z.replaceChildren(el('b', { textContent: 'Micro indisponible' }), s.error);
  else if (s.virtual_mic) z.replaceChildren('Dans Discord et tes jeux, choisis ce micro :', el('b', { textContent: s.virtual_mic.name }), 'Dans Discord, désactive aussi Krisp et l\'annulation d\'écho.');
  else {
    const b = el('button', { textContent: 'Télécharger VB-CABLE (gratuit)' });
    b.onclick = () => ouvrir('https://vb-audio.com/Cable/');
    z.replaceChildren(el('b', { textContent: 'Il manque un câble audio virtuel' }), 'Il relie Rustavox à tes jeux. Installe-le une fois, puis redémarre le PC.', b);
  }
}
const envoyerIo = async () => {
  const io = E.config.io;
  await invoke('set_io', { input: io.input, output: io.output, monitor: io.monitor, raw: io.raw }).catch(erreur);
  setTimeout(recharger, 700);
};
async function recharger() { E = { ...E, ...(await invoke('state')) }; peindreAppareils(); peindre(); }
const envoyerOptions = () => invoke('set_options', { options: {
  take_default: E.config.take_default, keep_running: E.config.keep_running, auto_update: E.config.auto_update,
  autostart: E.autostart, hotkey_mute: E.config.hotkey_mute, hotkey_fx: E.config.hotkey_fx } }).catch(erreur).then(recharger);

function raccourci(champ, cle) {
  const joli = (k) => k.replace('Control', 'Ctrl').replace('Shift', 'Maj').replace('Super', 'Win').replace(/Key|Digit/g, '').replaceAll('+', ' + ');
  peintres.push(() => { champ.value = joli(E.config[cle]); });
  champ.onkeydown = (e) => {
    if (e.code === 'Tab') return;
    e.preventDefault();
    if (/^(Control|Shift|Alt|Meta)/.test(e.code)) return;
    if (['Escape', 'Backspace', 'Delete'].includes(e.code)) E.config[cle] = '';
    else {
      const mods = [e.ctrlKey && 'Control', e.altKey && 'Alt', e.shiftKey && 'Shift'].filter(Boolean);
      if (!mods.length && !/^F\d+$/.test(e.code)) return annoncer('Ajoute Ctrl, Alt ou Maj, sinon la touche ne marchera plus ailleurs.');
      E.config[cle] = [...mods, e.code].join('+');
    }
    champ.blur(); envoyerOptions();
  };
}

function peindreProfils() {
  const ul = $('#profils'), l = E.config.profiles;
  ul.replaceChildren(...l.map((p) => {
    const a = el('button', { className: 'second', textContent: 'Charger' }), s = el('button', { className: 'second', textContent: 'Supprimer' });
    a.onclick = () => { P = structuredClone(p.params); envoyer(); peindre(); annoncer(`Profil « ${p.name} » chargé`); };
    s.onclick = async () => { E.config.profiles = await invoke('delete_profile', { name: p.name }); peindreProfils(); };
    return el('li', {}, el('span', { textContent: p.name }), a, s);
  }));
  if (!l.length) ul.append(el('li', { className: 'vide', textContent: 'Aucun profil pour le moment.' }));
}

/* ---------- Spectre ---------- */
const toile = $('#spectre'), ctx = toile.getContext('2d');
let brut = [], propre = [];
const couleur = (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
const ROUILLE = couleur('--rouille'), PATINE = couleur('--patine');
function dessiner(m) {
  const d = devicePixelRatio, L = toile.clientWidth, H = toile.clientHeight;
  if (toile.width !== Math.round(L * d)) { toile.width = Math.round(L * d); toile.height = Math.round(H * d); }
  ctx.setTransform(d, 0, 0, d, 0, 0); ctx.clearRect(0, 0, L, H);
  const n = m.raw.length; if (!n) return;
  const lisser = (v, c) => c.map((x, i) => { const o = v[i] ?? -100; return x > o ? o + 0.55 * (x - o) : o + 0.16 * (x - o); });
  brut = lisser(brut, m.raw); propre = lisser(propre, m.clean);
  const marge = 18, pas = (L - 2 * marge) / n, w = Math.max(2, pas - 3), haut = (v) => Math.max(0, Math.min(1, (v + 88) / 72)) * (H - 70);
  for (let i = 0; i < n; i++) {
    const x = marge + i * pas, a = haut(brut[i]), b = Math.min(haut(propre[i]), Math.max(a, 0));
    ctx.fillStyle = ROUILLE; ctx.fillRect(x, H - a, w, Math.max(0, a - b));
    ctx.fillStyle = PATINE; ctx.fillRect(x, H - Math.max(b, 1.5), w, Math.max(b, 1.5));
  }
}

let gain = 0, mode = 0, dernier = 0, occupe = false;
async function boucle(t) {
  requestAnimationFrame(boucle);
  if (occupe || t - dernier < 30 || document.hidden) return;
  occupe = true; dernier = t;
  try {
    const v = await invoke('live'), m = v.meters, s = v.status;
    dessiner(m);
    $('#vu').style.transform = `scaleX(${Math.max(0, (m.output_db + 60) / 60)})`;
    const delta = P.bypass || !s.running ? 0 : Math.min(0, (m.open ? m.voice_db : -90) - m.input_db);
    gain += 0.12 * (delta - gain);
    $('#retrait').textContent = `${nombre(Math.round(gain)) === '-0' ? 0 : nombre(Math.round(gain) || 0)} dB`;
    $('#etat').textContent = !s.running ? 'Micro indisponible' : P.muted ? 'Micro coupé' : P.bypass ? 'Son brut' : v.mode === 2 ? 'Réécoute : les autres n\'entendent rien' : m.open ? 'Voix détectée' : 'Silence transmis';
    const sn = $('#seuil-niveau');
    sn.style.transform = `scaleX(${Math.max(0, Math.min(1, (m.voice_db + 80) / 60))})`; sn.classList.toggle('ouvert', m.open);
    const note = m.target ? Math.round(m.target) % 12 : -1;
    $$('#piano button').forEach((b) => b.classList.toggle('joue', +b.dataset.note === note));
    if (v.mode !== mode) { if (mode === 1 && v.mode === 0) finEnregistrement(); mode = v.mode; }
    $('#avance').style.transform = `scaleX(${v.progress})`;
    $('#enregistrer').textContent = mode === 1 ? 'Parle, j\'enregistre…' : 'Enregistrer un essai (6 s)';
    $('#boucle').textContent = mode === 2 ? 'Arrêter la réécoute' : 'Réécouter en boucle';
    $('#boucle').setAttribute('aria-pressed', mode === 2);
    $('#ecouter').setAttribute('aria-pressed', v.monitor);
    $('#diagnostic').textContent = `Retard estimé : ${Math.round(s.latency_ms)} ms. Processeur : ${nombre(s.load, 0.1)} % du temps disponible. Coupures : ${s.gaps}.`;
    const cle = JSON.stringify([s.running, s.error, s.input?.id, s.virtual_mic?.id]);
    if (cle !== E.cle) { E.cle = cle; recharger(); }
    if (calibre) avancerCalibrage(v);
  } catch (e) { console.error(e); } finally { occupe = false; }
}

/* ---------- Calibrage ---------- */
const PHRASE = '« Salut, vous m\'entendez bien ? Je règle mon micro en parlant normalement, comme quand on joue le soir. Un, deux, trois, c\'est parti, on y va tous ensemble. »';
let calibre = false;
function avancerCalibrage(v) {
  $('#cal-avance').style.transform = `scaleX(${v.progress})`;
  if (v.progress < 0.3) { $('#cal-titre').textContent = 'Ne dis rien'; $('#cal-texte').textContent = 'J\'écoute le bruit de ta pièce.'; }
  else { $('#cal-titre').textContent = 'Lis à voix haute'; $('#cal-texte').textContent = PHRASE; }
}
async function finEnregistrement() {
  if (!calibre) { $('#boucle').disabled = false; return invoke('take', { action: 'play' }); }
  calibre = false;
  $('#cal-titre').textContent = 'Analyse…'; $('#cal-texte').textContent = ''; $('#cal-avance').style.transform = 'scaleX(1)';
  try {
    const r = await invoke('calibrate_finish');
    $('#cal-titre').textContent = 'C\'est réglé';
    $('#cal-texte').textContent = `Bruit de la pièce : ${nombre(Math.round(r.noise_before))} dB, ramené à ${nombre(Math.round(r.noise_after))} dB. Ta voix est à ${nombre(Math.round(r.voice))} dB, autour de ${Math.round(r.pitch)} Hz. Le timbre et le seuil sont ajustés.`;
  } catch (e) { $('#cal-titre').textContent = 'À refaire'; $('#cal-texte').textContent = e; }
  $('#cal-fermer').textContent = 'Fermer'; $('#boucle').disabled = true;
}

/* ---------- Mise à jour ---------- */
function peindreMaj(v) { const b = $('#maj'); b.hidden = !v; b.disabled = false; b.textContent = `Installer la version ${v}`; }

/* ---------- Démarrage ---------- */
async function demarrer() {
  E = await invoke('state'); P = E.params;
  $$('[data-reglage]').forEach(curseur);
  $$('[data-inter]').forEach((h) => inter(h, () => lire(h.dataset.inter), (v) => changer(h.dataset.inter, v)));
  $$('[data-option]').forEach((h) => { const k = h.dataset.option, o = () => (k === 'autostart' ? E : E.config); inter(h, () => o()[k], (v) => { o()[k] = v; peindre(); envoyerOptions(); }); });
  $$('[data-io]').forEach((h) => inter(h, () => E.config.io.raw, (v) => { E.config.io.raw = v; peindre(); envoyerIo(); }));
  $$('[data-choix] button').forEach((b) => {
    b.setAttribute('role', 'radio');
    b.onclick = () => changer('engine', b.dataset.v);
    peintres.push(() => b.setAttribute('aria-checked', P.engine === b.dataset.v));
  });
  construireVoix();
  raccourci($('#rac-mute'), 'hotkey_mute'); raccourci($('#rac-fx'), 'hotkey_fx');

  const vol = $('#volume');
  vol.oninput = () => changer('volume', Math.abs(vol.value - 100) < 4 ? 100 : +vol.value);
  vol.ondblclick = () => changer('volume', 100);
  peintres.push(() => {
    remplir(vol, P.volume); $('#volume-val').textContent = `${Math.round(P.volume)} %`; $('#volume-val').classList.toggle('fort', P.volume > 150);
    $('#couper').setAttribute('aria-pressed', P.muted); $('#couper').textContent = P.muted ? 'Micro coupé. Rouvrir' : 'Couper le micro';
    $('#avant').setAttribute('aria-pressed', P.bypass); $('#apres').setAttribute('aria-pressed', !P.bypass);
    $('#seuil-trait').style.left = `${((P.gate_threshold + 80) / 60) * 100}%`;
  });
  $('#couper').onclick = () => changer('muted', !P.muted);
  $('#avant').onclick = () => changer('bypass', true); $('#apres').onclick = () => changer('bypass', false);
  $('#ecouter').onclick = (e) => invoke('set_monitor', { on: e.currentTarget.getAttribute('aria-pressed') !== 'true' });
  $('#enregistrer').onclick = () => invoke('take', { action: mode === 1 ? 'stop' : 'record' });
  $('#boucle').onclick = () => invoke('take', { action: mode === 2 ? 'stop' : 'play' });
  $('#conseilles').onclick = () => invoke('mic_preset').then(() => annoncer('Réglages conseillés appliqués'));
  $('#neutre').onclick = () => {
    for (const k of ['bass', 'mud', 'mid', 'presence', 'air', 'clarity', 'compress', 'warmth', 'deess']) P[k] = 0;
    P.auto_level = false; envoyer(); peindre(); annoncer('Timbre remis à zéro : ta voix sans coloration');
  };
  $('#entree').onchange = (e) => { E.config.io.input = e.target.value || null; envoyerIo(); };
  $('#cable').onchange = (e) => { E.config.io.output = e.target.value || null; envoyerIo(); };
  $('#casque').onchange = (e) => { E.config.io.monitor = e.target.value || null; envoyerIo(); };

  $('#calibrer').onclick = () => { calibre = true; $('#cal-fermer').textContent = 'Annuler'; $('#calibrage').showModal(); invoke('take', { action: 'calibrate' }); };
  $('#cal-fermer').onclick = () => $('#calibrage').close();
  $('#calibrage').onclose = () => { if (calibre) { calibre = false; mode = 0; invoke('take', { action: 'stop' }); } };

  $$('nav [role=tab]').forEach((b, i, tous) => {
    b.onclick = () => { tous.forEach((t) => { t.setAttribute('aria-selected', t === b); t.tabIndex = t === b ? 0 : -1; $(`#p-${t.dataset.onglet}`).hidden = t !== b; }); $('.pages').scrollTop = 0; };
    b.onkeydown = (e) => { const s = { ArrowRight: 1, ArrowLeft: -1 }[e.key]; if (s) { const c = tous[(i + s + tous.length) % tous.length]; c.click(); c.focus(); } };
  });
  $('#nouveau-profil').onsubmit = async (e) => {
    e.preventDefault(); const n = $('#nom-profil').value;
    E.config.profiles = await invoke('save_profile', { name: n }); $('#nom-profil').value = ''; peindreProfils(); annoncer(`Profil « ${n} » enregistré`);
  };
  $('#version').textContent = `Version ${E.version}`;
  $('#chercher-maj').onclick = async (e) => {
    const b = e.currentTarget; b.disabled = true;
    try { const v = await invoke('check_update'); annoncer(v ? `La version ${v} est disponible` : 'Rustavox est à jour'); }
    catch { annoncer('Impossible de joindre GitHub. Vérifie ta connexion.'); } finally { b.disabled = false; }
  };
  $('#maj').onclick = (e) => { e.currentTarget.disabled = true; invoke('install_update').catch((x) => { peindreMaj(E.update); erreur(x); }); };
  $('#reduire').onclick = () => fenetre.minimize(); $('#fermer').onclick = () => fenetre.close();

  await listen('params', (e) => { P = e.payload; peindre(); });
  await listen('devices', recharger);
  await listen('update', (e) => { E.update = e.payload; peindreMaj(e.payload); });
  await listen('update-progress', (e) => { const b = $('#maj'); b.hidden = false; b.disabled = true; b.textContent = `Mise à jour : ${Math.round((e.payload ?? 0) * 100)} %`; });
  await listen('update-failed', () => { peindreMaj(E.update); annoncer('La mise à jour a échoué. Réessaie avec le bouton en haut.'); });
  document.addEventListener('contextmenu', (e) => e.preventDefault());
  peindreMaj(E.update); peindreProfils(); peindreAppareils(); peindre();
  requestAnimationFrame(boucle);
}
demarrer().catch(erreur);
