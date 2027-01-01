//! Rustavox : chaîne de traitement de la voix, 48 kHz mono, blocs de 10 ms.
pub mod calibrate;
pub mod filters;
pub mod params;
pub mod spectrum;
pub mod voice;
pub mod voices;

use df::tract::{DfParams, DfTract, RuntimeParams};
use filters::*;
use ndarray::{ArrayView2, ArrayViewMut2};
use nnnoiseless::DenoiseState;
pub use params::{Fx, NoiseEngine, Params, Scale};
use spectrum::Spectrum;
use voice::VoiceShifter;

pub const SR: f32 = 48000.0;
pub const FRAME: usize = 480;
pub type Frame = [f32; FRAME];

/// Ce que l'interface affiche en direct.
#[derive(Clone, Default, serde::Serialize)]
pub struct Meters {
    pub input_db: f32,
    pub output_db: f32,
    /// Niveau de la voix après nettoyage, avant la porte.
    pub voice_db: f32,
    /// Probabilité que le son soit de la voix, 0 à 1.
    pub voice: f32,
    pub open: bool,
    pub compress_db: f32,
    pub leveler_db: f32,
    pub hz: f32,
    pub target: f32,
    pub raw: Vec<f32>,
    pub clean: Vec<f32>,
}

struct Eq {
    low_cut: [Biquad; 2],
    bands: [Biquad; 5],
}

pub struct Chain {
    p: Params,
    dfn: Option<DfTract>,
    rnn: Box<DenoiseState<'static>>,
    vad: Box<DenoiseState<'static>>,
    rnn_dry: Frame,
    eq: Eq,
    gate_delay: Frame,
    gate_gain: f32,
    hold: f32,
    level: f32,
    comp: Compressor,
    deess: Deesser,
    exciter: Biquad,
    dc: Biquad,
    shifter: VoiceShifter,
    shift_mix: f32,
    ring: Osc,
    radio: [Biquad; 4],
    muffle: [Biquad; 2],
    echo: Echo,
    reverb: Reverb,
    volume: f32,
    limiter: Limiter,
    spec_raw: Spectrum,
    spec_clean: Spectrum,
    pub meters: Meters,
}

fn rms_db(x: &[f32]) -> f32 {
    to_db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()).max(-90.0)
}

impl Chain {
    /// Charge les modèles : à appeler depuis le fil audio, avant d'ouvrir les flux.
    pub fn new(p: Params) -> Self {
        let dfn = DfTract::new(DfParams::default(), &RuntimeParams::default_with_ch(1)).ok();
        let mut exciter = Biquad::default();
        exciter.highpass(3200.0, 0.7);
        let mut dc = Biquad::default();
        dc.highpass(20.0, 0.7);
        let mut c = Self {
            p: p.clone(),
            dfn,
            rnn: DenoiseState::new(),
            vad: DenoiseState::new(),
            rnn_dry: [0.0; FRAME],
            eq: Eq { low_cut: Default::default(), bands: Default::default() },
            gate_delay: [0.0; FRAME],
            gate_gain: 0.0,
            hold: 0.0,
            level: 0.0,
            comp: Compressor::default(),
            deess: Deesser::new(),
            exciter,
            dc,
            shifter: VoiceShifter::new(),
            shift_mix: 0.0,
            ring: Osc::default(),
            radio: Default::default(),
            muffle: Default::default(),
            echo: Echo::new(),
            reverb: Reverb::new(),
            volume: 0.0,
            limiter: Limiter::new(),
            spec_raw: Spectrum::new(),
            spec_clean: Spectrum::new(),
            meters: Meters::default(),
        };
        c.set_params(p);
        c
    }

    /// Vrai si le modèle DeepFilterNet est disponible.
    pub fn has_max(&self) -> bool {
        self.dfn.is_some()
    }

    pub fn set_params(&mut self, mut p: Params) {
        p.sanitize();
        for (f, q) in self.eq.low_cut.iter_mut().zip([0.541, 1.307]) {
            if p.low_cut >= 20.0 { f.highpass(p.low_cut, q) } else { f.identity() }
        }
        let b = &mut self.eq.bands;
        b[0].shelf(130.0, p.bass, false);
        b[1].peak(320.0, 1.0, p.mud);
        b[2].peak(1200.0, 0.8, p.mid);
        b[3].peak(3600.0, 0.9, p.presence);
        b[4].shelf(9000.0, p.air, true);
        let r = p.fx.radio / 100.0;
        for f in &mut self.radio[..2] {
            f.highpass(60.0 + 480.0 * r, 0.75);
        }
        for f in &mut self.radio[2..] {
            f.lowpass(12000.0 * (2600.0f32 / 12000.0).powf(r), 0.75);
        }
        for f in &mut self.muffle {
            f.lowpass(14000.0 * (420.0f32 / 14000.0).powf(p.fx.muffle / 100.0), 0.75);
        }
        if let Some(d) = &mut self.dfn {
            // 100 % : aucune limite. En dessous, on garde une part d'ambiance.
            d.set_atten_lim(if p.strength >= 99.5 { 100.0 } else { 3.0 + p.strength * 0.42 });
            d.set_pf_beta(if p.extra_clean { 0.02 } else { 0.0 });
        }
        if !p.fx.enabled || p.fx.echo == 0.0 {
            self.echo.clear();
        }
        if !p.fx.enabled || p.fx.reverb == 0.0 {
            self.reverb.clear();
        }
        self.p = p;
    }

    /// Retard total ajouté par la chaîne, en ms (hors tampons Windows).
    pub fn latency_ms(&self) -> f32 {
        let mut n = FRAME + 96;
        if !self.p.bypass {
            n += FRAME;
            n += match self.p.engine {
                NoiseEngine::Off => 0,
                NoiseEngine::Light => FRAME,
                NoiseEngine::Max => 3 * FRAME,
            };
            if VoiceShifter::needed(&self.p.fx) {
                n += voice::LATENCY;
            }
        }
        n as f32 * 1000.0 / SR
    }

    fn denoise(&mut self, x: &mut Frame) {
        let keep = 1.0 - self.p.strength / 100.0;
        match self.p.engine {
            NoiseEngine::Off => {}
            NoiseEngine::Max if self.dfn.is_some() => {
                let mut y = [0f32; FRAME];
                let ok = self.dfn.as_mut().unwrap().process(
                    ArrayView2::from_shape((1, FRAME), &x[..]).unwrap(),
                    ArrayViewMut2::from_shape((1, FRAME), &mut y[..]).unwrap(),
                );
                if ok.is_ok() {
                    *x = y;
                }
            }
            _ => {
                let scaled = x.map(|v| v * 32767.0);
                let mut y = [0f32; FRAME];
                self.rnn.process_frame(&mut y, &scaled);
                let dry = std::mem::replace(&mut self.rnn_dry, *x);
                for i in 0..FRAME {
                    x[i] = y[i] / 32767.0 * (1.0 - keep) + dry[i] * keep;
                }
            }
        }
    }

    fn gate(&mut self, x: &mut Frame) {
        let scaled = x.map(|v| v * 32767.0);
        let mut sink = [0f32; FRAME];
        let prob = self.vad.process_frame(&mut sink, &scaled);
        let lvl = rms_db(x);
        self.meters.voice = prob;
        self.meters.voice_db = lvl;
        // Seuil plus haut pour ouvrir que pour rester ouvert : pas de hachures.
        let was = self.hold > 0.0;
        let (need_p, need_l) = if was { (0.25, self.p.gate_threshold - 6.0) } else { (0.55, self.p.gate_threshold) };
        if prob > need_p && lvl > need_l {
            self.hold = self.p.gate_hold;
        } else {
            self.hold = (self.hold - 10.0).max(0.0);
        }
        let open = self.hold > 0.0;
        self.meters.open = open || !self.p.gate;
        // 10 ms d'avance : la première consonne n'est pas coupée.
        std::mem::swap(x, &mut self.gate_delay);
        let want = if open || !self.p.gate { 1.0 } else { 0.0 };
        let k = if want > self.gate_gain { coef(2.5) } else { coef(45.0) };
        for s in x {
            self.gate_gain = want + k * (self.gate_gain - want);
            *s *= self.gate_gain;
        }
    }

    fn polish(&mut self, x: &mut Frame) {
        for s in x.iter_mut() {
            for b in &mut self.eq.bands {
                *s = b.run(*s);
            }
        }
        // Niveleur lent, figé pendant les silences.
        if self.p.auto_level {
            let l = rms_db(x);
            if self.meters.open && self.meters.voice > 0.6 && l > -60.0 {
                let want = (-21.0 - l).clamp(-10.0, 20.0);
                let speed = if want < self.level { 0.05 } else { 0.012 };
                self.level += speed * (want - self.level);
            }
        } else {
            self.level *= 0.9;
        }
        self.meters.leveler_db = self.level;
        let g = db(self.level);
        x.iter_mut().for_each(|s| *s *= g);
        self.comp.run(x, self.p.compress);
        self.meters.compress_db = self.comp.reduction;
        self.deess.run(x, self.p.deess);
        let (w, c) = (self.p.warmth / 100.0, self.p.clarity / 100.0);
        for s in x.iter_mut() {
            if w > 0.0 {
                let d = 1.0 + 3.0 * w;
                let sat = (*s * d + 0.08 * w).tanh() / d;
                *s += w * (sat - *s);
            }
            let h = self.exciter.run(*s);
            if c > 0.0 {
                // Harmoniques créées à partir des aigus : plus de netteté sans monter le souffle.
                *s += c * 0.55 * (h * 5.0).tanh() * 0.2;
            }
            *s = self.dc.run(*s);
        }
    }

    fn effects(&mut self, x: &mut Frame) {
        let fx = self.p.fx.clone();
        let want = if VoiceShifter::needed(&fx) { 1.0 } else { 0.0 };
        let mut wet = [0f32; FRAME];
        self.shifter.process(x, &mut wet, &fx);
        self.meters.hz = self.shifter.hz;
        self.meters.target = self.shifter.target;
        let from = self.shift_mix;
        self.shift_mix = want;
        for i in 0..FRAME {
            let m = from + (want - from) * i as f32 / FRAME as f32;
            x[i] += m * (wet[i] - x[i]);
        }
        if !fx.enabled {
            return;
        }
        if fx.ring_mix > 0.0 && fx.ring > 0.0 {
            let m = fx.ring_mix / 100.0;
            for s in x.iter_mut() {
                let o = self.ring.next(fx.ring);
                *s = *s * (1.0 - m) + *s * o * m * 1.4;
            }
        }
        if fx.drive > 0.0 {
            let d = fx.drive / 100.0;
            let g = 1.0 + 24.0 * d * d + 3.0 * d;
            for s in x.iter_mut() {
                *s = (*s * g).tanh() * (0.9 - 0.45 * d) * (1.0 - (1.0 - d).powi(6)) + *s * (1.0 - d).powi(6);
            }
        }
        if fx.radio > 0.0 {
            for s in x.iter_mut() {
                *s = self.radio.iter_mut().fold(*s, |a, f| f.run(a));
            }
        }
        if fx.muffle > 0.0 {
            for s in x.iter_mut() {
                *s = self.muffle.iter_mut().fold(*s, |a, f| f.run(a));
            }
        }
        if fx.echo > 0.0 {
            self.echo.run(x, fx.echo / 100.0, fx.echo_time);
        }
        if fx.reverb > 0.0 {
            self.reverb.run(x, fx.reverb / 100.0, fx.reverb_size / 100.0);
        }
    }

    /// Traite 10 ms de son sur place.
    pub fn process(&mut self, x: &mut Frame) {
        x.iter_mut().for_each(|v| if !v.is_finite() { *v = 0.0 });
        self.meters.input_db = rms_db(x);
        self.spec_raw.push(x);
        if !self.p.bypass {
            for s in x.iter_mut() {
                for f in &mut self.eq.low_cut {
                    *s = f.run(*s);
                }
            }
            self.denoise(x);
            self.gate(x);
            self.spec_clean.push(x);
            self.polish(x);
            self.effects(x);
        } else {
            self.meters.open = true;
            self.spec_clean.push(x);
        }
        let want = if self.p.muted { 0.0 } else { self.p.volume / 100.0 };
        let from = self.volume;
        self.volume = want;
        for (i, s) in x.iter_mut().enumerate() {
            *s *= from + (want - from) * (i + 1) as f32 / FRAME as f32;
        }
        if x.iter().any(|v| !v.is_finite()) {
            self.recover();
            x.fill(0.0);
        }
        self.limiter.run(x);
        self.meters.output_db = rms_db(x);
    }

    /// Spectres avant/après ; calculés seulement quand la fenêtre est visible.
    pub fn update_spectrum(&mut self) {
        self.meters.raw = self.spec_raw.bands();
        self.meters.clean = self.spec_clean.bands();
    }

    fn recover(&mut self) {
        let p = self.p.clone();
        for f in self.eq.bands.iter_mut().chain(&mut self.eq.low_cut).chain(&mut self.radio).chain(&mut self.muffle) {
            f.reset();
        }
        self.exciter.reset();
        self.dc.reset();
        self.comp = Compressor::default();
        self.deess = Deesser::new();
        self.shifter = VoiceShifter::new();
        self.limiter = Limiter::new();
        self.echo.clear();
        self.reverb.clear();
        self.level = 0.0;
        self.set_params(p);
    }
}
