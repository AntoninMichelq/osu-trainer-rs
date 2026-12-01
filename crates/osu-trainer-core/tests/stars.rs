use osu_trainer_core::{Beatmap, EditSettings, StarRating};

/// Map synthétique : 180 BPM, 400 cercles en sauts 1/2 + quelques streams.
fn jump_map() -> Beatmap {
    let mut s = String::from(
        "osu file format v14\n\n[General]\nAudioFilename: audio.mp3\nMode: 0\n\n[Metadata]\nTitle:Jumps\nArtist:Test\nCreator:4nto\nVersion:Extra\nTags:\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:4\nOverallDifficulty:8\nApproachRate:9\nSliderMultiplier:1.8\nSliderTickRate:1\n\n[Events]\n\n[TimingPoints]\n1000,333.333333333333,4,2,1,60,1,0\n\n[HitObjects]\n",
    );
    let positions = [(64, 64), (448, 320), (448, 64), (64, 320), (256, 32), (256, 352)];
    let mut t = 1000.0;
    for i in 0..400 {
        let (x, y) = positions[i % positions.len()];
        let ty = if i % 16 == 0 { 5 } else { 1 };
        s.push_str(&format!("{x},{y},{},{ty},0,0:0:0:0:\n", t as i64));
        // sauts en 1/2, et un stream de 8 notes en 1/4 toutes les 32 notes
        t += if (i % 32) >= 24 { 333.333333 / 4.0 } else { 333.333333 / 2.0 };
    }
    Beatmap::parse(&s).unwrap()
}

#[test]
fn etoiles_de_base() {
    let sr = StarRating::of(&jump_map(), false).unwrap();
    assert!(sr.stars > 2.0 && sr.stars < 12.0, "{sr:?}");
    assert!(sr.aim > 0.0 && sr.speed > 0.0, "{sr:?}");
    assert_eq!(sr.max_combo, 400);
    assert!(sr.max_pp > 0.0);
}

#[test]
fn map_acceleree_comme_un_mod_de_vitesse() {
    let map = jump_map();
    let out = EditSettings { rate: 1.3, ..Default::default() }.apply(&map);
    assert!(!out.requires_dt);
    let ours = out.star_rating().unwrap();

    // Référence : rosu-pp sur la map d'origine jouée 1.3x plus vite, avec les mêmes AR/OD.
    let bytes = map.to_osu_string().into_bytes();
    let rmap = rosu_pp::Beatmap::from_bytes(&bytes).unwrap();
    let reference = rosu_pp::Difficulty::new()
        .clock_rate(1.3)
        .ar(out.values.ar as f32, true)
        .od(out.values.od as f32, true)
        .lazer(false)
        .calculate(&rmap)
        .stars();
    let original = StarRating::of(&map, false).unwrap().stars;
    println!("origine {original:.3}*, 1.3x {:.3}*, référence {reference:.3}*", ours.stars);
    assert!(ours.stars > original * 1.15);
    assert!((ours.stars - reference).abs() / reference < 0.01, "{} vs {reference}", ours.stars);
}

#[test]
fn map_en_dt_egale_original_dt() {
    let map = jump_map();
    let out = EditSettings { rate: 1.5, ..Default::default() }.apply(&map);
    assert!(out.requires_dt);
    let ours = out.star_rating().unwrap().stars;
    let dt = StarRating::of(&map, true).unwrap().stars;
    assert!((ours - dt).abs() < 1e-6, "{ours} vs {dt}");
}
