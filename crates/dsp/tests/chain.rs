use rustavox_dsp::{filters::Limiter, voice::*, *};

/// Voyelle synthétique : impulsions glottales dans trois formants.
fn vowel(hz: impl Fn(f32) -> f32, secs: f32) -> Vec<f32> {
    let mut f = [filters::Biquad::default(); 3];
    for (b, (c, q)) in f.iter_mut().zip([(700.0, 7.0), (1200.0, 9.0), (2600.0, 12.0)]) {
        b.peak(c, q, 24.0);
    }
    let mut ph = 0.0;
    let mut lp = 0.0;
    (0..(secs * SR) as usize)
        .map(|i| {
            ph += hz(i as f32 / SR) / SR;
            let p = if ph >= 1.0 { ph -= 1.0; 1.0 } else { 0.0 };
            lp += 0.15 * (p - lp);
            f.iter_mut().fold(lp * 0.3, |a, b| b.run(a))
        })
        .collect()
}

/// Médiane de la hauteur mesurée dans la seconde moitié du signal.
fn pitch_of(x: &[f32]) -> f32 {
    let mut d = PitchDetector::new();
    let mut v: Vec<f32> = x.chunks_exact(FRAME).map(|c| d.push(c)).skip(x.len() / FRAME / 2).filter(|h| *h > 0.0).collect();
    assert!(!v.is_empty(), "aucune hauteur détectée");
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}
fn shift(x: &[f32], fx: &Fx) -> Vec<f32> {
    let mut s = VoiceShifter::new();
    let mut out = vec![0.0; x.len() / FRAME * FRAME];
    for (i, o) in x.chunks_exact(FRAME).zip(out.chunks_exact_mut(FRAME)) {
        s.process(i, o, fx);
    }
    out
}
fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

#[test]
fn detecte_la_hauteur() {
    for hz in [80.0, 110.0, 155.0, 220.0, 330.0, 440.0] {
        let got = pitch_of(&vowel(|_| hz, 1.0));
        assert!(cents(got, hz).abs() < 15.0, "{hz} Hz lu {got}");
    }
}

#[test]
fn transpose_juste() {
    for hz in [100.0, 180.0, 260.0] {
        for st in [-8.0, -4.0, 3.0, 7.0, 12.0] {
            let want: f32 = hz * 2f32.powf(st / 12.0);
            if want > 600.0 || want < 68.0 { continue; }
            let got = pitch_of(&shift(&vowel(|_| hz, 1.5), &Fx { enabled: true, pitch: st, ..Fx::default() }));
            assert!(cents(got, want).abs() < 25.0, "{hz} Hz {st:+} : voulu {want}, obtenu {got}");
        }
    }
}

#[test]
fn le_formant_ne_change_pas_la_note() {
    for f in [-5.0, 5.0] {
        let got = pitch_of(&shift(&vowel(|_| 150.0, 1.5), &Fx { enabled: true, formant: f, ..Fx::default() }));
        assert!(cents(got, 150.0).abs() < 25.0, "formant {f} : {got}");
    }
}

#[test]
fn autotune_tombe_sur_la_note() {
    // 40 cents au-dessus du La2 : doit revenir à 110 Hz.
    let fx = Fx { enabled: true, autotune: true, tune_speed: 100.0, scale: Scale::Minor, key: 9, ..Fx::default() };
    let got = pitch_of(&shift(&vowel(|_| 112.57, 1.5), &fx));
    assert!(cents(got, 110.0).abs() < 15.0, "obtenu {got}");
    // Une voix qui glisse doit sortir en paliers.
    let out = shift(&vowel(|t| 110.0 * 2f32.powf(t / 6.0), 3.0), &fx);
    let mut d = PitchDetector::new();
    let hz: Vec<f32> = out.chunks_exact(FRAME).map(|c| d.push(c)).skip(20).filter(|h| *h > 0.0).collect();
    let near = hz.iter().filter(|h| {
        let m = hz_to_midi(**h);
        (m - m.round()).abs() < 0.25
    }).count();
    assert!(near * 10 > hz.len() * 8, "{near}/{} proches d'une note", hz.len());
}

#[test]
fn robot_monotone() {
    let fx = Fx { enabled: true, robot: 120.0, ..Fx::default() };
    for hz in [100.0, 170.0] {
        let got = pitch_of(&shift(&vowel(|_| hz, 1.5), &fx));
        assert!(cents(got, 120.0).abs() < 30.0, "{hz} -> {got}");
    }
}

#[test]
fn le_limiteur_tient() {
    let mut l = Limiter::new();
    for k in 0..200 {
        let mut x: Vec<f32> = (0..FRAME).map(|i| (i as f32 * 0.05).sin() * if k % 20 < 10 { 0.1 } else { 6.0 }).collect();
        l.run(&mut x);
        assert!(x.iter().all(|v| v.abs() <= Limiter::CEIL + 1e-4));
    }
}

#[test]
fn volume_de_0_a_200() {
    let level = |vol: f32| {
        let p = Params { volume: vol, bypass: true, ..Params::default() };
        let mut c = Chain::new(p);
        let mut e = 0.0;
        for k in 0..60 {
            let mut f = [0f32; FRAME];
            for (i, s) in f.iter_mut().enumerate() {
                *s = 0.1 * ((k * FRAME + i) as f32 * 0.03).sin();
            }
            c.process(&mut f);
            e = c.meters.output_db;
        }
        e
    };
    let (a, b) = (level(100.0), level(200.0));
    assert!((b - a - 6.02).abs() < 0.3, "200 % = +6 dB, obtenu {}", b - a);
    assert!(level(0.0) < -85.0);
}

#[test]
fn toutes_les_voix_restent_saines() {
    let x = vowel(|t| 130.0 + 30.0 * (t * 4.0).sin(), 2.0);
    for v in voices::all() {
        let mut c = Chain::new(Params { fx: v.fx, gate: false, engine: NoiseEngine::Off, volume: 200.0, ..Params::default() });
        let (mut peak, mut e, mut n) = (0f32, 0f32, 0);
        for b in x.chunks_exact(FRAME) {
            let mut f: Frame = b.try_into().unwrap();
            c.process(&mut f);
            peak = f.iter().fold(peak, |a, s| a.max(s.abs()));
            e += f.iter().map(|s| s * s).sum::<f32>();
            n += FRAME;
        }
        let rms = filters::to_db((e / n as f32).sqrt());
        println!("{:16} crête {:.2} niveau {rms:.1} dB", v.id, peak);
        assert!(peak <= Limiter::CEIL + 1e-3 && peak.is_finite(), "{}", v.id);
        assert!(rms > -32.0, "{} trop faible : {rms}", v.id);
    }
}

#[test]
fn reglages_abimes_sans_danger() {
    let mut p = Params { volume: f32::NAN, bass: 1e9, ..Params::default() };
    p.fx.key = -3;
    p.sanitize();
    assert!(p.volume == 0.0 && p.bass == 12.0 && p.fx.key == 9);
    let mut c = Chain::new(p);
    let mut f = [f32::INFINITY; FRAME];
    for _ in 0..50 {
        c.process(&mut f);
        assert!(f.iter().all(|v| v.is_finite()));
        f = [f32::NAN; FRAME];
    }
}

#[test]
fn calibrage_sans_voix_refuse() {
    let mut p = Params::default();
    assert!(calibrate::calibrate(&vec![0.001; 480_000], &mut p).is_err());
    assert_eq!(p, Params::default());
}

/// VOIX=fichier.f32 : trois secondes de bruit, puis de la parole.
#[test]
#[ignore]
fn calibrage_sur_fichier() {
    let b = std::fs::read(std::env::var("VOIX").unwrap()).unwrap();
    let x: Vec<f32> = b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    let mut p = Params::default();
    println!("{:?}", calibrate::calibrate(&x[..480_000], &mut p).unwrap());
    println!("{p:?}");
    let parle = calibrate::calibrate(&x[200_000..600_000], &mut p.clone());
    assert!(parle.is_err(), "voix pendant le silence non détectée");
}
