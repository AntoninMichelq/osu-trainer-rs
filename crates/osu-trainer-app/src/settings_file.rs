//! Réglages enregistrés dans `%APPDATA%\osu-trainer-rs\settings.toml`.

use std::path::PathBuf;

use crate::state::Settings;

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("osu-trainer-rs")
}

fn path() -> PathBuf {
    config_dir().join("settings.toml")
}

pub fn load() -> Settings {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| toml::from_str::<Settings>(&t).ok())
        .unwrap_or_default()
        .sanitize()
}

pub fn save(settings: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(config_dir())?;
    let text = toml::to_string_pretty(settings).map_err(std::io::Error::other)?;
    std::fs::write(path(), text)
}
