//! Tous les réglages de la chaîne, tels qu'ils sont sauvegardés et envoyés par l'interface.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoiseEngine {
    Off,
    /// RNNoise : très léger, latence minimale.
    Light,
    /// DeepFilterNet3 : le plus efficace.
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    Chromatic,
    Major,
    Minor,
    Pentatonic,
    Blues,
}

impl Scale {
    pub fn notes(self) -> &'static [i32] {
        match self {
            Scale::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::Pentatonic => &[0, 3, 5, 7, 10],
            Scale::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    /// Volume de sortie en pourcentage, 0 à 200.
    pub volume: f32,
    pub muted: bool,
    /// Laisse passer le son brut (comparaison avant/après).
    pub bypass: bool,

    pub engine: NoiseEngine,
    /// 0 à 100 : part du bruit retirée.
    pub strength: f32,
    /// Passe supplémentaire sur les résidus (DeepFilterNet uniquement).
    pub extra_clean: bool,
    /// Coupe complètement le micro entre les phrases.
    pub gate: bool,
    /// Niveau minimal (dBFS) pour ouvrir le micro.
    pub gate_threshold: f32,
    /// Temps d'ouverture après la dernière syllabe, en ms.
    pub gate_hold: f32,

    /// Coupe-bas en Hz (0 = désactivé).
    pub low_cut: f32,
    /// Égaliseur, en dB.
    pub bass: f32,
    pub mud: f32,
    pub mid: f32,
    pub presence: f32,
    pub air: f32,
    /// 0 à 100.
    pub deess: f32,
    pub compress: f32,
    pub warmth: f32,
    pub clarity: f32,
    /// Ramène la voix vers un niveau constant.
    pub auto_level: bool,

    pub fx: Fx,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fx {
    pub enabled: bool,
    /// Identifiant de la voix choisie (pour l'interface).
    pub voice: String,
    /// Demi-tons.
    pub pitch: f32,
    /// Demi-tons : taille apparente du conduit vocal.
    pub formant: f32,
    pub autotune: bool,
    /// 0 à 11, 0 = Do.
    pub key: i32,
    pub scale: Scale,
    /// 0 à 100 : 100 = correction instantanée.
    pub tune_speed: f32,
    /// Hauteur fixe en Hz (0 = désactivé), donne la voix de robot.
    pub robot: f32,
    /// Deux voix ajoutées, en demi-tons (0 = désactivées), et leur niveau.
    pub harmony1: f32,
    pub harmony2: f32,
    pub harmony_mix: f32,
    /// Modulation en anneau, Hz et dosage.
    pub ring: f32,
    pub ring_mix: f32,
    pub vibrato: f32,
    pub drive: f32,
    /// Bande passante étroite : 0 = pleine bande, 100 = talkie-walkie.
    pub radio: f32,
    /// Étouffe les aigus, 0 à 100.
    pub muffle: f32,
    pub echo: f32,
    /// ms.
    pub echo_time: f32,
    pub reverb: f32,
    pub reverb_size: f32,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            enabled: false,
            voice: "naturelle".into(),
            pitch: 0.0,
            formant: 0.0,
            autotune: false,
            key: 0,
            scale: Scale::Chromatic,
            tune_speed: 60.0,
            robot: 0.0,
            harmony1: 0.0,
            harmony2: 0.0,
            harmony_mix: 0.0,
            ring: 0.0,
            ring_mix: 0.0,
            vibrato: 0.0,
            drive: 0.0,
            radio: 0.0,
            muffle: 0.0,
            echo: 0.0,
            echo_time: 260.0,
            reverb: 0.0,
            reverb_size: 50.0,
        }
    }
}

impl Default for Params {
    fn default() -> Self {
        Self {
            volume: 100.0,
            muted: false,
            bypass: false,
            engine: NoiseEngine::Max,
            strength: 100.0,
            extra_clean: true,
            gate: true,
            gate_threshold: -55.0,
            gate_hold: 280.0,
            low_cut: 80.0,
            bass: 1.0,
            mud: -2.0,
            mid: 0.0,
            presence: 2.5,
            air: 2.0,
            deess: 35.0,
            compress: 40.0,
            warmth: 15.0,
            clarity: 25.0,
            auto_level: true,
            fx: Fx::default(),
        }
    }
}

impl Params {
    /// Ramène chaque valeur dans une plage sûre : un fichier de réglages abîmé
    /// ne doit jamais pouvoir envoyer un son assourdissant.
    pub fn sanitize(&mut self) {
        fn c(v: &mut f32, lo: f32, hi: f32) {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { lo.max(0.0).min(hi) };
        }
        c(&mut self.volume, 0.0, 200.0);
        c(&mut self.strength, 0.0, 100.0);
        c(&mut self.gate_threshold, -80.0, -20.0);
        c(&mut self.gate_hold, 50.0, 1000.0);
        c(&mut self.low_cut, 0.0, 300.0);
        for v in [&mut self.bass, &mut self.mud, &mut self.mid, &mut self.presence, &mut self.air] {
            c(v, -12.0, 12.0);
        }
        for v in [&mut self.deess, &mut self.compress, &mut self.warmth, &mut self.clarity] {
            c(v, 0.0, 100.0);
        }
        let f = &mut self.fx;
        c(&mut f.pitch, -24.0, 24.0);
        c(&mut f.formant, -12.0, 12.0);
        f.key = f.key.rem_euclid(12);
        c(&mut f.robot, 0.0, 400.0);
        if f.robot > 0.0 {
            f.robot = f.robot.max(50.0);
        }
        c(&mut f.harmony1, -24.0, 24.0);
        c(&mut f.harmony2, -24.0, 24.0);
        c(&mut f.ring, 0.0, 2000.0);
        c(&mut f.echo_time, 40.0, 900.0);
        for v in [
            &mut f.tune_speed, &mut f.harmony_mix, &mut f.ring_mix, &mut f.vibrato, &mut f.drive,
            &mut f.radio, &mut f.muffle, &mut f.echo, &mut f.reverb, &mut f.reverb_size,
        ] {
            c(v, 0.0, 100.0);
        }
    }
}
