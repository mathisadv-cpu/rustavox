//! Briques de base : filtres, dynamique, réverbération.
use crate::SR;
use std::f32::consts::{PI, TAU};

pub fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}
pub fn to_db(v: f32) -> f32 {
    20.0 * v.max(1e-9).log10()
}
/// Coefficient d'un lissage exponentiel de constante `ms`.
pub fn coef(ms: f32) -> f32 {
    (-1.0 / (ms * 0.001 * SR)).exp()
}

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    fn set(&mut self, b: [f32; 3], a: [f32; 3]) {
        self.b = [b[0] / a[0], b[1] / a[0], b[2] / a[0]];
        self.a = [a[1] / a[0], a[2] / a[0]];
    }
    pub fn identity(&mut self) {
        self.b = [1.0, 0.0, 0.0];
        self.a = [0.0, 0.0];
    }
    pub fn highpass(&mut self, f: f32, q: f32) {
        let (s, c) = (TAU * f / SR).sin_cos();
        let al = s / (2.0 * q);
        self.set([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]);
    }
    pub fn lowpass(&mut self, f: f32, q: f32) {
        let (s, c) = (TAU * f / SR).sin_cos();
        let al = s / (2.0 * q);
        self.set([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]);
    }
    pub fn peak(&mut self, f: f32, q: f32, gain: f32) {
        let g = 10f32.powf(gain / 40.0);
        let (s, c) = (TAU * f / SR).sin_cos();
        let al = s / (2.0 * q);
        self.set([1.0 + al * g, -2.0 * c, 1.0 - al * g], [1.0 + al / g, -2.0 * c, 1.0 - al / g]);
    }
    pub fn shelf(&mut self, f: f32, gain: f32, high: bool) {
        let g = 10f32.powf(gain / 40.0);
        let (s, c) = (TAU * f / SR).sin_cos();
        let al = s / 2.0 * 2f32.sqrt();
        let r = 2.0 * g.sqrt() * al;
        let k = if high { -1.0 } else { 1.0 };
        self.set(
            [
                g * ((g + 1.0) - k * (g - 1.0) * c + r),
                k * 2.0 * g * ((g - 1.0) - k * (g + 1.0) * c),
                g * ((g + 1.0) - k * (g - 1.0) * c - r),
            ],
            [
                (g + 1.0) + k * (g - 1.0) * c + r,
                k * -2.0 * ((g - 1.0) + k * (g + 1.0) * c),
                (g + 1.0) + k * (g - 1.0) * c - r,
            ],
        );
    }
    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }
}

/// Compresseur à genou doux, avec compensation de gain modérée.
#[derive(Default)]
pub struct Compressor {
    env: f32,
    pub reduction: f32,
}
impl Compressor {
    pub fn run(&mut self, buf: &mut [f32], amount: f32) {
        if amount < 0.5 {
            self.reduction = 0.0;
            return;
        }
        let a = amount / 100.0;
        let (thr, ratio, knee) = (-18.0 - 12.0 * a, 1.5 + 3.5 * a, 8.0);
        let makeup = db(-(thr) * (1.0 - 1.0 / ratio) * 0.35);
        let (att, rel) = (coef(6.0), coef(140.0));
        let mut worst = 0f32;
        for x in buf {
            let l = x.abs();
            let k = if l > self.env { att } else { rel };
            self.env = l + k * (self.env - l);
            let over = to_db(self.env) - thr;
            let over = if over <= -knee / 2.0 {
                0.0
            } else if over < knee / 2.0 {
                (over + knee / 2.0).powi(2) / (2.0 * knee)
            } else {
                over
            };
            let red = over * (1.0 - 1.0 / ratio);
            worst = worst.max(red);
            *x *= db(-red) * makeup;
        }
        self.reduction = worst;
    }
}

/// Atténue les « s » et « ch » seulement quand ils dominent la voix.
pub struct Deesser {
    hp: Biquad,
    hi: f32,
    full: f32,
    gain: f32,
}
impl Deesser {
    pub fn new() -> Self {
        let mut hp = Biquad::default();
        hp.highpass(5200.0, 0.7);
        Self { hp, hi: 0.0, full: 0.0, gain: 1.0 }
    }
    pub fn run(&mut self, buf: &mut [f32], amount: f32) {
        if amount < 0.5 {
            return;
        }
        let a = amount / 100.0;
        let (fast, slow, smooth) = (coef(4.0), coef(60.0), coef(3.0));
        for x in buf {
            let h = self.hp.run(*x);
            self.hi = h.abs() + fast * (self.hi - h.abs());
            self.full = x.abs() + slow * (self.full - x.abs());
            let ratio = self.hi / (self.full + 1e-5);
            let limit = 0.75 - 0.5 * a;
            let target = if ratio > limit { (limit / ratio).max(1.0 - 0.85 * a) } else { 1.0 };
            self.gain = target + smooth * (self.gain - target);
            *x -= h * (1.0 - self.gain);
        }
    }
}

/// Limiteur à anticipation (2 ms) : le volume à 200 % ne sature jamais.
pub struct Limiter {
    delay: [f32; Self::LA],
    peaks: [f32; Self::LA],
    pos: usize,
    gain: f32,
}
impl Limiter {
    const LA: usize = 96;
    pub const CEIL: f32 = 0.891; // -1 dBFS
    pub fn new() -> Self {
        Self { delay: [0.0; Self::LA], peaks: [0.0; Self::LA], pos: 0, gain: 1.0 }
    }
    pub fn run(&mut self, buf: &mut [f32]) {
        let (att, rel) = (coef(0.35), coef(90.0));
        for x in buf {
            let out = self.delay[self.pos];
            self.delay[self.pos] = *x;
            self.peaks[self.pos] = x.abs();
            self.pos = (self.pos + 1) % Self::LA;
            let peak = self.peaks.iter().fold(0f32, |a, &b| a.max(b));
            let want = if peak > Self::CEIL { Self::CEIL / peak } else { 1.0 };
            let k = if want < self.gain { att } else { rel };
            self.gain = want + k * (self.gain - want);
            *x = (out * self.gain).clamp(-Self::CEIL, Self::CEIL);
        }
    }
}

pub struct Echo {
    buf: Vec<f32>,
    pos: usize,
    lp: f32,
}
impl Echo {
    pub fn new() -> Self {
        Self { buf: vec![0.0; SR as usize], pos: 0, lp: 0.0 }
    }
    pub fn run(&mut self, x: &mut [f32], mix: f32, ms: f32) {
        let n = self.buf.len();
        let d = ((ms * 0.001 * SR) as usize).clamp(1, n - 1);
        let (fb, wet) = (0.2 + 0.4 * mix, 0.7 * mix);
        for s in x {
            let y = self.buf[(self.pos + n - d) % n];
            self.lp += 0.45 * (y - self.lp);
            self.buf[self.pos] = *s + self.lp * fb;
            self.pos = (self.pos + 1) % n;
            *s += y * wet;
        }
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
        self.lp = 0.0;
    }
}

/// Réverbération de type Freeverb, en mono.
pub struct Reverb {
    combs: Vec<(Vec<f32>, usize, f32)>,
    alls: Vec<(Vec<f32>, usize)>,
}
impl Reverb {
    pub fn new() -> Self {
        let s = |n: usize| (n as f32 * SR / 44100.0) as usize;
        Self {
            combs: [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617]
                .iter().map(|&n| (vec![0.0; s(n)], 0, 0.0)).collect(),
            alls: [556, 441, 341, 225].iter().map(|&n| (vec![0.0; s(n)], 0)).collect(),
        }
    }
    pub fn run(&mut self, x: &mut [f32], mix: f32, size: f32) {
        let fb = 0.7 + 0.27 * size;
        for s in x {
            let input = *s * 0.02;
            let mut y = 0.0;
            for (b, p, lp) in &mut self.combs {
                let o = b[*p];
                *lp = o * 0.72 + *lp * 0.28;
                b[*p] = input + *lp * fb;
                *p = (*p + 1) % b.len();
                y += o;
            }
            for (b, p) in &mut self.alls {
                let o = b[*p];
                b[*p] = y + o * 0.5;
                *p = (*p + 1) % b.len();
                y = o - y;
            }
            *s = *s * (1.0 - 0.45 * mix) + y * 3.0 * mix;
        }
    }
    pub fn clear(&mut self) {
        for (b, _, lp) in &mut self.combs {
            b.fill(0.0);
            *lp = 0.0;
        }
        for (b, _) in &mut self.alls {
            b.fill(0.0);
        }
    }
}

/// Oscillateur sinus simple.
#[derive(Default)]
pub struct Osc(f32);
impl Osc {
    #[inline]
    pub fn next(&mut self, hz: f32) -> f32 {
        self.0 += hz / SR;
        if self.0 >= 1.0 {
            self.0 -= 1.0;
        }
        (self.0 * 2.0 * PI).sin()
    }
}
