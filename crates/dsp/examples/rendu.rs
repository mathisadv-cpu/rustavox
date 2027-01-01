//! Traite un fichier WAV 48 kHz : rendu entree.wav sortie.wav [params.json | voix:<id>]
use rustavox_dsp::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut r = hound::WavReader::open(&a[1]).expect("lecture");
    let sp = r.spec();
    assert_eq!(sp.sample_rate, 48000);
    let x: Vec<f32> = match sp.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|s| s.unwrap()).collect(),
        _ => r.samples::<i32>().map(|s| s.unwrap() as f32 / (1i64 << (sp.bits_per_sample - 1)) as f32).collect(),
    };
    let mut p = Params::default();
    if let Some(s) = a.get(3) {
        match s.strip_prefix("voix:") {
            Some(id) => p.fx = voices::all().into_iter().find(|v| v.id == id).expect("voix inconnue").fx,
            None => p = serde_json::from_str(s).expect("params"),
        }
    }
    let mut c = Chain::new(p);
    let spec = hound::WavSpec { channels: 1, sample_rate: 48000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(&a[2], spec).unwrap();
    let (mut worst, t0) = (0u128, std::time::Instant::now());
    let mono: Vec<f32> = x.chunks(sp.channels as usize).map(|c| c[0]).collect();
    for b in mono.chunks_exact(FRAME) {
        let mut f: Frame = b.try_into().unwrap();
        let t = std::time::Instant::now();
        c.process(&mut f);
        worst = worst.max(t.elapsed().as_micros());
        f.iter().for_each(|s| w.write_sample(*s).unwrap());
    }
    w.finalize().unwrap();
    let n = mono.len() / FRAME;
    println!("{n} blocs, {:.0} µs en moyenne, {worst} µs au pire (budget 10000), retard {:.1} ms", t0.elapsed().as_micros() as f32 / n as f32, c.latency_ms());
}
