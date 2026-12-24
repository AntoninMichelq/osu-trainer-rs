//! État de la fenêtre : curseurs, verrous, BPM. Aucune dépendance à l'interface,
//! pour pouvoir tout tester.

use std::path::PathBuf;
use std::sync::Arc;

use osu_trainer_core::{Beatmap, BpmInfo, DifficultyValues, EditSettings, StarRating};
use serde::{Deserialize, Serialize};

pub const MIN_RATE: f64 = 0.5;
pub const MAX_RATE: f64 = 2.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    Hp,
    Cs,
    Ar,
    Od,
}

impl Stat {
    pub const ALL: [Stat; 4] = [Stat::Hp, Stat::Cs, Stat::Ar, Stat::Od];

    pub fn label(self) -> &'static str {
        match self {
            Stat::Hp => "HP",
            Stat::Cs => "CS",
            Stat::Ar => "AR",
            Stat::Od => "OD",
        }
    }

    /// Valeur max du curseur (AR et OD peuvent dépasser 10, comme en DT).
    pub fn max(self) -> f64 {
        match self {
            Stat::Hp | Stat::Cs => 10.0,
            Stat::Ar => 11.0,
            Stat::Od => 11.0,
        }
    }

    fn get(self, v: &DifficultyValues) -> f64 {
        match self {
            Stat::Hp => v.hp,
            Stat::Cs => v.cs,
            Stat::Ar => v.ar,
            Stat::Od => v.od,
        }
    }
}

/// Un curseur : valeur forcée (réglée à la main) et verrou.
/// Verrouillé, la valeur reste la même quand on change de map.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StatControl {
    pub locked: bool,
    pub value: Option<f64>,
}

/// Réglages sauvegardés entre deux lancements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub songs_folder: Option<PathBuf>,
    pub hp: StatControl,
    pub cs: StatControl,
    pub ar: StatControl,
    pub od: StatControl,
    pub scale_ar: bool,
    pub scale_od: bool,
    pub hr_cs: bool,
    pub no_spinners: bool,
    pub change_pitch: bool,
    pub high_quality_mp3: bool,
    /// Vitesse choisie (gardée d'une map à l'autre si le BPM n'est pas verrouillé).
    pub rate: f64,
    pub bpm_locked: bool,
    pub locked_bpm: f64,
    pub high_ar_od_message_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            songs_folder: None,
            hp: StatControl::default(),
            cs: StatControl::default(),
            ar: StatControl::default(),
            od: StatControl::default(),
            scale_ar: true,
            scale_od: true,
            hr_cs: false,
            no_spinners: false,
            change_pitch: false,
            high_quality_mp3: false,
            rate: 1.0,
            bpm_locked: false,
            locked_bpm: 200.0,
            high_ar_od_message_shown: false,
        }
    }
}

impl Settings {
    pub fn stat(&self, s: Stat) -> &StatControl {
        match s {
            Stat::Hp => &self.hp,
            Stat::Cs => &self.cs,
            Stat::Ar => &self.ar,
            Stat::Od => &self.od,
        }
    }

    pub fn stat_mut(&mut self, s: Stat) -> &mut StatControl {
        match s {
            Stat::Hp => &mut self.hp,
            Stat::Cs => &mut self.cs,
            Stat::Ar => &mut self.ar,
            Stat::Od => &mut self.od,
        }
    }

    /// Au chargement : seules les valeurs verrouillées sont gardées.
    pub fn sanitize(mut self) -> Self {
        for s in Stat::ALL {
            let c = self.stat_mut(s);
            if !c.locked {
                c.value = None;
            }
            if let Some(v) = c.value.as_mut() {
                *v = v.clamp(0.0, s.max());
            }
        }
        if !(MIN_RATE..=MAX_RATE).contains(&self.rate) {
            self.rate = 1.0;
        }
        if !(30.0..=1000.0).contains(&self.locked_bpm) {
            self.locked_bpm = 200.0;
        }
        self
    }
}

/// Map chargée dans la fenêtre.
#[derive(Debug, Clone)]
pub struct LoadedMap {
    pub path: PathBuf,
    /// Shared with the background threads, so that they don't copy the map.
    pub beatmap: Arc<Beatmap>,
    pub bpm: Option<BpmInfo>,
    pub original_stars: Option<StarRating>,
    /// Background image, scaled down, as RGBA: (width, height, pixels).
    pub background: Option<(usize, usize, Vec<u8>)>,
}

impl LoadedMap {
    pub fn load(path: PathBuf) -> anyhow::Result<Self> {
        let beatmap = Beatmap::from_path(&path)?;
        let bpm = beatmap.bpm_info();
        let original_stars = StarRating::of(&beatmap, false);
        let background = beatmap
            .background_filename()
            .and_then(|name| load_thumbnail(&path.parent()?.join(name)));
        Ok(Self { path, beatmap: Arc::new(beatmap), bpm, original_stars, background })
    }
}

/// Loads an image and shrinks it to a thumbnail: 320 px wide, enough for the
/// 160 points shown in the window on a 200 % display.
fn load_thumbnail(path: &std::path::Path) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::open(path).ok()?;
    let img = if img.width() > 320 { img.thumbnail(320, 640) } else { img };
    let rgba = img.to_rgba8();
    Some((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()))
}

pub struct TrainerState {
    pub settings: Settings,
    pub map: Option<LoadedMap>,
}

impl TrainerState {
    pub fn new(settings: Settings) -> Self {
        Self { settings: settings.sanitize(), map: None }
    }

    /// Nouvelle map : les curseurs non verrouillés reviennent à la valeur de la map.
    pub fn set_map(&mut self, map: LoadedMap) {
        for s in Stat::ALL {
            let c = self.settings.stat_mut(s);
            if !c.locked {
                c.value = None;
            }
        }
        self.map = Some(map);
    }

    pub fn main_bpm(&self) -> Option<f64> {
        self.map.as_ref()?.bpm.map(|b| b.main)
    }

    /// Vitesse effective : avec le BPM verrouillé, elle dépend de la map.
    pub fn rate(&self) -> f64 {
        match (self.settings.bpm_locked, self.main_bpm()) {
            (true, Some(bpm)) => (self.settings.locked_bpm / bpm).clamp(MIN_RATE, MAX_RATE),
            _ => self.settings.rate,
        }
    }

    pub fn set_rate(&mut self, rate: f64) {
        let rate = rate.clamp(MIN_RATE, MAX_RATE);
        self.settings.rate = rate;
        if let Some(bpm) = self.main_bpm() {
            if self.settings.bpm_locked {
                self.settings.locked_bpm = bpm * rate;
            }
        }
    }

    pub fn new_bpm(&self) -> Option<f64> {
        self.main_bpm().map(|b| b * self.rate())
    }

    pub fn set_bpm(&mut self, target: f64) {
        if let Some(bpm) = self.main_bpm() {
            self.set_rate(target / bpm);
            if self.settings.bpm_locked {
                self.settings.locked_bpm = bpm * self.settings.rate;
            }
        }
    }

    pub fn toggle_bpm_lock(&mut self) {
        let (current_bpm, current_rate) = (self.new_bpm(), self.rate());
        self.settings.bpm_locked = !self.settings.bpm_locked;
        if self.settings.bpm_locked {
            if let Some(b) = current_bpm {
                self.settings.locked_bpm = b;
            }
        } else {
            self.settings.rate = current_rate;
        }
    }

    pub fn edit_settings(&self) -> EditSettings {
        let s = &self.settings;
        EditSettings {
            rate: self.rate(),
            change_pitch: s.change_pitch,
            hp: s.hp.value,
            cs: s.cs.value,
            ar: s.ar.value,
            od: s.od.value,
            scale_ar: s.scale_ar,
            scale_od: s.scale_od,
            hr_cs: s.hr_cs,
            no_spinners: s.no_spinners,
        }
    }

    /// Valeurs affichées par les curseurs.
    pub fn values(&self) -> Option<DifficultyValues> {
        Some(self.edit_settings().values_for(&self.map.as_ref()?.beatmap))
    }

    pub fn stat_value(&self, s: Stat) -> Option<f64> {
        self.values().map(|v| s.get(&v))
    }

    pub fn set_stat(&mut self, s: Stat, v: f64) {
        self.settings.stat_mut(s).value = Some(v.clamp(0.0, s.max()));
    }

    pub fn toggle_lock(&mut self, s: Stat) {
        let current = self.stat_value(s);
        let c = self.settings.stat_mut(s);
        c.locked = !c.locked;
        if c.locked {
            c.value = c.value.or(current);
        }
    }

    /// Bouton « Réinitialiser » : tout revient à la map d'origine, verrous compris.
    pub fn reset(&mut self) {
        for s in Stat::ALL {
            *self.settings.stat_mut(s) = StatControl::default();
        }
        self.settings.rate = 1.0;
        self.settings.bpm_locked = false;
        self.settings.hr_cs = false;
        self.settings.no_spinners = false;
    }

    pub fn can_generate(&self) -> bool {
        self.map.as_ref().is_some_and(|m| self.edit_settings().changes(&m.beatmap))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(bpm_beat_length: f64, ar: f64) -> LoadedMap {
        let text = format!(
            "osu file format v14\n\n[General]\nAudioFilename: a.mp3\n\n[Metadata]\nTitle:T\nArtist:A\nCreator:C\nVersion:V\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:4\nOverallDifficulty:8\nApproachRate:{ar}\n\n[TimingPoints]\n0,{bpm_beat_length},4,2,1,60,1,0\n\n[HitObjects]\n256,192,1000,1,0,0:0:0:0:\n256,192,60000,1,0,0:0:0:0:\n"
        );
        let beatmap = Beatmap::parse(&text).unwrap();
        LoadedMap { path: "x.osu".into(), bpm: beatmap.bpm_info(), original_stars: None, background: None, beatmap: Arc::new(beatmap) }
    }

    #[test]
    fn curseurs_et_verrous() {
        let mut st = TrainerState::new(Settings::default());
        st.set_map(map(500.0, 9.0)); // 120 BPM
        assert_eq!(st.stat_value(Stat::Ar), Some(9.0));
        st.set_stat(Stat::Ar, 9.5);
        st.set_stat(Stat::Od, 7.0);
        st.toggle_lock(Stat::Od);
        assert_eq!(st.stat_value(Stat::Ar), Some(9.5));

        // Nouvelle map : l'AR (non verrouillé) revient à celui de la map, l'OD reste.
        st.set_map(map(500.0, 8.0));
        assert_eq!(st.stat_value(Stat::Ar), Some(8.0));
        assert_eq!(st.stat_value(Stat::Od), Some(7.0));
    }

    #[test]
    fn verrouiller_garde_la_valeur_affichee() {
        let mut st = TrainerState::new(Settings::default());
        st.set_map(map(500.0, 9.0));
        st.set_rate(1.5);
        st.toggle_lock(Stat::Ar); // AR ressenti à 1.5x avec Scale AR
        assert!((st.settings.ar.value.unwrap() - 10.33).abs() < 0.01);
    }

    #[test]
    fn bpm_et_rate() {
        let mut st = TrainerState::new(Settings::default());
        st.set_map(map(500.0, 9.0)); // 120 BPM
        st.set_bpm(150.0);
        assert!((st.rate() - 1.25).abs() < 1e-9);
        // Sans verrou, le rate est gardé sur la map suivante.
        st.set_map(map(300.0, 9.0)); // 200 BPM
        assert!((st.new_bpm().unwrap() - 250.0).abs() < 1e-9);
        // Avec verrou, c'est le BPM qui est gardé.
        st.toggle_bpm_lock();
        st.set_map(map(500.0, 9.0)); // 120 BPM
        assert!((st.new_bpm().unwrap() - 250.0).abs() < 1e-9);
        assert!((st.rate() - 250.0 / 120.0).abs() < 1e-9);
        st.toggle_bpm_lock();
        assert!((st.rate() - 250.0 / 120.0).abs() < 1e-9, "déverrouiller garde la vitesse actuelle");
    }

    #[test]
    fn generation_possible_seulement_si_different() {
        let mut st = TrainerState::new(Settings::default());
        assert!(!st.can_generate());
        st.set_map(map(500.0, 9.0));
        assert!(!st.can_generate());
        st.set_rate(1.1);
        assert!(st.can_generate());
        st.reset();
        assert!(!st.can_generate());
    }

    #[test]
    fn reglages_toml() {
        let s = Settings {
            ar: StatControl { locked: true, value: Some(9.5) },
            od: StatControl { locked: false, value: Some(3.0) },
            ..Default::default()
        };
        let text = toml::to_string(&s).unwrap();
        let back: Settings = toml::from_str::<Settings>(&text).unwrap().sanitize();
        assert_eq!(back.ar.value, Some(9.5));
        assert_eq!(back.od.value, None, "valeur non verrouillée oubliée");
        // Un vieux fichier incomplet garde les valeurs par défaut.
        let partial: Settings = toml::from_str("change_pitch = true").unwrap();
        assert!(partial.change_pitch && partial.scale_ar);
    }
}
