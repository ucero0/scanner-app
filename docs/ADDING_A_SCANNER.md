# Adding a scanner

The app knows scanners only through a few general traits. Everything about one model is in its own folder in the `device` crate, and one line registers it. The window, the command line, recordings and all calculations then work with it unchanged.

> With story [S-05](USER_STORIES.md#s-05--p2-solidcrafts-architecture), only `main.rs` will use the list of models. The steps for a new scanner stay the same. See [ARCHITECTURE.md](ARCHITECTURE.md).

```mermaid
flowchart LR
    A["app, cli, scanning, recording"] -->|"general traits"| M["device-api"]
    B["app, cli"] -->|"find, connect"| R["device: models.rs<br/>list of models"]
    R --> U["metroy_ultra/"]
    R --> N["your_scanner/"]
    U -.->|"implements"| M
    N -.->|"implements"| M
```

## The parts

The general part is in [crates/device-api/src](../crates/device-api/src/), without USB or Windows. Real scanners are in [crates/device/src](../crates/device/src/):

| File | What it holds |
|---|---|
| [models.rs](../crates/device/src/models.rs) | `MODELS`, the list of supported scanners, and the functions that find and connect one |
| [model.rs](../crates/device-api/src/model.rs) | The traits, see below |
| [frames.rs](../crates/device-api/src/frames.rs), [controls.rs](../crates/device-api/src/controls.rs), [calibration_files.rs](../crates/device-api/src/calibration_files.rs) | General images, settings and calibration files |
| [scanners.rs](../crates/device-api/src/scanners.rs) | The traits `Scanners` and `Video`: find, connect, start the video. [UsbScanners](../crates/device/src/scanners.rs) does it for every model |
| [usb.rs](../crates/device/src/usb.rs), [video.rs](../crates/device/src/video.rs) | USB and video for every model |
| [metroy_ultra/](../crates/device/src/metroy_ultra/) | The first model, as an example |

| Trait | What it does |
|---|---|
| `ScannerModel` | Facts and decoding, no connection needed: name, USB ID, video formats, frames, calibration files, brightness, working distance |
| `Scanner` | A connected scanner: reads its calibration and temperatures, and turns on the light |
| `ScannerLight` | The light while it is on. Dropping it must turn the light off |
| `ButtonWatcher` | Finds new button presses in the frames |
| `FullField` | Only for scanners that calculate depth themselves |

## Steps

1. **Document it first.** Write `docs/devices/<NAME>.md`, with facts apart from guesses. Use [METROY_ULTRA.md](devices/METROY_ULTRA.md) as the pattern.
2. **Agree on safety.** List the settings that may be sent and their limits, and get the user's OK for each. Keep that list in one file and refuse everything else, as in [settings.rs](../crates/device/src/metroy_ultra/settings.rs).
3. **Add a folder** `crates/device/src/<name>/` that implements `ScannerModel`, `Scanner`, `ScannerLight` and `ButtonWatcher`. If the scanner has no buttons, the watcher returns `None`. If it can't calculate depth, `full_field` returns `None`.
4. **Register it:** add `mod <name>;` to `lib.rs` and one line to `MODELS` in `models.rs`.
5. **Choose its `id` for good.** Recordings and turn-scan folders store it to know how to read their frames.
6. **Test without the scanner:** the settings list, the start and stop commands, frames that are too short, and damaged calibration files.
7. **Ask the user** before the first test that turns on a light or changes a setting.
8. Run `check.ps1`.

## What the app expects

- Two grey images side by side, of any size, from cameras with a known stereo calibration. [other_scanner.rs](../crates/device-api/src/other_scanner.rs) is a made-up scanner with smaller images for tests.
- A calibration that can be turned into `StereoCalibration`, and `LaserLines` for patterns with many lines.
- Reflective markers for finding the position.
- A working distance between 150 and 600 mm. The app searches for points only there, and a test fails if a registered scanner needs more. Then change `DistanceRange::LIMITS` and the defaults of `MarkerSettings` and `ProfileSettings`.
- Commands over HID and video that Windows shows as a camera. A scanner with another connection, such as Wi-Fi, also needs changes in `usb.rs` and `video.rs`.

If several scanners are connected, the app uses the first one it finds. There is no choice in the window yet.
