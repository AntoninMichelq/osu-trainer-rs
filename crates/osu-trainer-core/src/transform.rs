//! Création de la nouvelle difficulté à partir des réglages (curseurs, rate, options).

use crate::beatmap::{is_data_line, Beatmap, GameMode};
use crate::difficulty::{ar_to_ms, hard_rock_cs, ms_to_ar, ms_to_od, od_to_ms, scaled_ar, scaled_od, DT_RATE};
use crate::objects::{scale_event_line, scale_hit_object_line, scale_timing_line, HitObject, HitObjectKind};
use crate::{format, naming};

/// Tag ajouté aux maps générées (« Tip: Try searching for "osutrainer" in game »).
pub const TRAINER_TAG: &str = "osutrainer";

/// Réglages de la fenêtre principale.
#[derive(Debug, Clone, PartialEq)]
pub struct EditSettings {
    /// Vitesse : 1.0 = inchangée, 1.5 = comme DT.
    pub rate: f64,
    /// Changer le pitch avec la vitesse (comme NC) au lieu de le garder.
    pub change_pitch: bool,
    /// Valeurs forcées (verrouillées ou réglées à la main). `None` = automatique.
    pub hp: Option<f64>,
    pub cs: Option<f64>,
    pub ar: Option<f64>,
    pub od: Option<f64>,
    /// Si l'AR n'est pas forcé, l'adapter à la vitesse comme le ferait DT/HT.
    pub scale_ar: bool,
    /// Pareil pour l'OD.
    pub scale_od: bool,
    /// Appliquer le CS de Hard Rock (×1.3).
    pub hr_cs: bool,
    /// Retirer les spinners.
    pub no_spinners: bool,
}

impl Default for EditSettings {
    fn default() -> Self {
        Self {
            rate: 1.0,
            change_pitch: false,
            hp: None,
            cs: None,
            ar: None,
            od: None,
            scale_ar: true,
            scale_od: true,
            hr_cs: false,
            no_spinners: false,
        }
    }
}

/// Valeurs de difficulté finales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DifficultyValues {
    pub hp: f64,
    pub cs: f64,
    pub ar: f64,
    pub od: f64,
}

/// Résultat : la nouvelle beatmap et ce qu'il faut écrire sur le disque.
#[derive(Debug, Clone)]
pub struct EditedBeatmap {
    pub beatmap: Beatmap,
    /// Valeurs ressenties en jeu (celles des curseurs).
    pub values: DifficultyValues,
    /// Vitesse ressentie en jeu.
    pub rate: f64,
    /// osu! stable plafonne AR et OD à 10 dans les fichiers. Au-delà, la map est
    /// générée 1.5× plus lente avec AR/OD plus bas, et il faut la jouer en **DT**.
    pub requires_dt: bool,
    /// Vitesse et valeurs réellement écrites dans le fichier.
    pub file_rate: f64,
    pub file_values: DifficultyValues,
    /// Nom du fichier .osu à créer dans le dossier de la map.
    pub osu_filename: String,
    /// Si `Some`, l'audio d'origine doit être converti vers ce fichier.
    pub new_audio_filename: Option<String>,
}

impl EditSettings {
    /// Rate pour atteindre un BPM donné à partir du BPM principal de la map.
    pub fn rate_for_bpm(original_bpm: f64, target_bpm: f64) -> f64 {
        target_bpm / original_bpm
    }

    fn rate_changed(&self) -> bool {
        (self.rate - 1.0).abs() > 1e-6
    }

    /// Valeurs qui seront écrites dans la nouvelle difficulté (ce qu'affichent les curseurs).
    pub fn values_for(&self, map: &Beatmap) -> DifficultyValues {
        let hp = self.hp.unwrap_or_else(|| map.hp());
        let cs = self.cs.unwrap_or_else(|| if self.hr_cs { hard_rock_cs(map.cs()) } else { map.cs() });
        let ar = self.ar.unwrap_or_else(|| if self.scale_ar { scaled_ar(map.ar(), self.rate) } else { map.ar() });
        let od = self.od.unwrap_or_else(|| if self.scale_od { scaled_od(map.od(), self.rate) } else { map.od() });
        DifficultyValues { hp, cs, ar, od }
    }

    /// La nouvelle map serait-elle différente de l'originale ?
    pub fn changes(&self, map: &Beatmap) -> bool {
        let v = self.values_for(map);
        let differs = |a: f64, b: f64| (a - b).abs() > 0.005;
        self.rate_changed()
            || differs(v.hp, map.hp())
            || differs(v.cs, map.cs())
            || differs(v.ar, map.ar())
            || differs(v.od, map.od())
            || (self.no_spinners && map.data_lines("HitObjects").filter_map(HitObject::parse).any(|h| h.kind == HitObjectKind::Spinner))
    }

    /// Construit la nouvelle difficulté.
    pub fn apply(&self, original: &Beatmap) -> EditedBeatmap {
        let mut map = original.clone();
        let values = self.values_for(original);
        let requires_dt = values.ar > 10.0 + 1e-6 || values.od > 10.0 + 1e-6;
        let (rate, file_values) = if requires_dt {
            // Ce qui, une fois joué en DT, donne les valeurs demandées.
            let unscale = |v: f64| v.clamp(0.0, 10.0);
            (
                self.rate / DT_RATE,
                DifficultyValues {
                    hp: values.hp,
                    cs: values.cs,
                    ar: unscale(ms_to_ar(ar_to_ms(values.ar) * DT_RATE)),
                    od: unscale(ms_to_od(od_to_ms(values.od) * DT_RATE)),
                },
            )
        } else {
            (self.rate, values)
        };
        let file_rate_changed = (rate - 1.0).abs() > 1e-6;

        // --- temps
        let mut new_audio_filename = None;
        if file_rate_changed {
            map_lines(&mut map, "TimingPoints", |l, out| out.push_str(&scale_timing_line(l, rate)));
            map_lines(&mut map, "HitObjects", |l, out| out.push_str(&scale_hit_object_line(l, rate)));
            map_lines(&mut map, "Events", |l, out| scale_event_line(l, rate, out));

            if let Some(t) = original.get_f64("General", "PreviewTime").filter(|t| *t >= 0.0) {
                map.set("General", "PreviewTime", &format::time(t / rate));
            }
            if let Some(b) = original.get("Editor", "Bookmarks") {
                let scaled: Vec<String> = b
                    .split(',')
                    .filter_map(|v| v.trim().parse::<f64>().ok())
                    .map(|v| format::time(v / rate))
                    .collect();
                map.set("Editor", "Bookmarks", &scaled.join(","));
            }
            if let Some(audio) = original.audio_filename() {
                let name = naming::audio_filename(audio, rate, self.change_pitch);
                map.set("General", "AudioFilename", &name);
                new_audio_filename = Some(name);
            }
        }

        // --- difficulté (en mania, CS = nombre de touches : on n'y touche pas)
        let fv = file_values;
        map.set("Difficulty", "HPDrainRate", &format::difficulty(fv.hp));
        if original.mode() != GameMode::Mania {
            map.set("Difficulty", "CircleSize", &format::difficulty(fv.cs));
        }
        map.set("Difficulty", "OverallDifficulty", &format::difficulty(fv.od));
        map.set("Difficulty", "ApproachRate", &format::difficulty(fv.ar));

        // --- spinners
        if self.no_spinners {
            if let Some(s) = map.section_mut("HitObjects") {
                s.lines.retain(|l| {
                    !is_data_line(l) || HitObject::parse(l).is_none_or(|h| h.kind != HitObjectKind::Spinner)
                });
            }
        }

        // --- métadonnées
        let mut version = self.version_name(original, &values);
        if requires_dt {
            version.push_str(" (DT)");
        }
        map.set("Metadata", "Version", &version);
        map.set("Metadata", "BeatmapID", "0");
        let tags = original.get("Metadata", "Tags").unwrap_or("").trim().to_string();
        if !tags.split_whitespace().any(|t| t == TRAINER_TAG) {
            let tags = if tags.is_empty() { TRAINER_TAG.to_string() } else { format!("{tags} {TRAINER_TAG}") };
            map.set("Metadata", "Tags", &tags);
        }

        let meta = |k: &str| original.get("Metadata", k).unwrap_or("").trim().to_string();
        let osu_filename = naming::osu_filename(&meta("Artist"), &meta("Title"), &meta("Creator"), &version);

        EditedBeatmap {
            beatmap: map,
            values,
            rate: self.rate,
            requires_dt,
            file_rate: rate,
            file_values,
            osu_filename,
            new_audio_filename,
        }
    }

    /// Ex. `Insane 1.2x (216bpm) AR9.5 OD8`.
    pub fn version_name(&self, original: &Beatmap, v: &DifficultyValues) -> String {
        let mut name = original.get("Metadata", "Version").unwrap_or("").trim().to_string();
        if self.rate_changed() {
            name.push_str(&format!(" {}x", naming::rate_label(self.rate)));
            if let Some(bpm) = original.bpm_info() {
                name.push_str(&format!(" ({}bpm)", (bpm.main * self.rate).round()));
            }
        }
        let differs = |a: f64, b: f64| (a - b).abs() > 0.005;
        let label = |v: f64| format::float((v * 10.0).round() / 10.0);
        if differs(v.hp, original.hp()) {
            name.push_str(&format!(" HP{}", label(v.hp)));
        }
        if original.mode() != GameMode::Mania && differs(v.cs, original.cs()) {
            name.push_str(&format!(" CS{}", label(v.cs)));
        }
        if differs(v.ar, original.ar()) {
            name.push_str(&format!(" AR{}", label(v.ar)));
        }
        if differs(v.od, original.od()) {
            name.push_str(&format!(" OD{}", label(v.od)));
        }
        name
    }
}

fn map_lines(map: &mut Beatmap, section: &str, f: impl FnMut(&str, &mut String)) {
    if let Some(s) = map.section_mut(section) {
        s.lines.rewrite(f);
    }
}
