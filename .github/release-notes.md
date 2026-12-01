First release of osu-trainer rewritten in Rust, for osu! stable on Windows.

## Download

- **osu-trainer.exe**: the app. Run it, select a map in osu!, adjust and click **Create map**.
- **osu-trainer-cli.exe**: the same features from a terminal (`info`, `edit`, `watch`).
- **osu-trainer-rs-<version>-windows-x64.zip**: both executables and the README.

No install and nothing else to download: no ffmpeg, soundstretch or oppai.

## Features

- Detects the map selected in osu! automatically (read-only memory access)
- HP / CS / AR / OD sliders with locks that keep values across maps
- Rate / target BPM with BPM lock, with or without pitch change
- Scale AR / OD with speed, Hard Rock circle size, no spinners, high quality mp3
- AR/OD above 10: the map is created slower to be played with DT
- Live star rating (aim, speed, SS pp) of the new difficulty
- Map background thumbnail, CJK titles, settings saved between launches

## Not yet

4 profiles, global hotkeys and unused mp3 cleanup from the original osu-trainer are planned for the next version.
