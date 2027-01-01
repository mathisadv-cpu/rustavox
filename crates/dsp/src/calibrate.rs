//! Réglage automatique à partir d'un enregistrement : silence puis lecture d'une phrase.
use crate::{filters::to_db, *};
use serde::Serialize;

pub const SILENCE_S: f32 = 3.0;
pub const SPEECH_S: f32 = 7.0;

#[derive(Serialize, Debug, Clone)]
pub struct Report {
    /// Bruit de la pièce avant et après nettoyage, niveau de la voix (dBFS).
    pub noise_before: f32,
    pub noise_after: f32,
    pub voice: f32,
    /// Hauteur médiane de la voix, en Hz.
    pub pitch: f32,
}

/// Bandes : graves, bas-médiums, médiums, présence, air.
const BANDS: [(f32, f32); 5] = [(90.0, 220.0), (250.0, 480.0), (800.0, 1900.0), (2600.0, 5000.0), (8000.0, 14000.0)];
/// Équilibre visé par bande, relatif à la moyenne des cinq (voix parlée, rendu « podcast »).
const TARGET: [f32; 5] = [12.0, 9.5, 1.5, -5.0, -18.0];

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Modifie `p` d'après l'enregistrement. Erreur si aucune voix n'a été entendue.
pub fn calibrate(take: &[f32], p: &mut Params) -> Result<Report, &'static str> {
    let flat = Params {
        engine: if p.engine == NoiseEngine::Light { NoiseEngine::Light } else { NoiseEngine::Max },
        gate: false, auto_level: false, compress: 0.0, warmth: 0.0, clarity: 0.0, deess: 0.0,
        bass: 0.0, mud: 0.0, mid: 0.0, presence: 0.0, air: 0.0, low_cut: 50.0,
        ..Params::default()
    };
    let mut c = Chain::new(flat);
    let split = ((SILENCE_S - 0.4) * SR) as usize / FRAME;
    let (mut before, mut after, mut level, mut pitch) = (vec![], vec![], vec![], vec![]);
    let mut talked = 0;
    let mut sum = vec![0f32; spectrum::BANDS];
    for (i, b) in take.chunks_exact(FRAME).enumerate() {
        let mut f: Frame = b.try_into().unwrap();
        c.process(&mut f);
        let m = &c.meters;
        if i < split {
            if i > 30 {
                before.push(m.input_db);
                after.push(m.voice_db);
                talked += (m.voice > 0.7 && m.voice_db > -55.0) as usize;
            }
        } else if m.voice > 0.7 && m.voice_db > -65.0 {
            level.push(m.voice_db);
            if m.hz > 0.0 {
                pitch.push(m.hz);
            }
            c.update_spectrum();
            for (s, v) in sum.iter_mut().zip(&c.meters.clean) {
                *s += v;
            }
        }
    }
    if talked * 5 > before.len() {
        return Err("J'ai entendu une voix pendant le silence. Recommence en attendant le signal pour parler.");
    }
    if level.len() < 120 || before.is_empty() {
        return Err("Je n'ai pas entendu assez de voix. Rapproche-toi du micro et recommence.");
    }
    let count = level.len() as f32;
    let band = |lo: f32, hi: f32| {
        let v: Vec<f32> = (0..spectrum::BANDS).filter(|&k| (lo..hi).contains(&spectrum::center(k))).map(|k| sum[k] / count).collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    let got = BANDS.map(|(a, b)| band(a, b));
    let mean = got.iter().sum::<f32>() / 5.0;
    // Demi-correction bornée : on équilibre, on ne dénature pas.
    let fix = |i: usize, lo: f32, hi: f32| (((TARGET[i] - (got[i] - mean)) * 0.5).clamp(lo, hi) * 2.0).round() / 2.0;
    p.bass = fix(0, -4.0, 4.0);
    p.mud = fix(1, -5.0, 1.0);
    p.mid = fix(2, -3.0, 3.0);
    p.presence = fix(3, -2.0, 5.0);
    p.air = fix(4, -3.0, 5.0);

    let voice = median(&mut level);
    let quiet = level[level.len() / 10];
    let noise_before = median(&mut before);
    after.sort_by(f32::total_cmp);
    let worst = after[after.len() * 95 / 100];
    let hz = if pitch.is_empty() { 130.0 } else { median(&mut pitch) };
    p.low_cut = (hz * 0.72 / 5.0).round() * 5.0;
    p.low_cut = p.low_cut.clamp(60.0, 130.0);
    // Entre le bruit restant et la voix la plus basse, plus près de la voix si possible.
    p.gate_threshold = (quiet - 10.0).max(worst + 6.0).min(voice - 12.0).clamp(-70.0, -32.0).round();
    p.auto_level = true;
    Ok(Report { noise_before, noise_after: worst.max(-90.0), voice, pitch: hz })
}

/// Niveau d'un extrait, utile aux essais.
pub fn level_db(x: &[f32]) -> f32 {
    to_db((x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt())
}
