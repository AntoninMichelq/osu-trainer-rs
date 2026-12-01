//! Petit outil pour tester le cœur d'osu-trainer sur de vraies maps, en attendant l'interface.
//!
//! Exemples :
//!   osu-trainer-cli info "map.osu"
//!   osu-trainer-cli edit "map.osu" --bpm 240 --ar 9.5 --no-spinners
//!   osu-trainer-cli edit "map.osu" --rate 1.2 --hr-cs --change-pitch --hq

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use osu_trainer_audio::{convert_file, ConvertOptions, Mp3Quality};
use osu_trainer_core::{Beatmap, EditSettings, StarRating};

#[derive(Parser)]
#[command(version, about = "osu-trainer (Rust): command-line tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show beatmap info
    Info { map: PathBuf },
    /// Follow the map selected in osu! (Ctrl+C to stop)
    Watch {
        /// Songs folder, if osu! uses a custom location
        #[arg(long)]
        songs: Option<PathBuf>,
    },
    /// Create a modified difficulty next to the original map
    Edit {
        map: PathBuf,
        /// Speed (1.5 = DT)
        #[arg(long, conflicts_with = "bpm")]
        rate: Option<f64>,
        /// Target BPM (rate is computed from the main BPM)
        #[arg(long)]
        bpm: Option<f64>,
        #[arg(long)]
        hp: Option<f64>,
        #[arg(long)]
        cs: Option<f64>,
        #[arg(long)]
        ar: Option<f64>,
        #[arg(long)]
        od: Option<f64>,
        /// Don't scale AR with speed
        #[arg(long)]
        no_scale_ar: bool,
        /// Don't scale OD with speed
        #[arg(long)]
        no_scale_od: bool,
        /// Change pitch with speed (like NC)
        #[arg(long)]
        change_pitch: bool,
        /// Hard Rock circle size (x1.3)
        #[arg(long)]
        hr_cs: bool,
        /// Remove spinners
        #[arg(long)]
        no_spinners: bool,
        /// High quality mp3 (320 kbps)
        #[arg(long)]
        hq: bool,
        /// Show the result without writing anything
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Info { map } => info(&map),
        Command::Watch { songs } => watch(songs),
        Command::Edit {
            map,
            rate,
            bpm,
            hp,
            cs,
            ar,
            od,
            no_scale_ar,
            no_scale_od,
            change_pitch,
            hr_cs,
            no_spinners,
            hq,
            dry_run,
        } => {
            let beatmap = load(&map)?;
            let rate = match (rate, bpm) {
                (Some(r), _) => r,
                (None, Some(target)) => {
                    let main = beatmap.bpm_info().context("the beatmap has no BPM")?.main;
                    EditSettings::rate_for_bpm(main, target)
                }
                (None, None) => 1.0,
            };
            if !(0.1..=5.0).contains(&rate) {
                bail!("rate {rate} out of range (0.1 to 5)");
            }
            let settings = EditSettings {
                rate,
                change_pitch,
                hp,
                cs,
                ar,
                od,
                scale_ar: !no_scale_ar,
                scale_od: !no_scale_od,
                hr_cs,
                no_spinners,
            };
            if !settings.changes(&beatmap) {
                println!("Nothing to change: the new map would be identical.");
                return Ok(());
            }
            let out = settings.apply(&beatmap);
            let v = out.values;
            println!("New difficulty: {}", out.beatmap.get("Metadata", "Version").unwrap_or(""));
            println!("  rate {:.3}x   HP {:.2}  CS {:.2}  AR {:.2}  OD {:.2}", out.rate, v.hp, v.cs, v.ar, v.od);
            if let (Some(before), Some(after)) = (StarRating::of(&beatmap, false), out.star_rating()) {
                println!("  stars: {:.2}* -> {}", before.stars, describe(&after));
            }
            if out.requires_dt {
                println!(
                    "  AR or OD above 10: the map is created at {:.3}x with AR {:.2} / OD {:.2}, \
                     play it with DT (NC if you want the pitch changed).",
                    out.file_rate, out.file_values.ar, out.file_values.od
                );
            }
            let dir = map.parent().unwrap_or_else(|| ".".as_ref());
            let target = dir.join(&out.osu_filename);
            if dry_run {
                println!("(dry-run) would write {}", target.display());
            } else {
                out.beatmap.write_to(&target).with_context(|| format!("writing {}", target.display()))?;
                println!("Written: {}", target.display());
            }
            if let Some(new_audio) = &out.new_audio_filename {
                let src = dir.join(beatmap.audio_filename().context("the beatmap has no audio file")?);
                let dst = dir.join(new_audio);
                if dst.exists() {
                    println!("Audio already exists, reused: {}", dst.display());
                } else if dry_run {
                    println!("(dry-run) would create audio {}", dst.display());
                } else {
                    println!("Creating audio ({:.3}x, pitch {})...", rate, if change_pitch { "changed" } else { "kept" });
                    let start = std::time::Instant::now();
                    let opts = ConvertOptions {
                        rate,
                        change_pitch,
                        quality: if hq { Mp3Quality::High } else { Mp3Quality::Normal },
                    };
                    convert_file(&src, &dst, &opts).with_context(|| format!("converting {}", src.display()))?;
                    println!("Written: {} ({:.1} s)", dst.display(), start.elapsed().as_secs_f64());
                }
            }
            Ok(())
        }
    }
}

fn load(path: &PathBuf) -> Result<Beatmap> {
    Beatmap::from_path(path).with_context(|| format!("reading {}", path.display()))
}

fn info(path: &PathBuf) -> Result<()> {
    let map = load(path)?;
    let meta = |k| map.get("Metadata", k).unwrap_or("?").trim();
    println!("{} - {} [{}] (mapped by {})", meta("Artist"), meta("Title"), meta("Version"), meta("Creator"));
    println!("Mode: {:?}   Audio: {}", map.mode(), map.audio_filename().unwrap_or("?"));
    println!("HP {}  CS {}  AR {}  OD {}", map.hp(), map.cs(), map.ar(), map.od());
    if let Some(b) = map.bpm_info() {
        if (b.max - b.min).abs() < 0.01 {
            println!("BPM: {:.0}", b.main);
        } else {
            println!("BPM: {:.0} ({:.0} - {:.0})", b.main, b.min, b.max);
        }
    }
    let objs = map.hit_objects();
    println!("Objects: {}", objs.len());
    match StarRating::of(&map, false) {
        Some(sr) => println!("Stars: {}", describe(&sr)),
        None => println!("Stars: could not be calculated"),
    }
    Ok(())
}

fn describe(sr: &StarRating) -> String {
    let mut s = format!("{:.2}*", sr.stars);
    if sr.aim > 0.0 {
        s.push_str(&format!(" (aim {:.2}, speed {:.2})", sr.aim, sr.speed));
    }
    s.push_str(&format!(", {:.0}pp for SS, max combo {}", sr.max_pp, sr.max_combo));
    s
}

#[cfg(not(windows))]
fn watch(_songs: Option<PathBuf>) -> Result<()> {
    bail!("osu! detection only works on Windows")
}

#[cfg(windows)]
fn watch(songs_override: Option<PathBuf>) -> Result<()> {
    use osu_trainer_memory::{find_osu_process, find_songs_folder, OsuReader, ProcessMemory, WindowsProcess};
    use std::time::Duration;

    println!("Waiting for osu! (stable)... Press Ctrl+C to stop.");
    let mut reader: Option<(OsuReader<WindowsProcess>, PathBuf)> = None;
    let mut last: Option<String> = None;
    let mut waiting_scan = false;

    loop {
        if reader.as_ref().is_some_and(|(r, _)| !r.memory().is_alive()) {
            println!("osu! was closed.");
            reader = None;
            last = None;
        }
        if reader.is_none() {
            if let Some(pid) = find_osu_process() {
                match WindowsProcess::open(pid) {
                    Ok(p) => {
                        let osu_dir = p.exe_path().and_then(|e| e.parent().map(PathBuf::from));
                        let songs = songs_override
                            .clone()
                            .or_else(|| osu_dir.as_deref().map(find_songs_folder))
                            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\osu!\Songs"));
                        println!("osu! found (pid {pid}), Songs folder: {}", songs.display());
                        reader = Some((OsuReader::new(p), songs));
                    }
                    Err(e) => println!("Cannot open osu!: {e}"),
                }
            }
        }
        if let Some((r, songs)) = reader.as_mut() {
            if !r.is_ready() {
                if !waiting_scan {
                    println!("Scanning osu! memory (a few seconds)...");
                }
                let start = std::time::Instant::now();
                if r.scan() {
                    println!("Memory addresses found in {:.1} s.", start.elapsed().as_secs_f64());
                    waiting_scan = false;
                } else {
                    waiting_scan = true;
                }
            }
            if let Some(map) = r.selected_map() {
                let path = map.path_in(songs);
                let key = path.display().to_string();
                if last.as_deref() != Some(&key) {
                    let status = r.status().map(|s| s.label()).unwrap_or_else(|| "?".into());
                    println!();
                    println!("[{status}] {} - {} [{}]", map.artist, map.title, map.version);
                    println!("  AR {} CS {} HP {} OD {}  (map {}, set {})", map.ar, map.cs, map.hp, map.od, map.map_id, map.set_id);
                    if path.exists() {
                        println!("  File: {}", path.display());
                        if let Ok(bm) = Beatmap::from_path(&path) {
                            if let Some(b) = bm.bpm_info() {
                                println!("  BPM: {:.0}", b.main);
                            }
                            if let Some(sr) = StarRating::of(&bm, false) {
                                println!("  Stars: {}", describe(&sr));
                            }
                        }
                    } else {
                        println!("  File not found: {} (use --songs to point to your Songs folder)", path.display());
                    }
                    last = Some(key);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(if waiting_scan { 2000 } else { 300 }));
    }
}
