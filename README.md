# SPLITR

Split songs into stems on your own computer locally.

[![Linux build](https://img.shields.io/github/actions/workflow/status/biotest052/Splitr/linux.yml?branch=main&label=linux%20build)](https://github.com/biotest052/Splitr/actions/workflows/linux.yml)
[![License: GPL-3.0](https://img.shields.io/github/license/biotest052/Splitr)](LICENSE)
[![Stars](https://img.shields.io/github/stars/biotest052/Splitr?style=flat)](https://github.com/biotest052/Splitr/stargazers)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20Windows-lightgrey)
![Rust](https://img.shields.io/badge/built%20with-Rust-orange)

![Separate page](resources/screenshots/separate.png)

## What it does

**Separate**
- Vocals and instrumental, or 4 and 6 stems (drums, bass, guitar, piano, other) with Demucs
- Ensemble mode: tick several models, weight them, and merge with average, median, max or min (waveform or spectrum), or compare mode that runs each one separately
- Fast, balanced and best quality presets, or your own segment size, overlap, batch size, Demucs shifts and denoise. "Auto" uses the settings that measured best for the chosen model
- Sample mode, to try settings on 30 seconds first
- 16-bit, 24-bit and 32-bit float WAV, FLAC or MP3, with your own file names

**Listen**
- A synced mixer with mute, solo and volume per stem
- A/B against the original, loop a section (Shift-drag), zoom and scrub
- Estimated tempo and key
- Drag a stem straight into another app (Wayland and Windows)

**Queue and models**
- Add files or whole folders; unfinished jobs return after a restart
- Searchable history, time estimates, desktop notifications
- Install and delete models from Settings, with disk use and speed measured on your machine

| Mixer | Models and settings |
| --- | --- |
| ![Stem mixer](resources/screenshots/mixer.png) | ![Settings page](resources/screenshots/settings.png) |

## Running it

Linux and Windows. On first launch SPLITR sets up its separation engine and starter model, which needs an internet connection.

On Linux these need to be installed: `ffmpeg`, `ffprobe`, `curl`, `sqlite3`, [`uv`](https://docs.astral.sh/uv/) and ALSA. An NVIDIA GPU is used when it works, otherwise the CPU.

```bash
cargo run --release -p splitr            # or: cargo run --release -p splitr -- song.flac
packaging/appimage/build.sh              # SPLITR-x86_64.AppImage
cd packaging/arch && makepkg -si         # Arch package
```

Building needs the Linux development packages listed in [the CI workflow](.github/workflows/linux.yml). On Windows, the [Windows workflow](.github/workflows/windows.yml) produces an installer and a portable ZIP.

## Keyboard

| Keys | Action |
| --- | --- |
| Ctrl+O, Ctrl+Enter | Add files, start |
| Space, ← → | Play or pause, jump 5 seconds |
| + −, A | Zoom the mixer, switch original and stems |
| Tab, Esc | Move between controls, close or stop |
| Ctrl+1–3, Ctrl+B | Switch page, collapse sidebar |

## Development

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets
cargo test --locked --workspace
```

`crates/splitr-core` holds everything without UI; `apps/splitr-desktop` is the GPUI app.

After installing Kim Vocal 2 and the engine, an opt-in test runs real inference:

```bash
cargo test --locked -p splitr-core real_worker_exports_readable_stems -- --ignored
```

## Models and licenses

SPLITR does not redistribute model weights. Each entry in [the catalog](resources/model_catalog/catalog.json) links its source and states what is known about its license; several have none published, so check before commercial use. Kim Vocal 2 downloads are verified against a pinned SHA-256.

SPLITR is GPL-3.0. The UI direction was adapted from [unslop](https://github.com/heydamir/unslop) by Damir Sokolovsky (CC BY 4.0).
