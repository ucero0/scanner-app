# Technology stack

Created 2026-12-21. Companion to [USER_STORIES.md](USER_STORIES.md). Each device has its own document: [METROY_ULTRA.md](devices/METROY_ULTRA.md) and [TURNTABLE.md](devices/TURNTABLE.md). The methods we write ourselves are in [ALGORITHMS.md](ALGORITHMS.md). Versions are the latest stable releases on crates.io that day. Built and tested so far: the `device` commands, `calibration` and `cli` parts needed for M1, plus video capture and `recording` for M2. The rest is still a plan.

## Decisions

| Topic | Decision | Reason |
|---|---|---|
| Scanner access | **Direct USB** | Laser modes send raw images, and the DLL can't turn them into 3D without a file we don't have |
| Several scanners | **General traits and one list of models** (2026-12-24) | A new scanner needs its own folder and one line, see [ADDING_A_SCANNER.md](ADDING_A_SCANNER.md) |
| Architecture | **As SolidCraft:** layers, ports and commands (2026-12-24) | Both apps work alike and may be joined one day, see [ARCHITECTURE.md](ARCHITECTURE.md) |
| Language | **Rust** | Speed and memory safety with about 340 MB/s of video |
| Platform | **Windows 11, 64-bit** | Your current PC. Only the crates that talk to devices may depend on Windows |
| First scan mode | **Single-line laser** | No ambiguity about which line is which |
| Ways to scan | **Turntable and handheld** | Same marker tracking for both. Turntable first, because single-line mode is enough for it |
| Audience | **Personal use, on this PC** (2026-12-21) | Practical choices win over a commercial look or wide hardware support |
| Interface | **`egui`** with SolidCraft's interface kit | Simplest way to show live 3D, and close to SolidCraft for a possible move there |
| Revopoint DLLs | **Not used** | Possible exception: Full-field HD (story H-01) |

## Core tools

| Tool | Version | Status on this PC |
|---|---|---|
| Rust (`x86_64-pc-windows-msvc`) | 1.99.1 | Pinned in `rust-toolchain.toml`; `rustup` installs it on the first build. It is SolidCraft's version and changes only together with it (J-01). The code should build from 1.98 on, as theirs |
| Microsoft C++ build tools | 2022 | Present |
| Git | 2.38.1 | Present |
| GPU | RTX 2070 SUPER, 8 GB | Present |

## Libraries

### Scanner and video

| Need | Library | Version | Notes |
|---|---|---|---|
| Commands over HID | `hidapi` | 2.6.7 | 1024-byte reports; Windows already has the driver |
| Video capture | `windows` (Media Foundation) | 0.101.0 | Direct access gives raw frames with no hidden conversion. `windows-core`, same version, is needed by its macro for callbacks |
| Turntable over Bluetooth | `windows` (Bluetooth LE) | 0.101.0 | Already used for video, and needs no `unsafe` here. `btleplug` would add an async runtime for the same Windows functions |
| Raw bytes to structures | `bytemuck` | 1.25.2 | Frame metadata, binary files and points for the GPU |

### Processing

| Need | Library | Version | Notes |
|---|---|---|---|
| Geometry and matrices | `nalgebra` | 0.35.0 | Calibration, triangulation, poses |
| Large optimisation problems | `faer` | 0.24.4 | Final position refinement only (T-06) |
| Use all CPU cores | `rayon` | 1.12.0 | First version of every algorithm |
| Passing frames between threads | `crossbeam-channel` | 0.5.17 | Fixed-size queues, so memory can't grow without limit |
| Nearest-point search | `kiddo` | 6.4.0 | Markers and noise removal |
| GPU computing | `wgpu` | **30.x** | See the version warning below |

### Interface

| Need | Library | Version | Notes |
|---|---|---|---|
| Window and controls | `eframe` / `egui` | 0.38.1 | Simple and suited to live data. SolidCraft's changed copy in `vendor/`, with `winit` 0.30.13, because the kit needs it |
| Ribbon, tree, cards, theme | SolidCraft's `ui-kit`, `theme` and `ui-text` | 0.70.0 | Copied to `vendor/`, see [its README](../vendor/README.md). MIT or Apache 2.0 |
| Typefaces | IBM Plex Sans and Mono | – | In `crates/app/fonts/`. SIL Open Font Licence |
| 3D view | `wgpu` | **30.x** | Shares the GPU with processing |
| Opening files | Our own project screen | – | Main way to open scans (U-06) |
| Picking files elsewhere | Arke's integration API, version 1 | Arke 0.14.1 | Optional (U-08). JSON through `arke.exe --api`: `open`, `state`, `search`. [Documentation](https://github.com/Koimsurai/Arke/blob/HEAD/docs/integration.md) |
| Backup file dialog | `rfd` | 0.18.0 | Windows' own window, which is slow. Used only when Arke isn't available |

> **Version warning:** the newest `wgpu` is 31.0.1, but `eframe` 0.38.1 requires `wgpu` 30. Use 30 everywhere, otherwise the interface and our GPU code can't share data.

### Files

| Need | Library | Version | Notes |
|---|---|---|---|
| Settings | `serde` + `toml` | 1.0.230 / 1.2.3 | Readable text files, such as `logs/window.toml` and `logs/scan.toml`. Written to a second file first, so that a crash leaves a complete one |
| Scanner's JSON files | `serde_json` | 1.0.157 | Reads the calibration temperature, and GitHub's answers about releases |
| Updates: HTTPS | `ureq` | 3.6.0 | Small. Uses the encryption, certificates and proxy of Windows |
| Updates: checks | `sha2`, `minisign-verify` | 0.11.3, 0.3.2 | Whether a download is the published one |
| Updates: versions and zip | `semver`, `zip` | 1.0.28, 9.10.1 | Compare versions, unpack a release |
| Project database | `rusqlite` | 0.44.0 | Positions, markers, settings and 3D points; protects against crashes. **Raw video goes in plain files, not here** |
| Compressing recordings | `lz4_flex` | 0.14.2 | Optional; measure speed and benefit first |
| PNG images | `image` | 0.25.10 | Debug images |
| PLY | Our own reader and writer | – | Small, tested, and reads only what we need: binary files with 32-bit positions |
| STL | `stl_io` | 0.11.1 | |
| OBJ | Our own writer | – | Simple text format |
| `camparam.yaml` | Our own small reader | – | OpenCV's YAML header and matrix tags are non-standard, so a general parser may reject them |

### Quality

| Need | Library | Version |
|---|---|---|
| Errors | `thiserror` (libraries), `anyhow` (programs) | 2.0.21 / 1.0.105 |
| Logs | `tracing`, `tracing-subscriber` | 0.1.45 / 0.3.24 |
| Command-line tools | `clap` | 4.6.10 |
| Comparing decimals in tests | `approx` | 0.7.0 |
| Randomised tests | `proptest` | 1.12.0 |
| Formal verification of safety-critical parts (planned, S-04) | `kani-verifier`, in Ubuntu under WSL | 0.68.0 |
| Speed measurement | `criterion` | 0.8.2 |

### Release

| Need | Tool | Version | Notes |
|---|---|---|---|
| Build and publish | GitHub Actions, `windows-2025` | – | `.github/workflows/release.yml`, see [RELEASING.md](RELEASING.md). It uses the Rust version in `rust-toolchain.toml` |
| Licences of all libraries | `cargo-about` | 0.9.3 | Only for packaging, not part of the app. The version is also in the workflow |
| Installer | Inno Setup | 6.7.1 | Part of GitHub's `windows-2025`, which decides the version. Only for packaging |

**Python with OpenCV and Open3D** may be used as a development tool to compare results. It won't be part of the app.

## Project layout

This is the layout today. How the crates may use each other, and where this is going, is in [ARCHITECTURE.md](ARCHITECTURE.md).

```
scanner-app/
├─ crates/
│  ├─ device-api/   general traits, frames, settings and errors of a scanner
│  ├─ device/       scanners: list of models, USB and video
│  │  └─ src/metroy_ultra/  all that is only for the MetroY Ultra
│  ├─ turntable/    turntable commands, with a simulated one for tests
│  ├─ turntable-bluetooth/  the connection to the real turntable
│  ├─ update/       finds, checks and installs a new version
│  ├─ update-web/   reads releases from GitHub
│  ├─ recording/    record and replay sessions, and the shots of HD turns
│  ├─ calibration/  camparam.yaml, metroExtra.bin, rectification
│  ├─ recon/        lines, markers, matching, 3D points
│  ├─ tracking/     scanner position, marker map, refinement
│  ├─ scanning/     frames to one cloud, afterwards or live
│  ├─ alignment/    fits scans of a moved object together
│  ├─ part/         the scans of one part, as a tree on disk
│  ├─ fusion/       merging, mesh, export
│  ├─ engine/       what a user can do: scan, part, library, turntable
│  ├─ cli/          the same commands as text, and diagnostics
│  ├─ app/          windows and 3D view
│  └─ layers/       checks which crate uses which
├─ packaging/       builds and packs a release
├─ vendor/          SolidCraft's interface kit with its egui, unchanged
└─ testdata/        short recordings and synthetic images
```

Only `device` and `turntable-bluetooth` touch hardware, and only `update-web` the internet. Everything else also works from a recording.

## Data flow

```mermaid
flowchart LR
    S["Scanner"] -->|"USB video"| V["Capture"]
    A["Commands"] -->|"HID"| S
    V --> R["Recorder"]
    V --> P["Lines and markers"]
    R -->|"replay"| P
    P --> T["3D points and tracking"]
    T --> F["Fusion"]
    F --> U["3D view and export"]
```

## Rules

1. **Approved commands only.** A command channel can have full rights on the scanner, as on the MetroY Ultra. The app sends only listed registers with checked values, and has no firmware or free-form shell function.
2. **Device facts stay in the device crate.** Register numbers, file names, image sizes and headers belong in the folder of that scanner. Everything else uses the general traits in `device-api`.
3. **CPU first, GPU second.** Get a correct, tested version, then speed it up and compare the results. GPU code stays out of the measuring crates, see [ARCHITECTURE.md](ARCHITECTURE.md#layers).
4. **Capture never waits.** If processing is slow, frames are dropped and counted.
5. **Development outside OneDrive.** Raw recording is about 20 GB per minute. Drive A: had 494 GB free, C: 441 GB and B: 213 GB on 2026-12-21.
6. **Arke stays optional.** The app only exchanges messages with it, uses none of its code (AGPL licence), and works without it.
7. **CAD work belongs in SolidCraft.** Our app ends at a clean, correctly sized mesh or point cloud (M-07). It aligns scans of the same part with each other (epic 13), but not with a CAD model. SolidCraft stays optional too.
8. **Reused code keeps its notices.** Anything taken from an Apache 2.0 project such as SolidCore keeps its licence and attribution files. SolidCraft's code may be used, but not its name, logo or icons.
9. **Clean code origin.** No Revopoint DLLs, no pasted decompiled code, and no CloudClean code, since it has no licence. We use protocol facts and write our own implementation.

## Alternatives not chosen

| Alternative | Why not |
|---|---|
| `3DCamera.dll` | Can't produce laser points here; structures partly inferred; requires Revo Scan |
| `nokhwa` (camera library) | Extra layer over Media Foundation, when we need exact control of raw frames |
| CUDA | `wgpu` shares data with the 3D view and needs no extra toolkit. This PC has an NVIDIA card, so CUDA is a real fallback if speed is insufficient |
| SolidCore as our geometry engine | It builds exact CAD shapes, while we process measured points. It doesn't cover line detection, tracking or merging, and its README calls the API experimental |
| OpenCV inside the app | Heavy C++ dependency for the few functions we need. Acceptable fallback if marker detection proves too slow to write |
| Tauri / web interface | Sending large live 3D data to a web view adds work, and a polished look isn't a priority |

## Still to confirm

- That Media Foundation sustains full speed without losing frames (V-02).
- Whether live scanning needs the GPU. Measured on 2026-12-21: finding markers and the laser line takes about 11 ms per frame on one core, and about 4 ms on all 8, reading from disk included. Live needs 11 ms, so the CPU is enough for this part with single-line mode. Still open for the 3D view, fusion and many lines at once.
- The meshing method (M-03). An existing C++ library is acceptable here.
