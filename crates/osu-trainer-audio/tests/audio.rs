use osu_trainer_audio::{decode_file, encode_mp3, Audio, Mp3Quality};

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
