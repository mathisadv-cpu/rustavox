//! Changement de hauteur, formants et autotune par PSOLA (synthèse synchrone à la période).
//!
//! La voix est découpée en grains centrés sur chaque période vocale. Rapprocher ou écarter
//! les grains change la note ; lire chaque grain plus ou moins vite change le timbre.
//! Les deux réglages sont donc indépendants.
use crate::filters::{Biquad, Osc};
use crate::params::{Fx, Scale};
use crate::{FRAME, SR};

const HIST: usize = 8192;
const MASK: usize = HIST - 1;
/// Retard ajouté quand un effet de hauteur est actif (32 ms).
pub const LATENCY: usize = 1536;
const MAX_HALF: f32 = 740.0;
const MIN_HZ: f32 = 66.0;
const MAX_HZ: f32 = 620.0;
const UNVOICED: f32 = 240.0;

/// Détection de hauteur (NSDF / McLeod) sur le signal décimé à 24 kHz.
pub struct PitchDetector {
    lp: [Biquad; 2],
    buf: Vec<f32>,
}
impl PitchDetector {
    const WIN: usize = 720;
    const MAXLAG: usize = (24000.0 / MIN_HZ) as usize;
    pub fn new() -> Self {
        let mut f = Biquad::default();
        f.lowpass(1600.0, 0.7);
        Self { lp: [f; 2], buf: vec![0.0; Self::WIN + Self::MAXLAG + 2] }
    }
    /// Renvoie la fréquence en Hz, ou 0 si le son n'est pas voisé.
    pub fn push(&mut self, x: &[f32]) -> f32 {
        let add = x.len() / 2;
        self.buf.drain(..add);
        for p in x.chunks_exact(2) {
            let a = self.lp[0].run(p[0]);
            self.lp[1].run(a);
            let b = self.lp[0].run(p[1]);
            let y = self.lp[1].run(b);
            self.buf.push(y);
        }
        let b = &self.buf;
        let w = Self::WIN;
        let e0: f32 = b[..w].iter().map(|v| v * v).sum();
        if e0 / (w as f32) < 1e-7 {
            return 0.0;
        }
        let minlag = (24000.0 / MAX_HZ) as usize;
        let mut n = vec![0f32; Self::MAXLAG + 2];
        let mut e1: f32 = e0;
        for lag in 1..Self::MAXLAG + 2 {
            e1 += b[lag + w - 1].powi(2) - b[lag - 1].powi(2);
            if lag + 1 >= minlag {
                let c: f32 = b[..w].iter().zip(&b[lag..lag + w]).map(|(x, y)| x * y).sum();
                n[lag] = 2.0 * c / (e0 + e1 + 1e-9);
            }
        }
        let peaks: Vec<usize> = (minlag.max(2)..Self::MAXLAG)
            .filter(|&l| n[l] > 0.3 && n[l] >= n[l - 1] && n[l] > n[l + 1])
            .collect();
        let best = peaks.iter().map(|&l| n[l]).fold(0f32, f32::max);
        if best < 0.62 {
            return 0.0;
        }
        let l = *peaks.iter().find(|&&l| n[l] > 0.94 * best).unwrap();
        let (a, c, d) = (n[l - 1], n[l], n[l + 1]);
        let den = a - 2.0 * c + d;
        let off = if den.abs() > 1e-9 { (0.5 * (a - d) / den).clamp(-0.5, 0.5) } else { 0.0 };
        24000.0 / (l as f32 + off)
    }
}

#[derive(Clone, Copy)]
struct Mark {
    pos: f64,
    period: f32,
    voiced: bool,
}

struct Synth {
    ts: f64,
    ola: Vec<f32>,
    norm: Vec<f32>,
}
impl Synth {
    fn new() -> Self {
        Self { ts: 0.0, ola: vec![0.0; HIST], norm: vec![0.0; HIST] }
    }
}

pub fn hz_to_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}
fn semis(s: f32) -> f32 {
    2f32.powf(s / 12.0)
}

/// Note de la gamme la plus proche, avec hystérésis pour éviter les hésitations.
fn snap(midi: f32, key: i32, scale: Scale, held: Option<f32>) -> f32 {
    let base = midi.round() as i32;
    let ok = |n: i32| scale.notes().contains(&(n - key).rem_euclid(12));
    let near = (base - 6..=base + 6)
        .filter(|&n| ok(n))
        .min_by(|a, b| (*a as f32 - midi).abs().total_cmp(&(*b as f32 - midi).abs()))
        .unwrap_or(base) as f32;
    match held {
        Some(h) if ok(h as i32) && (h - midi).abs() < (near - midi).abs() + 0.25 => h,
        _ => near,
    }
}

pub struct VoiceShifter {
    det: PitchDetector,
    hist: Vec<f32>,
    low: Vec<f32>,
    lp: Biquad,
    written: usize,
    marks: std::collections::VecDeque<Mark>,
    synths: [Synth; 3],
    corr: f32,
    held: Option<f32>,
    vib: Osc,
    pub hz: f32,
    /// Note visée par l'autotune (MIDI), 0 si aucune.
    pub target: f32,
}

impl VoiceShifter {
    pub fn new() -> Self {
        let mut lp = Biquad::default();
        lp.lowpass(900.0, 0.7);
        Self {
            det: PitchDetector::new(),
            hist: vec![0.0; HIST],
            low: vec![0.0; HIST],
            lp,
            written: 0,
            marks: Default::default(),
            synths: [Synth::new(), Synth::new(), Synth::new()],
            corr: 0.0,
            held: None,
            vib: Osc::default(),
            hz: 0.0,
            target: 0.0,
        }
    }

    pub fn needed(fx: &Fx) -> bool {
        fx.enabled
            && (fx.pitch != 0.0
                || fx.formant != 0.0
                || fx.autotune
                || fx.robot > 0.0
                || fx.vibrato > 0.0
                || (fx.harmony_mix > 0.0 && (fx.harmony1 != 0.0 || fx.harmony2 != 0.0)))
    }

    fn at(&self, p: f64) -> f32 {
        let i = p.floor();
        let t = (p - i) as f32;
        let i = i as isize;
        let g = |k: isize| self.hist[(i + k).max(0) as usize & MASK];
        let (a, b, c, d) = (g(-1), g(0), g(1), g(2));
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }

    /// Place les repères d'analyse, un par période, calés sur la forme d'onde.
    fn extend_marks(&mut self, period: f32, voiced: bool) {
        let end = self.written as f64;
        if self.marks.back().map_or(true, |m| end - m.pos > 4000.0) {
            self.marks.clear();
            self.marks.push_back(Mark { pos: end - 1400.0, period: UNVOICED, voiced: false });
        }
        loop {
            let last = *self.marks.back().unwrap();
            let guess = last.pos + period as f64;
            let reach = if voiced { period * 0.5 } else { 0.0 };
            if guess + (period + reach) as f64 + 4.0 > end || guess < 0.0 {
                break;
            }
            let pos = if !voiced {
                guess
            } else if !last.voiced {
                // Début de voyelle : on part du pic le plus fort de la période.
                let (mut bp, mut bv) = (guess, -1.0);
                for k in -(period as i32) / 2..=(period as i32) / 2 {
                    let p = guess + k as f64;
                    let v = self.low[p.max(0.0) as usize & MASK].abs();
                    if v > bv {
                        (bp, bv) = (p, v);
                    }
                }
                bp
            } else {
                let half = (period * 0.5) as i32;
                let search = (period * 0.14) as i32;
                let (mut bk, mut bv) = (0, f32::MIN);
                let peak = (-half..=half)
                    .map(|i| self.low[(guess as isize + i as isize).max(0) as usize & MASK].abs())
                    .fold(1e-6, f32::max);
                for k in -search..=search {
                    let (mut c, mut ea, mut eb) = (0.0, 1e-9, 1e-9);
                    let mut i = -half;
                    while i <= half {
                        let a = self.low[(last.pos as isize + i as isize).max(0) as usize & MASK];
                        let b = self.low[(guess as isize + (k + i) as isize).max(0) as usize & MASK];
                        c += a * b;
                        ea += a * a;
                        eb += b * b;
                        i += 3;
                    }
                    let here = self.low[(guess as isize + k as isize).max(0) as usize & MASK].abs();
                    let v = c / (ea * eb as f32).sqrt() + 0.12 * here / peak;
                    if v > bv {
                        (bk, bv) = (k, v);
                    }
                }
                guess + bk as f64
            };
            self.marks.push_back(Mark { pos, period, voiced });
        }
        while self.marks.len() > 2 && end - self.marks[0].pos > (HIST - 1600) as f64 {
            self.marks.pop_front();
        }
    }

    /// Traite un bloc ; `out` est en retard de `LATENCY` échantillons.
    pub fn process(&mut self, x: &[f32], out: &mut [f32], fx: &Fx) {
        for &s in x {
            self.hist[self.written & MASK] = s;
            self.low[self.written & MASK] = self.lp.run(s);
            self.written += 1;
        }
        self.hz = self.det.push(x);
        let voiced = self.hz > 0.0;
        let period = if voiced { SR / self.hz } else { UNVOICED };
        self.extend_marks(period, voiced);

        // Correction de hauteur, lissée selon la vitesse demandée.
        self.target = 0.0;
        if voiced && fx.autotune && fx.robot == 0.0 {
            let midi = hz_to_midi(self.hz);
            let note = snap(midi, fx.key, fx.scale, self.held);
            self.held = Some(note);
            self.target = note;
            let tau = 260.0 * (1.0 - fx.tune_speed / 100.0).powi(2);
            let k = if tau < 1.0 { 0.0 } else { (-(FRAME as f32 * 1000.0 / SR) / tau).exp() };
            self.corr = (note - midi) + k * (self.corr - (note - midi));
        } else if !fx.autotune {
            self.corr = 0.0;
            self.held = None;
        }
        let wob = (0..x.len()).map(|_| self.vib.next(5.6)).last().unwrap_or(0.0);
        let bend = fx.pitch + self.corr + wob * fx.vibrato / 100.0 * 1.2;

        out.fill(0.0);
        let end = self.written as f64 - LATENCY as f64;
        let start = end - x.len() as f64;
        let hm = fx.harmony_mix / 100.0;
        let voices = [(0.0, 1.0), (fx.harmony1, hm), (fx.harmony2, hm)];
        let total: f32 = 1.0 + 0.6 * voices[1..].iter().filter(|v| v.0 != 0.0).map(|v| v.1).sum::<f32>();
        for (v, &(offset, level)) in voices.iter().enumerate() {
            let on = v == 0 || (offset != 0.0 && level > 0.0);
            self.render(v, on, bend + offset, fx, start, end);
            let sy = &mut self.synths[v];
            for (i, o) in out.iter_mut().enumerate() {
                let p = (start + i as f64).max(0.0) as usize & MASK;
                *o += sy.ola[p] / sy.norm[p].max(1.0) * level / total;
                sy.ola[p] = 0.0;
                sy.norm[p] = 0.0;
            }
        }
    }

    fn render(&mut self, v: usize, on: bool, shift: f32, fx: &Fx, start: f64, end: f64) {
        if !on || end < 1600.0 {
            self.synths[v].ts = end + MAX_HALF as f64;
            return;
        }
        let mut ts = self.synths[v].ts;
        if ts < start - 2000.0 || ts > end + 3000.0 {
            ts = start + MAX_HALF as f64;
        }
        let formant = semis(fx.formant);
        // Chaque voix ajoutée est très légèrement désaccordée pour sonner comme un chœur.
        let detune = [0.0, 0.07, -0.06][v];
        while ts - (MAX_HALF as f64) < end {
            let m = self
                .marks
                .iter()
                .min_by(|a, b| (a.pos - ts).abs().total_cmp(&(b.pos - ts).abs()))
                .copied()
                .unwrap();
            let (step, half) = if m.voiced {
                let step = if fx.robot > 0.0 {
                    SR / (fx.robot * semis(shift))
                } else {
                    m.period / semis(shift + detune)
                };
                (step.clamp(40.0, 1400.0), (m.period / formant).min(MAX_HALF))
            } else {
                (UNVOICED, UNVOICED)
            };
            // Ne jamais lire au-delà de ce qui a été capté.
            let half = half.min(((self.written as f64 - m.pos - 3.0) as f32 / formant).max(32.0));
            let (lo, hi) = ((ts - half as f64).ceil(), (ts + half as f64).floor());
            let mut p = lo;
            while p <= hi {
                let d = p - ts;
                let w = 0.5 + 0.5 * (std::f32::consts::PI * d as f32 / half).cos();
                let s = self.at(m.pos + d * formant as f64);
                let i = p.max(0.0) as usize & MASK;
                if p >= start {
                    self.synths[v].ola[i] += s * w;
                    self.synths[v].norm[i] += w;
                }
                p += 1.0;
            }
            ts += step as f64;
        }
        self.synths[v].ts = ts;
    }
}
