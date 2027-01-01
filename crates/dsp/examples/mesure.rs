//! Banc d'essai de l'anti-bruit : mesure voix.wav [dossier de sortie]
//! Mélange une voix propre avec ventilateur + clavier et compare avant/après.
use rustavox_dsp::{filters::*, *};
struct Rng(u32);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 17; self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}
fn rms(x: &[f32]) -> f32 { (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt() }
/// SI-SDR en dB, au meilleur décalage.
fn sdr(clean: &[f32], y: &[f32]) -> (f32, usize) {
    let n = clean.len() - 6000;
    let dot = |d: usize, st: usize| (0..n).step_by(st).map(|i| clean[i] * y[i + d]).sum::<f32>();
    let d = (0..5000).max_by(|a, b| dot(*a, 7).total_cmp(&dot(*b, 7))).unwrap();
    let cc: f32 = clean[..n].iter().map(|v| v * v).sum();
    let a = dot(d, 1) / cc;
    let e: f32 = (0..n).map(|i| (y[i + d] - a * clean[i]).powi(2)).sum();
    (10.0 * (a * a * cc / e).log10(), d)
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let v: Vec<f32> = hound::WavReader::open(&a[1]).unwrap().samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
    let mut clean = vec![0.0; 72000];
    clean.extend(&v);
    clean.extend(vec![0.0; 72000]);
    clean.truncate(clean.len() / FRAME * FRAME);
    let k = 0.06 / rms(&v);
    clean.iter_mut().for_each(|s| *s *= k);
    let mut r = Rng(1234567);
    let (mut lp, mut lp2, mut click) = (0.0, 0.0, 0.0f32);
    let noisy: Vec<f32> = clean.iter().enumerate().map(|(i, c)| {
        let w = r.f();
        lp += 0.02 * (w - lp);
        lp2 += 0.2 * (w - lp2);
        let fan = lp * 0.16 + lp2 * 0.035 + 0.006 * (i as f32 * 0.0157).sin();
        if i % 9000 == 4000 { click = 0.35; }
        click *= 0.9975;
        c + fan + click * r.f() * 0.5
    }).collect();
    let quiet = |x: &[f32]| to_db(rms(&x[24000..66000]));
    let speech = |x: &[f32]| to_db(rms(&x[76000..x.len() - 76000]));
    println!("{:24} silence {:6.1} dB   parole {:6.1} dB   fidélité {:5.1} dB", "entrée bruitée", quiet(&noisy), speech(&noisy), sdr(&clean, &noisy).0);
    let flat = Params { compress: 0.0, warmth: 0.0, clarity: 0.0, deess: 0.0, auto_level: false, bass: 0.0, mud: 0.0, mid: 0.0, presence: 0.0, air: 0.0, low_cut: 0.0, ..Params::default() };
    for (name, p) in [
        ("léger, sans coupure", Params { engine: NoiseEngine::Light, gate: false, ..flat.clone() }),
        ("max, sans coupure", Params { gate: false, ..flat.clone() }),
        ("max + coupure", flat.clone()),
        ("réglages d'origine", Params::default()),
        ("max, sur voix propre", flat.clone()),
    ] {
        let mut c = Chain::new(p);
        let src = if name.contains("propre") { &clean } else { &noisy };
        let mut y = Vec::new();
        for b in src.chunks_exact(FRAME) { let mut f: Frame = b.try_into().unwrap(); c.process(&mut f); y.extend(f); }
        let (s, d) = sdr(&clean, &y);
        println!("{name:24} silence {:6.1} dB   parole {:6.1} dB   fidélité {s:5.1} dB   retard {:.1} ms (annoncé {:.1})", quiet(&y).max(-120.0), speech(&y), d as f32 / 48.0, c.latency_ms());
        if let Some(dir) = a.get(2) {
            let spec = hound::WavSpec { channels: 1, sample_rate: 48000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
            let mut w = hound::WavWriter::create(format!("{dir}/{}.wav", name.replace([' ', ','], "_")), spec).unwrap();
            y.iter().for_each(|s| w.write_sample(*s).unwrap());
        }
    }
}
