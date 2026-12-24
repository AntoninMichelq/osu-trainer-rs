//! Tâches de fond : suivi d'osu!, calcul des étoiles, génération de la map.
//! Elles communiquent avec la fenêtre par des canaux, pour ne jamais la bloquer.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use osu_trainer_audio::{convert_file, ConvertOptions, Mp3Quality};
use osu_trainer_core::{Beatmap, EditSettings, StarRating};

use crate::state::LoadedMap;

// ------------------------------------------------------------------ osu!

/// Ce que le suivi d'osu! envoie à la fenêtre.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum OsuEvent {
    Status(String),
    /// Le dossier Songs détecté.
    SongsFolder(PathBuf),
    /// Chemin du .osu sélectionné en jeu.
    MapSelected(PathBuf),
}

/// Lance le suivi d'osu! en arrière-plan. `songs_override` = dossier Songs choisi à la main.
pub fn spawn_osu_watcher(songs_override: Arc<Mutex<Option<PathBuf>>>, wake: impl Fn() + Send + 'static) -> Receiver<OsuEvent> {
    let (tx, rx) = channel();
    thread::spawn(move || watch_loop(tx, songs_override, wake));
    rx
}

#[cfg(not(windows))]
fn watch_loop(tx: Sender<OsuEvent>, _songs: Arc<Mutex<Option<PathBuf>>>, wake: impl Fn()) {
    let _ = tx.send(OsuEvent::Status("osu! detection is only available on Windows".into()));
    wake();
}

#[cfg(windows)]
fn watch_loop(tx: Sender<OsuEvent>, songs_override: Arc<Mutex<Option<PathBuf>>>, wake: impl Fn()) {
    use osu_trainer_memory::{find_osu_process, find_songs_folder, GameStatus, OsuReader, ProcessMemory, WindowsProcess};
    use std::time::Duration;

    let send = |e: OsuEvent| {
        let ok = tx.send(e).is_ok();
        wake();
        ok
    };
    let mut reader: Option<(OsuReader<WindowsProcess>, PathBuf)> = None;
    let mut last_path: Option<PathBuf> = None;
    let mut last_status = String::new();
    let status = |s: &str, last: &mut String| -> bool {
        if s != last {
            *last = s.to_string();
            return send(OsuEvent::Status(s.to_string()));
        }
        true
    };

    loop {
        if reader.as_ref().is_some_and(|(r, _)| !r.memory().is_alive()) {
            reader = None;
            last_path = None;
        }
        if reader.is_none() {
            match find_osu_process().map(WindowsProcess::open) {
                Some(Ok(p)) => {
                    let osu_dir = p.exe_path().and_then(|e| e.parent().map(PathBuf::from));
                    let detected = osu_dir.as_deref().map(find_songs_folder);
                    if let Some(d) = &detected {
                        if !send(OsuEvent::SongsFolder(d.clone())) {
                            return;
                        }
                    }
                    let songs = detected.unwrap_or_else(|| PathBuf::from(r"C:\Program Files\osu!\Songs"));
                    reader = Some((OsuReader::new(p), songs));
                }
                Some(Err(e)) => {
                    if !status(&format!("Cannot read osu! ({e}). Try running osu-trainer as administrator."), &mut last_status) {
                        return;
                    }
                }
                None => {
                    if !status("osu! is not running", &mut last_status) {
                        return;
                    }
                }
            }
        }
        // osu! fermé : le chercher parcourt tous les processus, inutile d'insister.
        let mut delay = Duration::from_millis(2500);
        if let Some((r, detected_songs)) = reader.as_mut() {
            if !r.is_ready() {
                if !status("osu! found, scanning memory...", &mut last_status) {
                    return;
                }
                if !r.scan() {
                    delay = Duration::from_millis(2000);
                }
            }
            if r.is_ready() {
                let game = r.status();
                // En jeu, la map ne peut pas changer : on laisse le CPU à osu!.
                delay = Duration::from_millis(if game == Some(GameStatus::Playing) { 1000 } else { 250 });
                let label = game.map(|s| s.label()).unwrap_or_else(|| "connected".into());
                if !status(&format!("osu! : {label}"), &mut last_status) {
                    return;
                }
                if let Some(map) = r.selected_map() {
                    let songs = songs_override.lock().unwrap().clone().unwrap_or_else(|| detected_songs.clone());
                    let path = map.path_in(&songs);
                    if last_path.as_ref() != Some(&path) {
                        last_path = Some(path.clone());
                        if !send(OsuEvent::MapSelected(path)) {
                            return;
                        }
                    }
                }
            }
        }
        thread::sleep(delay);
    }
}

// ------------------------------------------------------------------ chargement

/// Charge les maps (lecture, étoiles, image de fond) sans bloquer la fenêtre.
/// Une seule à la fois : en défilant vite dans osu!, seule la dernière map
/// sélectionnée est chargée ensuite, les intermédiaires sont sautées.
pub struct MapLoader {
    loading: Option<PathBuf>,
    pending: Option<PathBuf>,
    tx: Sender<anyhow::Result<LoadedMap>>,
    rx: Receiver<anyhow::Result<LoadedMap>>,
}

impl MapLoader {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { loading: None, pending: None, tx, rx }
    }

    /// La map qui sera affichée une fois les chargements finis, s'il y en a.
    pub fn target(&self) -> Option<&PathBuf> {
        self.pending.as_ref().or(self.loading.as_ref())
    }

    pub fn request(&mut self, path: PathBuf) {
        self.pending = Some(path);
    }

    /// À appeler à chaque image : renvoie la map chargée et lance la demande en attente.
    pub fn poll(&mut self, wake: impl Fn() + Send + 'static) -> Option<(PathBuf, anyhow::Result<LoadedMap>)> {
        let mut done = None;
        if let Ok(res) = self.rx.try_recv() {
            let path = self.loading.take()?;
            // Une map plus récente attend : ce résultat est déjà dépassé.
            if self.pending.is_none() {
                done = Some((path, res));
            }
        }
        if self.loading.is_none() {
            if let Some(path) = self.pending.take() {
                self.loading = Some(path.clone());
                let tx = self.tx.clone();
                thread::spawn(move || {
                    // Un fichier corrompu ne doit pas bloquer les chargements suivants.
                    let res = std::panic::catch_unwind(|| LoadedMap::load(path))
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("unexpected error while loading the map")));
                    let _ = tx.send(res);
                    wake();
                });
            }
        }
        done
    }
}

// ------------------------------------------------------------------ étoiles

/// Calcule les étoiles de la map modifiée sans bloquer la fenêtre.
/// Une seule demande à la fois ; si les réglages changent pendant le calcul,
/// seule la dernière demande est recalculée ensuite.
pub struct StarWorker {
    busy: bool,
    pending: Option<(u64, Arc<Beatmap>, EditSettings)>,
    tx: Sender<(u64, Option<StarRating>)>,
    rx: Receiver<(u64, Option<StarRating>)>,
    next_id: u64,
    latest_id: u64,
    pub result: Option<StarRating>,
    pub calculating: bool,
}

impl StarWorker {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { busy: false, pending: None, tx, rx, next_id: 0, latest_id: 0, result: None, calculating: false }
    }

    pub fn request(&mut self, map: &Arc<Beatmap>, settings: &EditSettings) {
        self.next_id += 1;
        self.latest_id = self.next_id;
        self.calculating = true;
        self.pending = Some((self.next_id, map.clone(), settings.clone()));
    }

    /// Étoiles déjà connues (map non modifiée) : rien à calculer.
    pub fn set_known(&mut self, result: Option<StarRating>) {
        self.next_id += 1;
        self.latest_id = self.next_id;
        self.calculating = false;
        self.pending = None;
        self.result = result;
    }

    /// À appeler à chaque image : récupère les résultats et lance la demande en attente.
    pub fn poll(&mut self, wake: impl Fn() + Send + 'static) {
        while let Ok((id, res)) = self.rx.try_recv() {
            self.busy = false;
            if id == self.latest_id {
                self.result = res;
                self.calculating = false;
            }
        }
        if !self.busy {
            if let Some((id, map, settings)) = self.pending.take() {
                self.busy = true;
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let res = settings.apply(&map).star_rating();
                    let _ = tx.send((id, res));
                    wake();
                });
            }
        }
    }
}

// ------------------------------------------------------------------ génération

#[derive(Debug, Clone, PartialEq)]
pub enum GenerateResult {
    Done { osu_file: PathBuf, requires_dt: bool },
    Failed(String),
}

/// Crée le .osu et l'audio dans le dossier de la map.
pub fn spawn_generate(
    map_path: PathBuf,
    beatmap: Arc<Beatmap>,
    settings: EditSettings,
    hq: bool,
    wake: impl Fn() + Send + 'static,
) -> Receiver<GenerateResult> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let res = match generate(&map_path, &beatmap, &settings, hq) {
            Ok(r) => r,
            Err(e) => GenerateResult::Failed(format!("{e:#}")),
        };
        let _ = tx.send(res);
        wake();
    });
    rx
}

fn generate(map_path: &Path, beatmap: &Beatmap, settings: &EditSettings, hq: bool) -> anyhow::Result<GenerateResult> {
    use anyhow::Context;
    let dir = map_path.parent().context("beatmap folder not found")?;
    let out = settings.apply(beatmap);
    if let Some(new_audio) = &out.new_audio_filename {
        let src = dir.join(beatmap.audio_filename().context("the beatmap has no audio file")?);
        let dst = dir.join(new_audio);
        if !dst.exists() {
            let opts = ConvertOptions {
                rate: out.file_rate,
                change_pitch: settings.change_pitch,
                quality: if hq { Mp3Quality::High } else { Mp3Quality::Normal },
            };
            convert_file(&src, &dst, &opts).with_context(|| format!("audio \"{}\"", src.display()))?;
        }
    }
    let osu_file = dir.join(&out.osu_filename);
    out.beatmap.write_to(&osu_file).with_context(|| format!("writing {}", osu_file.display()))?;
    Ok(GenerateResult::Done { osu_file, requires_dt: out.requires_dt })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../osu-trainer-core/tests/fixtures/test_insane.osu");

    fn wait(loader: &mut MapLoader) -> (PathBuf, anyhow::Result<LoadedMap>) {
        let start = Instant::now();
        loop {
            if let Some(r) = loader.poll(|| {}) {
                return r;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "chargement trop long");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn seule_la_derniere_map_est_affichee() {
        let mut loader = MapLoader::new();
        loader.request("absent-1.osu".into());
        assert!(loader.poll(|| {}).is_none());
        loader.request("absent-2.osu".into());
        loader.request(FIXTURE.into());
        assert_eq!(loader.target(), Some(&PathBuf::from(FIXTURE)));
        let (path, res) = wait(&mut loader);
        assert_eq!(path, PathBuf::from(FIXTURE));
        assert!(res.is_ok());
        assert_eq!(loader.target(), None);
    }

    #[test]
    fn une_erreur_ne_bloque_pas_la_suite() {
        let mut loader = MapLoader::new();
        loader.request("absent.osu".into());
        assert!(wait(&mut loader).1.is_err());
        loader.request(FIXTURE.into());
        assert!(wait(&mut loader).1.is_ok());
    }

    #[test]
    fn etoiles_connues_annulent_le_calcul_en_cours() {
        let map = LoadedMap::load(FIXTURE.into()).unwrap();
        let mut stars = StarWorker::new();
        stars.request(&map.beatmap, &EditSettings { rate: 1.5, ..Default::default() });
        let (tx, rx) = channel();
        stars.poll(move || {
            let _ = tx.send(());
        });
        stars.set_known(map.original_stars);
        rx.recv_timeout(Duration::from_secs(20)).unwrap();
        stars.poll(|| {});
        assert_eq!(stars.result, map.original_stars);
        assert!(!stars.calculating);
    }
}
