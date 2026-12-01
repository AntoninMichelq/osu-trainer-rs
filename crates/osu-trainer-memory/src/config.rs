//! Dossier Songs : lu dans `osu!.<pseudo>.cfg` (`BeatmapDirectory = ...`) à côté d'osu!.exe.

use std::path::{Path, PathBuf};

/// Lit `BeatmapDirectory` dans le texte d'un fichier de config d'osu!.
/// Un chemin relatif est relatif au dossier d'osu!.
pub fn songs_folder_from_cfg(cfg_text: &str, osu_dir: &Path) -> Option<PathBuf> {
    let value = cfg_text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "BeatmapDirectory").then(|| v.trim().to_string())
    })?;
    if value.is_empty() {
        return None;
    }
    let p = PathBuf::from(&value);
    Some(if p.is_absolute() { p } else { osu_dir.join(p) })
}

/// Trouve le dossier Songs à partir du dossier d'osu! : config la plus récente,
/// sinon `<osu!>\Songs`.
pub fn find_songs_folder(osu_dir: &Path) -> PathBuf {
    let mut cfgs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(osu_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let is_user_cfg = name.starts_with("osu!.") && name.ends_with(".cfg") && name != "osu!.cfg";
            if !is_user_cfg {
                return None;
            }
            Some((e.metadata().ok()?.modified().ok()?, e.path()))
        })
        .collect();
    cfgs.sort();
    cfgs.iter()
        .rev()
        .filter_map(|(_, p)| std::fs::read_to_string(p).ok())
        .find_map(|t| songs_folder_from_cfg(&t, osu_dir))
        .unwrap_or_else(|| osu_dir.join("Songs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg() {
        let dir = Path::new("C:/osu!");
        let t = "# commentaire\nVolumeUniversal = 50\nBeatmapDirectory = Songs\n";
        assert_eq!(songs_folder_from_cfg(t, dir), Some(dir.join("Songs")));
        let abs = if cfg!(windows) { r"D:\Maps" } else { "/mnt/d/Maps" };
        let t = format!("BeatmapDirectory = {abs}\n");
        assert_eq!(songs_folder_from_cfg(&t, dir), Some(PathBuf::from(abs)));
        assert_eq!(songs_folder_from_cfg("Foo = 1", dir), None);
    }

    #[test]
    fn dossier_par_defaut_et_cfg_recent() {
        let dir = std::env::temp_dir().join(format!("osu-cfg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(find_songs_folder(&dir), dir.join("Songs"));
        std::fs::write(dir.join("osu!.cfg"), "BeatmapDirectory = Faux\n").unwrap();
        std::fs::write(dir.join("osu!.4nto.cfg"), "BeatmapDirectory = MesMaps\n").unwrap();
        assert_eq!(find_songs_folder(&dir), dir.join("MesMaps"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
