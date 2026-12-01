# osu-trainer (Rust)

A Rust rewrite of [osu-trainer](https://github.com/FunOrange/osu-trainer) for osu! stable:
change a beatmap's speed, BPM, HP, CS, AR and OD in a couple of clicks and create a new
difficulty you can play right away.

## Features

- Detects the map selected in osu! (stable) automatically, read-only memory access
- HP / CS / AR / OD sliders, each with a lock that keeps the value across maps
- Speed: rate slider, target BPM, BPM lock, with or without pitch change (like NC)
- Scale AR / Scale OD with speed (like DT/HT), Hard Rock circle size, no spinners
- AR/OD above 10: the map is created slower and meant to be played with DT, like the original
- Live star rating, aim / speed and SS pp of the new difficulty (`rosu-pp`)
- Map background thumbnail, Japanese / Chinese / Korean titles
- Everything in one `.exe`: no ffmpeg, soundstretch or oppai needed
- Settings saved in `%APPDATA%\osu-trainer-rs\settings.toml`

Coming next: 4 profiles, global hotkeys, unused mp3 cleanup.

## Usage

Download `osu-trainer.exe` from the [releases](../../releases), run it, select a map in
osu!, tweak the sliders and click **Create map**. Press F5 in osu! if the new difficulty
doesn't show up. You can also drop a `.osu` file on the window.

`osu-trainer-cli.exe` does the same from a terminal:

```
osu-trainer-cli info "path\to\map.osu"
osu-trainer-cli edit "path\to\map.osu" --bpm 240 --ar 9.5 --no-spinners
osu-trainer-cli watch
```

`edit` options: `--rate`, `--bpm`, `--hp`, `--cs`, `--ar`, `--od`, `--no-scale-ar`,
`--no-scale-od`, `--change-pitch`, `--hr-cs`, `--no-spinners`, `--hq`, `--dry-run`.

## Audio timing (measured by the tests)

| Mode | Note onset offset |
|---|---|
| Pitch changed | < 0.1 ms |
| Pitch kept, 0.75x to 1.2x | about −5 ms, constant |
| Pitch kept, 1.5x | about −10 to −12 ms |

## Project layout

- `crates/osu-trainer-core`: read, edit and write `.osu` files, AR/OD maths, star rating
- `crates/osu-trainer-audio`: decode (symphonia), resample (rubato), time-stretch
  (Signalsmith Stretch), mp3 encoding (LAME)
- `crates/osu-trainer-memory`: osu! stable memory reading (same signatures as gosumemory / tosu)
- `crates/osu-trainer-app`: the window (egui), `osu-trainer.exe`
- `crates/osu-trainer-cli`: the command-line tool

## Building

On Windows you need Rust (rustup, MSVC toolchain), the Visual Studio C++ build tools and
LLVM (`winget install LLVM.LLVM`, used to build Signalsmith Stretch). Then:

```
cargo test
cargo build --release
```

## License

GPL-3.0-or-later, like the original osu-trainer. Not affiliated with osu! or ppy.
