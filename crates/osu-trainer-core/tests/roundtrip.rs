use osu_trainer_core::{Beatmap, EditSettings, HitObjectKind};

const MAP: &str = include_str!("fixtures/test_insane.osu");

#[test]
fn reecriture_identique_sans_modif() {
    let map = Beatmap::parse(MAP).unwrap();
    assert_eq!(map.to_osu_string(), MAP);
    let bom = format!("\u{feff}{MAP}");
    assert_eq!(Beatmap::parse(&bom).unwrap().to_osu_string(), bom);
}

#[test]
fn lecture_des_valeurs() {
    let map = Beatmap::parse(MAP).unwrap();
    assert_eq!(map.audio_filename(), Some("audio.mp3"));
    assert_eq!((map.hp(), map.cs(), map.od(), map.ar()), (5.0, 4.0, 8.0, 9.0));
    let bpm = map.bpm_info().unwrap();
    assert!((bpm.min - 180.0).abs() < 1e-6, "{bpm:?}");
    assert!((bpm.max - 200.0).abs() < 1e-6, "{bpm:?}");
    assert!((bpm.main - 180.0).abs() < 1e-6, "le BPM 180 dure le plus longtemps : {bpm:?}");
    assert_eq!(map.hit_objects().len(), 7);
    assert_eq!(map.background_filename().as_deref(), Some("bg.jpg"));
}

#[test]
fn fichier_invalide() {
    assert!(Beatmap::parse("pas une map").is_err());
}

#[test]
fn rate_1_25() {
    let map = Beatmap::parse(MAP).unwrap();
    let s = EditSettings { rate: 1.25, ..Default::default() };
    let out = s.apply(&map);
    let m = &out.beatmap;
    assert!(!out.requires_dt);

    assert_eq!(out.new_audio_filename.as_deref(), Some("audio 1.25x.mp3"));
    assert_eq!(m.audio_filename(), Some("audio 1.25x.mp3"));
    assert_eq!(m.get("General", "PreviewTime"), Some("24000"));
    assert_eq!(m.get("Editor", "Bookmarks"), Some("800,16000,32000"));

    // AR/OD adaptés à la vitesse
    assert_eq!(m.get("Difficulty", "ApproachRate"), Some("9.8"));
    assert_eq!(m.get("Difficulty", "OverallDifficulty"), Some("9.07"));
    assert_eq!(m.get("Difficulty", "CircleSize"), Some("4"));

    let tp = m.timing_points();
    assert_eq!(tp[0].time, 800.0);
    assert!((tp[0].beat_length - 266.666666666666).abs() < 1e-6);
    assert_eq!(tp[1].beat_length, -50.0, "les points verts ne changent pas");

    let objs = m.hit_objects();
    assert_eq!(objs[0].time, 800.0);
    assert_eq!(objs[3].end_time, Some(23200.0));

    let events: Vec<&str> = m.data_lines("Events").collect();
    assert!(events.contains(&"2,16400,20000"));
    assert!(events.contains(&"Video,-160,\"video.mp4\""));
    assert!(events.contains(&" F,0,8000,8800,1,0"));
    assert!(events.contains(&" L,9600,4"));
    assert!(events.contains(&"Sample,12000,0,\"sb/hit.wav\",80"));

    assert_eq!(m.get("Metadata", "Version"), Some("Insane 1.25x (225bpm) AR9.8 OD9.1"));
    assert_eq!(m.get("Metadata", "BeatmapID"), Some("0"));
    assert_eq!(m.get("Metadata", "Tags"), Some("test training osutrainer"));
    assert_eq!(out.osu_filename, "Test Artist - Test Song (4nto) [Insane 1.25x (225bpm) AR9.8 OD9.1].osu");

    // Les sections non concernées sont intactes
    assert_eq!(m.section("Colours"), map.section("Colours"));
    // Et le résultat se relit
    let reparsed = Beatmap::parse(&m.to_osu_string()).unwrap();
    assert_eq!(&reparsed, m);
}

#[test]
fn ar_au_dessus_de_10_demande_dt() {
    let map = Beatmap::parse(MAP).unwrap();
    // 1.5x avec Scale AR : AR 10.33 ressenti, impossible dans un fichier stable.
    let out = EditSettings { rate: 1.5, ..Default::default() }.apply(&map);
    assert!(out.requires_dt);
    assert!((out.values.ar - 10.333).abs() < 0.01);
    assert_eq!(out.file_rate, 1.0);
    assert!(out.new_audio_filename.is_none(), "la vitesse vient du DT : audio d'origine");
    assert_eq!(out.beatmap.get("Difficulty", "ApproachRate"), Some("9"));
    assert_eq!(out.beatmap.get("Difficulty", "OverallDifficulty"), Some("8"));
    assert_eq!(out.beatmap.get("Metadata", "Version"), Some("Insane 1.5x (270bpm) AR10.3 OD9.8 (DT)"));

    // AR 10.5 forcé à vitesse normale : map ralentie à 1/1.5, AR baissé.
    let out = EditSettings { ar: Some(10.5), ..Default::default() }.apply(&map);
    assert!(out.requires_dt);
    assert!((out.file_rate - 2.0 / 3.0).abs() < 1e-9);
    assert_eq!(out.new_audio_filename.as_deref(), Some("audio 0.667x.mp3"));
    assert_eq!(out.beatmap.get("Difficulty", "ApproachRate"), Some("9.25"));
    assert_eq!(out.beatmap.get("Difficulty", "OverallDifficulty"), Some("5.33"));
}

#[test]
fn valeurs_verrouillees_sans_scale() {
    let map = Beatmap::parse(MAP).unwrap();
    let s = EditSettings {
        rate: 1.2,
        change_pitch: true,
        ar: Some(9.5),
        hp: Some(2.0),
        scale_od: false,
        hr_cs: true,
        ..Default::default()
    };
    let out = s.apply(&map);
    let m = &out.beatmap;
    assert_eq!(m.get("Difficulty", "ApproachRate"), Some("9.5"));
    assert_eq!(m.get("Difficulty", "OverallDifficulty"), Some("8"));
    assert_eq!(m.get("Difficulty", "HPDrainRate"), Some("2"));
    assert_eq!(m.get("Difficulty", "CircleSize"), Some("5.2"));
    assert_eq!(out.new_audio_filename.as_deref(), Some("audio 1.2x (pitch).mp3"));
    assert_eq!(m.get("Metadata", "Version"), Some("Insane 1.2x (216bpm) HP2 CS5.2 AR9.5"));
}

#[test]
fn sans_spinners() {
    let map = Beatmap::parse(MAP).unwrap();
    let s = EditSettings { no_spinners: true, ..Default::default() };
    assert!(s.changes(&map));
    let out = s.apply(&map);
    assert!(out.new_audio_filename.is_none(), "pas de nouvel audio sans changement de vitesse");
    let objs = out.beatmap.hit_objects();
    assert_eq!(objs.len(), 5);
    assert!(objs.iter().all(|o| o.kind != HitObjectKind::Spinner));
    assert_eq!(out.beatmap.audio_filename(), Some("audio.mp3"));
}

#[test]
fn rien_a_changer() {
    let map = Beatmap::parse(MAP).unwrap();
    assert!(!EditSettings::default().changes(&map));
    assert!((EditSettings::rate_for_bpm(180.0, 240.0) - 4.0 / 3.0).abs() < 1e-9);
}

#[test]
fn vieille_map_sans_ar() {
    let old = "osu file format v5\n\n[General]\nAudioFilename: a.mp3\n\n[Difficulty]\nHPDrainRate:6\nCircleSize:4\nOverallDifficulty:7\nSliderMultiplier:1.4\n\n[TimingPoints]\n500,400,4,1,0,100\n\n[HitObjects]\n100,100,500,1,0\n";
    let map = Beatmap::parse(old).unwrap();
    assert_eq!(map.ar(), 7.0);
    let out = EditSettings { rate: 1.5, ..Default::default() }.apply(&map);
    let text = out.beatmap.to_osu_string();
    assert!(text.contains("ApproachRate:9\n"), "{text}");
    assert!(text.contains("333,266.6666666666667,4,1,0,100"), "{text}");
    assert!(text.contains("100,100,333,1,0"), "{text}");
}

/// Fins de ligne, lignes vides et sections vides doivent survivre à la réécriture.
#[test]
fn reecriture_identique_cas_limites() {
    for text in [
        "osu file format v14",
        "osu file format v14\r\n",
        "\r\nosu file format v14\r\n\r\n[General]\r\n[Events]\r\n\r\n\r\n",
        "osu file format v14\n[Events]\n F,0,1,2,0\n\n",
    ] {
        assert_eq!(Beatmap::parse(text).unwrap().to_osu_string(), text);
    }
}

#[test]
fn ajout_de_cle() {
    let mut m = Beatmap::parse("osu file format v14\n[General]\nMode: 0\n\n[Metadata]\n[Editor]").unwrap();
    m.set("General", "PreviewTime", "5");
    m.set("Metadata", "Version", "X");
    m.set("Difficulty", "CircleSize", "4");
    assert_eq!(
        m.to_osu_string(),
        "osu file format v14\n[General]\nMode: 0\nPreviewTime: 5\n\n[Metadata]\nVersion:X\n[Editor]\n[Difficulty]\nCircleSize:4\n"
    );
}
