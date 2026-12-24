use osu_trainer_audio::{convert_file, decode_file, encode_mp3, Audio, ConvertOptions, Mp3Quality};

const SR: u32 = 44_100;
const ONSETS: [f64; 5] = [0.5, 1.0, 1.5, 2.0, 2.5];

/// 3 s de stéréo : des « notes » de 120 ms à 440 Hz aux instants ONSETS, silence ailleurs.
fn bursts() -> Audio {
    let frames = 3 * SR as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f64 / SR as f64;
        let on = ONSETS.iter().any(|o| t >= *o && t < o + 0.12);
        let v = if on { (0.5 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()) as f32 } else { 0.0 };
        samples.push(v);
        samples.push(v);
    }
    Audio { sample_rate: SR, channels: 2, samples }
}

fn sine(freq: f64, secs: f64) -> Audio {
    let frames = (secs * SR as f64) as usize;
    let samples = (0..frames)
        .flat_map(|i| {
            let v = (0.5 * (2.0 * std::f64::consts::PI * freq * i as f64 / SR as f64).sin()) as f32;
            [v, v]
        })
        .collect();
    Audio { sample_rate: SR, channels: 2, samples }
}

/// Instants (s) où le son démarre après un silence.
fn onsets(a: &Audio) -> Vec<f64> {
    let mut res = Vec::new();
    let mut silent_for = usize::MAX;
    for (i, f) in a.samples.chunks(a.channels).enumerate() {
        if f[0].abs() > 0.05 {
            if silent_for > SR as usize / 20 {
                res.push(i as f64 / a.sample_rate as f64);
            }
            silent_for = 0;
        } else {
            silent_for = silent_for.saturating_add(1);
        }
    }
    res
}

/// Fréquence estimée par passages à zéro, sur le milieu du signal.
fn frequency(a: &Audio) -> f64 {
    let left: Vec<f32> = a.samples.iter().step_by(a.channels).copied().collect();
    let mid = &left[left.len() / 4..3 * left.len() / 4];
    let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    crossings as f64 / (mid.len() as f64 / SR as f64)
}

fn assert_onsets(a: &Audio, rate: f64, tol_ms: f64) {
    let got = onsets(a);
    assert_eq!(got.len(), ONSETS.len(), "attaques trouvées : {got:?}");
    for (g, o) in got.iter().zip(ONSETS) {
        let expected = o / rate;
        assert!((g - expected).abs() * 1000.0 < tol_ms, "attaque à {g:.4}s, attendue à {expected:.4}s ({got:?})");
    }
}

#[test]
fn sans_pitch_garde_la_note_et_le_timing() {
    for rate in [1.5, 1.2, 0.75] {
        let out = bursts().change_speed(rate, false).unwrap();
        assert_eq!(out.frames(), (3.0 * SR as f64 / rate).round() as usize);
        // Le vocodeur de phase étale un peu l'attaque : petit décalage constant toléré.
        assert_onsets(&out, rate, 15.0);
        let got = onsets(&out);
        let spread = got.iter().zip(ONSETS).map(|(g, o)| (g - o / rate) * 1000.0).fold((f64::MAX, f64::MIN), |(lo, hi), e| (lo.min(e), hi.max(e)));
        assert!(spread.1 - spread.0 < 4.0, "timing irrégulier : {spread:?} ms");
        let f = frequency(&sine(440.0, 3.0).change_speed(rate, false).unwrap());
        assert!((f - 440.0).abs() < 5.0, "rate {rate} : {f} Hz au lieu de 440");
    }
}

#[test]
fn avec_pitch_monte_la_note() {
    for rate in [1.5, 0.75] {
        let out = bursts().change_speed(rate, true).unwrap();
        assert_eq!(out.frames(), (3.0 * SR as f64 / rate).round() as usize);
        assert_onsets(&out, rate, 2.0);
        let f = frequency(&sine(440.0, 3.0).change_speed(rate, true).unwrap());
        assert!((f - 440.0 * rate).abs() < 5.0, "rate {rate} : {f} Hz au lieu de {}", 440.0 * rate);
    }
}

#[test]
fn mp3_reste_cale() {
    let dir = std::env::temp_dir().join(format!("osu-trainer-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for q in [Mp3Quality::Normal, Mp3Quality::High] {
        let path = dir.join(format!("{q:?}.mp3"));
        std::fs::write(&path, encode_mp3(&bursts(), q).unwrap()).unwrap();
        let back = decode_file(&path).unwrap();
        assert_eq!(back.sample_rate, SR);
        assert_eq!(back.channels, 2);
        assert!((back.duration_secs() - 3.0).abs() < 0.03, "durée {}", back.duration_secs());
        assert_onsets(&back, 1.0, 2.0);
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
#[ignore]
fn mesures() {
    for rate in [1.5, 1.2, 0.75] {
        for pitch in [false, true] {
            let o = onsets(&bursts().change_speed(rate, pitch).unwrap());
            let d: Vec<String> = o.iter().zip(ONSETS).map(|(g, e)| format!("{:+.2}", (g - e / rate) * 1000.0)).collect();
            println!("rate {rate} pitch {pitch}: écarts ms {d:?}");
        }
    }
}

/// La conversion en flux doit donner exactement le même mp3 que les étapes
/// faites une par une sur la chanson entière.
#[test]
fn conversion_en_flux_identique() {
    let dir = std::env::temp_dir().join(format!("osu-trainer-flux-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, dst) = (dir.join("src.mp3"), dir.join("dst.mp3"));
    std::fs::write(&src, encode_mp3(&bursts(), Mp3Quality::Normal).unwrap()).unwrap();
    for rate in [1.0, 1.23, 0.75] {
        for change_pitch in [false, true] {
            let opts = ConvertOptions { rate, change_pitch, quality: Mp3Quality::Normal };
            convert_file(&src, &dst, &opts).unwrap();
            let whole = decode_file(&src).unwrap().change_speed(rate, change_pitch).unwrap();
            assert!(std::fs::read(&dst).unwrap() == encode_mp3(&whole, Mp3Quality::Normal).unwrap(), "rate {rate} pitch {change_pitch}");
        }
    }
    // Un échec ne laisse ni mp3 ni fichier temporaire.
    let bad = dir.join("bad.mp3");
    std::fs::write(&bad, b"pas un mp3").unwrap();
    let out = dir.join("out.mp3");
    let opts = ConvertOptions { rate: 1.2, change_pitch: false, quality: Mp3Quality::Normal };
    assert!(convert_file(&bad, &out, &opts).is_err());
    assert!(!out.exists() && !dir.join("out.mp3.part").exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// Un long silence au milieu ne doit ni décaler la suite ni ajouter de bruit.
#[test]
fn silence_au_milieu() {
    let mut a = bursts();
    let tail = a.samples.clone();
    a.samples.resize(a.samples.len() + 5 * SR as usize * 2, 0.0);
    a.samples.extend(tail);
    for rate in [1.5, 3.0, 0.75] {
        let out = a.change_speed(rate, false).unwrap();
        let got = onsets(&out);
        let expected: Vec<f64> = ONSETS.iter().chain(&ONSETS.map(|o| o + 8.0)).map(|o| o / rate).collect();
        assert_eq!(got.len(), expected.len(), "rate {rate} : {got:?}");
        for (g, e) in got.iter().zip(&expected) {
            assert!((g - e).abs() < 0.03, "rate {rate} : {g} au lieu de {e}");
        }
    }
}
