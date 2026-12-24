# Revopoint MetroY Ultra

Everything we know about this scanner: how to talk to it, what we may send, what it sends back, how each scan mode works, and what we measured. General parts of the app are described elsewhere: what is done in [USER_STORIES.md](../USER_STORIES.md), the calculations in [ALGORITHMS.md](../ALGORITHMS.md), and how to support another scanner in [ADDING_A_SCANNER.md](../ADDING_A_SCANNER.md).

All code that is only for this scanner is in [crates/device/src/metroy_ultra](../../crates/device/src/metroy_ultra/).

How sure we are is marked like this:

| Mark | Meaning |
|---|---|
| ✅ | Seen on the real scanner with our own app |
| 📄 | Read from Revo Scan's log or the SDK's code. Our app has not tried it |
| ❓ | A guess |

**Contents:** [Safety](#safety) · [The scanner](#the-scanner) · [1. Scan modes](#1-scan-modes) · [2. Connections](#2-connections) · [3. Every setting we may send](#3-every-setting-we-may-send) · [4. Laser modes](#4-laser-modes-single-cross-and-parallel) · [5. Full-field HD](#5-full-field-hd) · [6. With the turntable](#6-with-the-turntable) · [7. Reading without light](#7-reading-without-light) · [8. Colour camera](#8-colour-camera) · [9. Commands we don't send](#9-commands-we-dont-send) · [10. Calibration](#10-calibration) · [11. Buttons](#11-buttons) · [12. Measured results](#12-measured-results) · [13. Connection problems](#13-connection-problems) · [14. Revo Scan and the SDK](#14-revo-scan-and-the-sdk) · [15. Open questions](#15-open-questions) · [16. Sources](#16-sources)

## Safety

The command channel runs commands with **full rights on the scanner**. A mistake can permanently damage it.

- **Never** send firmware, recovery, network, region-code or file-write commands, and never free-form text. The code has no function for them.
- Send only the settings in section 3, within their limits. Adding one, or widening a limit, needs evidence and the user's OK.
- One setting per message, about 150 ms apart. `0x910` and `0x911` always go together: another project saw the video stall and the scanner restart when `0x910` was sent alone, and the scanner leave USB after four settings in one message 📄.
- **Opening the stereo camera turns on the laser**, even if no command is sent ✅.
- Close Revo Scan and Revo Metro first. Windows lets two programs open the scanner, but only one can use it.
- After closing the camera, wait 3 seconds before using the scanner again. This does not prevent every problem, see section 13.
- The serial number, the calibration and logs are private.

## The scanner

| Property | Value | How sure |
|---|---|---|
| USB | `2207:110C`, USB 3, one device with two cameras and one command channel (HID). Windows needs no extra driver | ✅ |
| Video interfaces | 0 is the stereo camera, 2 the colour camera | ✅ |
| Inside | A small Linux computer with a Rockchip processor | 📄 |
| Serial number | 17 characters. Counted from 1, characters 14 to 16 are the model code, here `0L8`. The SDK also takes `0L9`, `1L8`, `1L9`, `2L8` and `2L9` for this model, its camera type 36 | ✅ ours is `0L8`, 📄 the rest |
| Infrared cameras | Two, side by side, 1600x1200 each, about 13 cm apart. Focal length about 1,800 pixels | ✅ |
| Colour camera | One, 1600x1200, 28 mm from the left infrared camera | ✅ |
| Working distance | 200 to 400 mm in Revo Scan. Our laser points scatter about 0.04 mm up to 300 mm, and almost twice as much at 340 mm. The code has these limits in [mod.rs](../../crates/device/src/metroy_ultra/mod.rs) | ✅ |
| Light | Blue laser lines in three patterns, a stripe projector for HD, and blue light around the cameras for the markers | ✅ |
| Speed | About 108 frames per second taken and about 88 delivered in laser modes, 340 MB/s. That is about 20 GB per minute | ✅ |
| Buttons | Play, M, + and −, see section 11 | ✅ |
| Movement sensor | None that we can use. Nothing in the frames follows the movement ✅, and Revo Scan's requests for a gyroscope always time out 📄 | |
| Accuracy on the datasheet | 0.015 + 0.04 mm x L, with L in metres, as quoted by the user. Not reached or tested by us | 📄 |

## 1. Scan modes

| Mode | Light on the object | Who calculates 3D | What arrives | Frames per second | State in our app |
|---|---|---|---|---|---|
| Single line | 1 laser line | Our app | 2 infrared images | about 88 | ✅ Works |
| Cross lines | 2 sets of 17 crossing lines, one set per frame | Our app | 2 infrared images | about 88 | ✅ Works |
| Parallel lines | 15 lines | Our app | 2 infrared images | about 88 | ✅ Works |
| Full-field HD, continuous | A series of stripe patterns | The scanner | Depth image and 4 infrared images | about 8 at 800x600, as in Revo Scan | ✅ Depth every time |
| Full-field HD, triggered shots | The same | The scanner | The same, at 1600x1200 | about 1.4: one shot every 0.7 seconds | ✅ Depth in every shot |

The main difference:

- **Laser modes** send plain pictures. Our app finds the lines, matches left and right, and calculates the points. Each frame gives points only along the lines, so many frames are needed.
- **Full-field HD** sends a finished depth image. Each frame covers the whole view, but the scanner needs several pattern pictures for it, so frames are slow.

Both need the reflective **markers** in our app. They tell where the scanner is, so that frames can be joined. In HD our app does this only for full turns of the table (section 6).

## 2. Connections

```mermaid
flowchart LR
    PC[Our app]
    PC -- "USB command channel (HID): settings, file and temperature requests" --> S[Scanner]
    S -- "USB command channel: files and temperatures" --> PC
    S -- "USB video: stereo or depth frames" --> PC
```

### USB command channel

Every message starts with a 44-byte header. Numbers are little-endian. Code: [protocol.rs](../../crates/device/src/metroy_ultra/protocol.rs).

| Bytes | Content |
|---|---|
| 0–3 | `5A 5A 5A 5A`, always |
| 4–5 | What we want, see below |
| 6–7 | In an answer: 1 = found, 7 = not found, other = refused |
| 40–43 | Length of the data that follows |
| 44 on | The data |

| Request | Bytes 4–5 | Data we send | Answer |
|---|---|---|---|
| Change a setting | `01 01` | The text `echo s <register> <values> > /dev/rk_preisp` | **None.** Only the video shows whether it worked |
| Read a file | `00 05` | The path of one approved file | The file, up to 1 MB, in reports of 1,024 bytes |
| Read the temperatures | `06 05` | Property `0x13`, part 1 | Four values, in thousandths of a degree: the processor, then three sensors inside |

Every message and answer is a report of 1,024 bytes. A file request has 300 bytes, and its length field says 256, the size of the path field. An answer that is longer than one report goes on in the next ones as plain data, without a header ✅.

The scanner runs a setting as a command with full rights, so a wrong one could damage it. That is why our app can only send the settings in section 3, never free text.

**Rules when sending:** one setting per message, 150 ms apart, and `0x910` always together with `0x911`.

### USB video

Windows shows the scanner as two cameras: stereo and colour. We choose a video format when we open the camera, and that choice decides what arrives:

| Windows format | What it really is | Used for |
|---|---|---|
| `YUY2` 1600x1200 | Two grey images of 1600x1200 | ✅ Laser modes |
| `Y16` 1600x3600 | HD frame at 1600x1200 | ✅ HD in our app, 📄 single shots in Revo Scan |
| `Y16` 800x1800 | HD frame at 800x600: the whole view at half size, not cropped | ✅ Reliable HD in our app, 📄 continuous HD in Revo Scan |

`scanner formats` lists all of them. The bytes are only labelled as these formats: Windows must not convert them. The frame rate that Windows shows, 5 per second, is only a label.

**Changing the video mode takes the scanner 13 to 15 seconds** ✅, for example from HD to a laser mode or back. In Revo Scan's log this was so for every start in another format or size than the one before. When both were the same, the first frame came after 0.5 to 0.8 seconds, except in two of 16, both on 2026-11-26 and one of them after a failed start. Revo Scan waits up to 20 seconds. **Never close the camera in that time:** our app did so after 5 seconds, and the scanner stopped answering (section 15).

> **Opening the stereo camera turns on the laser**, even if we send no command. ✅

## 3. Every setting we may send

This is the full approved list, from [settings.rs](../../crates/device/src/metroy_ultra/settings.rs). Anything else is refused before it reaches the scanner.

| Register | Allowed values | What it does | How sure |
|---|---|---|---|
| `0x3001` | 7, 9, 11 | Laser pattern: 7 cross, 9 single, 11 parallel | ✅ |
| `0xb04` | 0, 1 | Laser or HD light off or on | ✅ for the laser |
| `0xb01` | 0, 1 | The blue light around the cameras, off or on | ✅ It went off in a pause |
| `0xb05` | 0, 1 | Projector. Always 0 in our app. Revo Scan sends 1 in HD with Feature tracking (5d) | 📄 |
| `0xb08` | 49 to 1045 | Laser brightness. Our 1 to 255 is converted in even steps | 📄 |
| `0xb07` | 0 to 255 | Probably the strength of the light for the markers. Revo Scan lowers it when it raises the gain | ❓ |
| `0x48d` | 1 to 255 | A level in the start sequence. We send 255. Revo Scan sends 200 for parallel lines | ❓ |
| `0x903` | 16 to 80, in steps of 8 | Camera gain. 16 is 1x, 32 is 2x | 📄 |
| `0x910` | 7,000 to 60,000 | Frame time, probably in microseconds. Longer means fewer frames | ❓ Unit |
| `0x911` | 200 to 6,000 | Exposure, in the same unit. Higher is brighter | ✅ Effect, ❓ unit |
| `0x707` | two values, 200 to 600 | Nearest and farthest distance in millimetres | 📄 |
| `0x483` | no value | Pause the depth video, HD only | 📄 Accepted by the scanner, effect not seen by itself |
| `0x481` | 1 | Continue the depth video, HD only | 📄 The same |
| `0x484` | 1 | Take one HD shot while the depth video is paused | ✅ One frame per command |
| `0x488` | 0, 1 | In HD, 1 gives a brighter picture than 0 at the same gain. Our laser modes always send 0; Revo Scan sends 1 there when the gain is above 1x | ✅ Effect in HD |

## 4. Laser modes: single, cross and parallel

All three share one workflow. Only the pattern and the camera levels differ.

### Workflow

```mermaid
flowchart TD
    A[Read calibration and temperature] --> B["Open the stereo camera, YUY2 1600x1200<br/>the laser lights up here"]
    B --> C[Wait for the first frame]
    C --> D[Send the start sequence]
    D --> E[Throw away frames taken during it]
    E --> F[Receive frames]
    F --> G[Find lines and markers in both images]
    G --> H[Match left and right, calculate 3D points]
    H --> I[Use markers to find the scanner's position]
    I --> J[Add the points to the cloud]
    J --> F
    F --> K[Send the stop sequence and close the camera]
```

`scanner grab`, `speed` and `record` without `--pattern` skip the start sequence. The scanner then uses the settings it already has.

If a command fails halfway, the stop sequence is still sent. After closing, the app waits 3 seconds before it uses the scanner again.

### Start sequence ✅

Code: `on_sequence` in [light.rs](../../crates/device/src/metroy_ultra/light.rs). The order comes from Revo Scan's log.

| # | Command | Purpose |
|---|---|---|
| 1 | `0x707 200 600` | Working distance |
| 2 | `0x3001` **pattern** | Choose the pattern |
| 3 | `0xb01 0` | Blue light off |
| 4 | `0xb05 0` | Projector off |
| 5 | `0x488 0` | Always 0 in our app |
| 6 | `0x903` **gain** | Camera gain |
| 7 | `0xb07` **level** | Marker light ❓ |
| 8 | `0xb01 1` | Blue light on |
| 9 | `0xb04 1` | Laser on |
| 10 | `0x910 7000` | Frame time |
| 11 | `0x911` **exposure** | Exposure, always right after `0x910` |
| 12 | `0x48d 255` | Unknown level |
| 13 | `0xb08` **brightness** | Laser brightness |
| 14 | `0xb07` **level** | Again, as Revo Scan does |
| 15 | `0xb04 1` | Again, as Revo Scan does |

Values that depend on the pattern:

| Pattern | `0x3001` | Direction number in the frames | What it is best at |
|---|---|---|---|
| Cross | 7 | 0 and 1, in turn | Many points quickly. Reached deepest into narrow slots |
| Single | 9 | 2 | Least scatter, and no doubt about which line is which |
| Parallel | 11 | 4 | Fine detail |

Values that depend on the object:

| Object | Gain `0x903` | Exposure `0x911` | `0xb07` | Brightness we start with | Sent as `0xb08` |
|---|---|---|---|---|---|
| Normal | 16 (1x) | 200 | 42 | 44 | 218 |
| Dark | 32 (2x) | 1,000 | 4 | 255 (Revo Scan: 193) | 1045 |
| Shiny | 16 (1x) | 800 | 10 | 90 | 398 |

**Revo Scan chooses these values per pattern and object together** 📄, while our app only looks at the object. Read from its log while choosing each one (6.4.5, 2026-12-23):

| Pattern | Object | Gain | Exposure | `0xb07` | Brightness (`0xb08`) | `0x48d` | `0x488` |
|---|---|---|---|---|---|---|---|
| Cross | Normal | 1x | 200 | 42 | 44 (218) | 255 | 0 |
| Cross | Dark | 2x | 1,000 | 4 | 193 (802) | 255 | 1 |
| Cross | Shiny | 1x | 800 | 10 | 90 (398) | 255 | 0 |
| Single | Normal | 1x | 200 | 42 | **4** (61) | 255 | 0 |
| Single | Dark | 1x | 1,000 | 8 | 80 (359) | 255 | 0 |
| Single | Shiny | 1x | 800 | 10 | 28 (155) | 255 | 0 |
| Parallel | Normal | 2x | 200 | 20 | 27 (151) | 200 | 1 |
| Parallel | Dark | 3x | 1,000 | 2 | 179 (747) | 200 | 1 |
| Parallel | Shiny | 1x | 800 | 10 | 204 (845) | 200 | 0 |

We compared both sets on 2026-12-23 ✅. On a white bust they gave the same result, and for a black plate ours found more with every pattern, so our app keeps its own values. The numbers are in section 12. Shiny was not compared.

Other controls in its laser window:

| Control | What it sends |
|---|---|
| Accuracy: High Accuracy or High-speed | The same commands, so the difference is on the PC |
| Exposure | Gain, `0xb07` and `0x488`, not the real exposure. With cross lines and Normal, a second click above step 2 did nothing |
| Laser brightness | Only `0xb08` |
| Auto | Changes `0xb08` by itself. We saw 49 become 47 |

### During a scan ✅

| Action | Commands |
|---|---|
| Change the brightness | `0xb08` with the new value |
| Pause | `0xb04 0`. The app checks in the pictures that the laser is off, then sends `0xb01 0`. If it can't tell, it closes the camera |
| Continue | `0xb01 1` → `0xb04 1` |
| After a lost connection | Open the camera and send the whole start sequence again |
| Change the pattern or object | Stop sequence, then the whole start sequence, with the camera open. Takes about 2.7 seconds. Works between two scans and in the middle of one ✅ (2026-12-24, single and cross, normal and dark) |

### Stop sequence ✅

`0xb04 0` → `0xb01 0` → `0xb05 0`, then close the camera.

### What each frame contains ✅

One frame has 3,840,000 bytes. Code: [stereo_frame.rs](../../crates/device/src/metroy_ultra/stereo_frame.rs).

| Bytes | Content |
|---|---|
| 0 to 1,919,999 | Left infrared image, 1600x1200, 8-bit grey |
| 1,920,000 to 3,839,999 | Right infrared image, the same size |

The first 100 bytes are not picture but a header:

| Byte | Content |
|---|---|
| `0x08` | Last button used on the scanner, see section 11 |
| `0x09` | 1 while that button is held down, then 0 |
| `0x0C`, 4 bytes | When it went down or up, in milliseconds. This is not the same clock as `0x14` |
| `0x12` | Direction number, which names the pattern: 0 and 1 are the two directions of the cross, 2 is the single line, 4 is parallel lines. The SDK also knows 15, which we have never seen |
| `0x14`, 4 bytes | The scanner's clock, in milliseconds |
| `0x50`, 4 bytes | Frame counter. The scanner takes about 108 frames per second and delivers about 88, so gaps are normal |
| `0x04`, 4 bytes | Random-looking values, meaning unknown |
| The rest | Unknown. Nothing in it follows the scanner's movement |

### What we calculate from it

| Result | From |
|---|---|
| Line centres, finer than one pixel | Each image |
| Marker centres | Each image |
| 3D points on the lines, in mm | Left and right line centres and the calibration |
| 3D marker positions, in mm | Left and right marker centres and the calibration |
| Scanner position | This frame's markers compared with the marker map |
| Coloured points | Not from these frames, which are grey. Photos from a second turn can colour them (section 8) |

A recording (`scanner record`) keeps every frame unchanged, the settings sent, the calibration and the temperature. All of the above can be calculated again later without the scanner.

## 5. Full-field HD

Revopoint's website calls it "Marker-free – Structured Light". The scanner projects a series of stripe patterns, takes a picture of each, and calculates one depth image from them. The object and scanner should stay still while one series is taken. How much movement is acceptable is not tested.

### 5a. What our app does now

Command: `scanner depth-frame <new folder> --allow-laser`, with `--small` for 800x600. Code: [full_field.rs](../../crates/cli/src/full_field.rs).

```mermaid
flowchart TD
    A["Open the stereo camera, Y16 1600x3600 or 800x1800"] --> B["Wait for the first frame<br/>often 13 to 15 seconds"]
    B --> C[Send the HD light sequence]
    C --> D[Throw away frames taken during it]
    D --> E[Receive 1 to 20 frames]
    E --> F[Send the stop sequence and close the camera]
    F --> G["Save raw data, 5 images and a report per frame"]
```

| # | Command | Purpose |
|---|---|---|
| 1 | `0x707 200 600` | Working distance |
| 2 | `0x483` | Pause the depth video |
| 3 | `0x481 1` | Continue it |
| 4 | `0xb01 0` | Blue light off |
| 5 | `0xb05 0` | Projector off |
| 6 | `0xb01 1` | Blue light on |
| 7 | `0x910 7000` | Frame time |
| 8 | `0x911 3000` | Exposure, the same for every brightness step |
| 9 | `0x488` **step** | Brightness, see below |
| 10 | `0x903` **step** | Gain, see below |
| 11 | `0xb07` **step** | Marker light, see below |
| 12 | `0x707 200 400` | Smaller working distance |
| 13 | `0xb04 1` | Light on |

After `0x483` and `0x481 1` the app waits 0.75 seconds instead of 0.15.

Stop: `0xb04 0` → `0xb01 0` → `0xb05 0`, as in the laser modes.

**800x600 is continuous video.** Every start gives depth, after the first frame.

**1600x1200 uses triggered shots** ✅, because continuous video at this size stopped giving depth after some frames. The start is the same except for two steps:

- Step 3 is `0x484 1` (take a shot) in place of `0x481 1`, so the video stays paused.
- Step 8 is `0x911 6000`, as in Revo Scan.

Then the app sends `0x484 1` for each frame, and one frame comes back about 0.7 seconds later. If none comes within 2 seconds, it asks again, up to 5 times. At the end it sends `0x481 1` after the stop commands, and `0x483` right before the camera closes, see below. Revo Scan sends more before each shot (5c), but it isn't needed.

**How Revo Scan changes between HD and laser** 📄 (its log, and the SDK's `CameraDevice::stopStream` for camera type 36). Our app does the same since 2026-12-24, and it worked the first time it was tried ✅:

1. Light off: `0xb01 0` → `0xb05 0`. After shots, `0x481 1`.
2. `0x483` right before the depth video closes. Before 2026-12-24 our app closed it while it ran.
3. Close the depth camera, then the colour camera, about 0.5 seconds each: cancel the open reads (`Flush`), release the reader, `Stop`, `Shutdown`. The whole video connection goes, while the command channel can stay. The SDK then waits 2 seconds before it opens video. Code: `close` in [video.rs](../../crates/device/src/video.rs).
4. Open the other mode and send no setting. The first frame comes after 13 to 15 seconds (section 2).
5. Only then send the start sequence. No `0x481 1` is needed for the laser video.

Revo Scan also writes `/dev/zx_misc` before opening: 0 for HD at 1600x1200, 1 otherwise. That isn't what lets the change work: one from HD to laser worked with 0. It also sends `SetCmd s 0x104 0` after the first laser frame, which ends a trigger mode that our app never turns on.

**Brightness** (`--brightness`, 1 to 10) is the same as "Exposure" in Revo Scan. That button does not change the exposure `0x911`. It changes three other settings ✅:

| Step | Gain `0x903` | `0xb07` | `0x488` |
|---|---|---|---|
| 1 | 16 (1x) | 14 | 0 |
| 2 | 16 (1x) | 14 | 1 |
| 3 | 24 (1.5x) | 9 | 1 |
| 4 | 32 (2x) | 6 | 1 |
| 5 | 40 (2.5x) | 5 | 1 |
| 6 | 48 (3x) | 4 | 1 |
| 7 | 56 (3.5x) | 3 | 1 |
| 8 | 64 (4x) | 3 | 1 |
| 9 | 72 (4.5x) | 2 | 1 |
| 10 | 80 (5x) | 1 | 1 |

The higher the gain, the lower `0xb07`, so the markers stay equally bright. Low steps suit light objects and high steps dark ones: a white bust was full at steps 1 to 4 and had striped holes at step 10, while the black plate only appeared from about step 7. The measured values are in section 12.

The first frame after the light goes on has mixed settings and often no depth, so it is left out. Without any command, frames arrive too, about two per second, but with **no depth** ✅.

### 5b. Continuous HD in Revo Scan 📄

Seen in 9 sessions at 800x600. No trigger is sent, and about 7.8 frames arrive per second. This is probably the normal Full-field HD. **Bold** commands are not approved in our app.

| # | Command | Purpose |
|---|---|---|
| 1 | `0x707 200 600` | Working distance |
| 2 | `0x483` | Pause the depth video |
| 3 | **`0x904 0`** | Sent when "fast scan" is set to off |
| 4 | **`0x702 800 600`** | A resolution inside the scanner. It is the same for both HD sizes, so it does not set the image size |
| 5 | `0x481 1` | Continue the depth video |
| 6 | `0x488 0` | Unknown ❓ |
| 7 | `0x483` | Pause again |
| 8 | **`0xa05 1`** | Choose the stripe pattern |
| 9 | `0x481 1` | Continue |
| 10 | `0x903 0x10` | Gain 1x |
| 11 | `0xb07 14` | Light level ❓ |
| 12 | `0xb01 0` → `0xb05 0` → `0xb01 1` | Blue light and projector, as above |
| 13 | `0x910 7000` → `0x911 3000` | Frame time and exposure |
| 14 | `0xb07 14` → `0x707 200 400` | Light level and smaller working distance |
| 15 | **`0x705 5`** | A background setting ❓ |
| 16 | **`0xa04 0`** | Joining of several frames: off |
| 17 | `0xb04 1` | Light on |

`0x702`, `0xa05`, `0x705` and `0xa04` go to each of the two cameras separately. The order of some steps differs a little between sessions. While scanning, Revo Scan also changes `0xb07` and the far distance in `0x707`.

**What its window offers in this mode** (Revo Scan 6.4.5, seen on 2026-12-23):

| Control | What it does |
|---|---|
| Exposure, 1 to 10 | The brightness steps in 5a |
| Auto | Meant to choose the step. We saw it on for about 20 seconds on step 10, and it sent nothing |
| 1x, 1.5x, 2x | Crops the view to see fine details. It sends no command, so the PC does it |
| Scanning distance, 200 to 400 mm | Leaves out nearer and farther points |
| Single Shot | Keeps one frame of the running video. It sends no trigger |
| Accuracy, object type | With Marker tracking only "FFHD High" and "Normal". Feature tracking also has "Dark/Black" (5d) |
| Colour | The button did nothing here. Only the turntable mode has "Color Scanning", which unlocks it |

### 5c. Triggered shots in Revo Scan 📄

Seen in 13 sessions at 1600x1200. We could check two of them against its other log, and both used the turntable.

1. Start with these commands. All 13 sessions sent the same ones, apart from the far distance in one and the place of `0x904 0` in another:
   `0x707 200 600` → **`SetCmd s 0x104 0`** → `0x483` (twice) → **`0x904 0`** → **`SetCmd s 0x104 1`** → **`0x484 1`** → **`0x702 800 600`** → `0x488 1` → `0xb07 14` → **`0xa05 1`** → `0xb01 0` → `0xb05 0` → `0xb01 1` → `0x910 7000` → `0x911 6000` → `0xb07 14` → `0x707 200 400` → **`0x705 5`** → **`0xa04 0`** → `0xb04 1`
2. The scanner is switched to trigger mode between the pause and the first `0x484 1`. That uses a separate message, not a register.
3. Send **`0x484 1`** for each shot, about once per second. One HD frame should come back per shot. There is no `0x481 1` in this start: the trigger takes its place.
4. With the turntable: turn a step, stop, take the shots, repeat. In the session of 1 December it took three shots per position, about 4.5 seconds per position, with colour video stopped meanwhile.
5. At the end, continue the normal video with `0x481 1`.

In all but one of 22 starts in its log, no setting was sent before the first frame, which takes 13 to 15 seconds after another video mode (section 2).

### What each frame contains ✅

One 1600x1200 frame has 11,520,000 bytes. Code: [depth_frame.rs](../../crates/device/src/metroy_ultra/depth_frame.rs). The 800x600 frame has the same parts at a quarter of the size: 2,880,000 bytes.

| Part | Bytes from | Content |
|---|---|---|
| Depth | 0 | 1600x1200, 16 bits per pixel. One step is 0.01 mm, and 0 means unknown |
| Left infrared | 3,840,000 | 8-bit grey, evenly lit |
| Right infrared | 5,760,000 | The same from the right camera |
| "Original" left | 7,680,000 | 8-bit grey with other light. The SDK gives it this name |
| "Original" right | 9,600,000 | The same from the right camera |

The first 100 bytes are the header with the same clock and counter as in the laser modes. They hide the first 50 depth pixels. The direction number was 0 in the frames we checked.

### What we can calculate from it

| Result | How | State |
|---|---|---|
| Distance in mm | depth value x 0.01 | ✅ Agrees with 20 markers, typically within 0.14 mm. Both use the same calibration, so this does not prove the true size |
| 3D point for each pixel | `X = (x - cx) * Z / f`, `Y = (y - cy) * Z / f`, `Z` = distance. `f`, `cx` and `cy` come from the scanner's calibration | Tried in a one-off script, not in the app |
| Marker positions | The infrared images. They are already straightened (rectified), and our marker code expects images that are not | Works in a one-off script, not in the app |
| Joined views | Markers first, later the object's shape and the turntable's angle | Not built |
| Colour | The colour camera, section 8 | Not built |

### 5d. HD with Feature tracking in Revo Scan 📄

Feature tracking uses the shape of the object instead of markers. Revo Scan allows it with HD and the turntable, but not with laser lines. It is a different way of measuring, not only different software (seen on 2026-12-23):

| | Marker tracking | Feature tracking |
|---|---|---|
| Light | `0xb01 1`, `0xb05 0` | `0xb01 0`, **`0xb05 1`** (projector) |
| Stripe pattern | `0xa05 1` | **`0xa05 3`** |
| Marker light `0xb07` | 14 at step 1 | 0 |
| Video format | `0x109` | `0x3` |
| Speed shown in its window | about 9.6 per second | about 14.6 per second |

The rest of the start is the same. "Dark/Black" sends exposure 5500, gain 2.5x, `0x488 1` and `0x705 10`; "Normal" sends exposure 3000, gain 1x, `0x488 0` and `0x705 5`. We have not used this mode in our app.

## 6. With the turntable

The turntable is a separate device: neither knows about the other, and our app coordinates them. Its commands and answers are in [TURNTABLE.md](TURNTABLE.md).

### Workflow with a laser mode

1. Connect, and ask for version, angles and whether the table is already turning.
2. Start the laser scan. The table waits until the markers show the scanner's position.
3. Turn 360 degrees slowly while frames arrive. The window starts with 60 seconds per turn.
4. On a pause, stop the table. On Continue, do the rest of the turn.
5. After the full turn, stop the scan.

Scans of a turning table work ✅. The user tried the automatic workflow above in the window with the real scanner and table (2026-12-24). The position comes from the **markers on the plate**, not from the table's angle.

### Workflow with HD and colour

`scanner turn-scan <folder>` does this ✅, from the command line only. Tested with 24 stops on 2026-12-23.

1. Read the calibration of all three cameras and save it in the folder.
2. Connect the turntable, then open the depth and colour video and turn on the light.
3. At each stop: one HD shot, then one photo with the light off (section 8). Both are saved at once.
4. Turn 15 degrees at 60 seconds per turn, wait until the table reports the end, then 0.3 seconds more. One stop takes about 4.3 seconds.
5. After the last stop the table turns once more, so it ends where it began. Then the light goes off.

Then the views are joined. `scanner turn-join <folder>` repeats only this part, without the scanner:

1. Find the markers in both infrared images of each shot ("original left" and "original right"). They are already straightened, so no lens correction is needed. Overexposed markers have a glow around them. In laser video such a bright ring is taken for a laser line and the marker is refused, but here it is accepted.
2. Work out from the markers where each view belongs. A marker counts once two stops have seen it. The table's own angle isn't used.
3. Leave out depth at edges: surfaces tilted more than 75 degrees away, and 3 pixels around every edge or wide gap. Gaps of up to 6 pixels, which dark surfaces are full of, take no margin with them. The scanner draws false surfaces there, and colours can come from the background.
4. Colour the points (section 8) and keep those at least 1 mm above the plate.
5. Average the position and colour of all points in each cube of 0.2 mm.

Code: [hd_turn.rs](../../crates/engine/src/hd_turn.rs), [shots.rs](../../crates/scanning/src/shots.rs), [depth_scan.rs](../../crates/scanning/src/depth_scan.rs), [shot_preview.rs](../../crates/scanning/src/shot_preview.rs). Turning slowly without stopping may work too, but has not been tested.

### How Revo Scan does it 📄

"Auto Turntable" always uses HD at 1600x1200, exposure 6000, with triggered shots (5c). Its settings: step 5 to 30 degrees, 35 to 90 seconds per turn, direction, and up to five turns, each with its own tilt from -30 to 30 degrees.

Before opening the video it writes 0 to `/dev/zx_misc`, which its log calls the "hard sync" switch. The other modes write 1. Our app doesn't need that switch for reliable shots at 1600x1200 ✅. Nor does it need it for colour (section 8) ✅.

Each step took about 4.5 seconds in a test of six steps on 2026-12-23:

1. `SetCmd s 0x104 0`
2. About 0.4 seconds later: `TURNSPEED=35`, then `TURNANGLE=-5`. The table answers after about 0.6 seconds, when the turn is done.
3. About 0.1 seconds later: `SetCmd s 0x104 1`, then the trigger `0x484 1`.
4. Wait about 3 seconds for the shot. If it takes longer than expected, it sometimes triggers again.

## 7. Reading without light

These only ask for values and never turn on the light. ✅

| Command | What we read | What it is for |
|---|---|---|
| `scanner info` | Whether a scanner is connected, and its serial number (private) | Finding it |
| `scanner formats` | The video formats Windows offers | Choosing a mode |
| `scanner calibration` | `/data/camparam/camparam.yaml` | Position, focal length and distortion of both infrared cameras. Needed for every 3D point |
| | `/data/camparam/metroExtra.bin` | Where each laser line can appear: 17 lines per cross direction, 15 parallel, 1 single |
| `scanner temperature` | Processor and internal sensors, and `/data/camparam/calibTemperature.json` | A warning if the scanner is more than 5 °C from its calibration temperature. That limit is a guess |
| `scanner depth-frame --color` (this command **does** turn on the light) | `Prgb.bin`, `Distort.bin` and `LC_RT.bin` in `/data/camparam/` | Focal length, centre, distortion and position of the colour camera |

These six files are the only ones our app may read.

## 8. Colour camera

`scanner depth-frame <folder> --color` takes a shot and a photo and saves the points with their colours (story H-03) ✅. Tested on 2026-12-23 with the table still. `scanner turn-scan` does the same for a full turn (section 6). The app's window doesn't use colour yet.

- **Video:** Windows offers `NV12` and `MJPG`, both 1600x1200 at 10 frames per second. We use `NV12`: a full-size brightness image, then one colour for each 2x2 block. Code: [color_frame.rs](../../crates/device/src/metroy_ultra/color_frame.rs).
- **It follows the depth camera** ✅: with the scanner's normal settings, one photo comes with each 1600x1200 depth frame, also with each triggered shot. No photo came with the colour camera alone, or with 800x600 depth.
- **The HD light spoils photos** ✅: they show its blue stripes. So we switch the light off for the photo. The light sometimes comes on by itself when the video opens, so the photo is never taken before the light has been switched off by command.
- **In Revo Scan 6.4.5** colour works only with "Auto Turntable" ✅. There, "Color Scanning" turns it on, with automatic exposure and white balance. The Color button did nothing with laser lines (Marker) or HD with Feature tracking. Our app doesn't need the turntable for it.

### Workflow

1. Read the calibration of the infrared cameras and the colour camera.
2. Open the depth video at 1600x1200, wait for a frame, then open the colour video.
3. Turn on the HD light and take the shot (5a).
4. `0xb04 0`: light off. Then `0x484 1`: this shot has no depth, but its photo has natural colours.
5. For another view, `0xb04 1` brings the light and the depth back ✅.

No other command is needed. Revo Scan also sends `SetCmd s 0x104` and uses `/dev/zx_misc` (section 6).

### How a point gets its colour

1. Turn the depth pixel into a 3D point, seen from the straightened left infrared camera.
2. Move it to the colour camera: `R * point + T`, both from `LC_RT.bin` (12 numbers of 4 bytes: 9 for the rotation, 3 for the position in mm).
3. Find its pixel with the focal length and centre (`Prgb.bin`: width and height in 2 bytes each, then 9 numbers) and the distortion (`Distort.bin`: 5 numbers).
4. Take the colour of that pixel. The colour camera sits 28 mm from the left one, so it can't see every point. A point more than 3 mm behind another at the same place is left out.

On the marker plate, 24 of 25 markers placed this way were within 1.4 pixels of the same markers in the photo, half of them within 0.6. The other one is partly hidden by the bust. Code: [color.rs](../../crates/calibration/src/color.rs), [coloring.rs](../../crates/scanning/src/coloring.rs).

### Laser shape with colours from photos

`scanner scan <laser recording> --photos <turn-scan folder> --save <file>` does this ✅. Tested on 2026-12-23 with a black aluminium profile. The object must stay in the same place on the plate for both turns: the app compares only the markers, so it can't notice a moved object.

1. One turn with laser lines (cross, dark object, 30 seconds) gives the shape. One turn of `turn-scan` (24 stops, brightness 10) gives the photos.
2. The marker maps of both turns are laid over each other. All 30 markers matched, within 0.031 mm.
3. Each laser point is looked up in every photo. Photos in which another point is in front of it are left out. The three that see it most directly are averaged.
4. Points without others around them are left out as strays.

Code: [photo_coloring.rs](../../crates/scanning/src/photo_coloring.rs).

Of 293,955 laser points, 99.94% got a colour. The rest were 158 strays and 11 points that no photo shows. Where both turns saw the surface, the HD surface was typically 0.05 mm from the laser one, and 95% within 0.15 mm. The laser surface was smoother: 0.054 mm thick against 0.103 mm. HD filled the slots better, where one laser turn left gaps between its lines. Neither was compared with the true size.

Revo Scan's logs of November show colour video, about 15 photos a second, together with laser video 📄. We have not tried that.

An image texture, sharper than one colour per point, also needs a mesh (story M-03).

## 9. Commands we don't send

Revo Scan sends these in HD. They are listed to explain its workflow, **not as permission to use them**. Adding one needs evidence and the user's OK.

| Command | Purpose | How we know |
|---|---|---|
| `SetCmd s 0x104 0` or `1` | 1 just before each trigger, 0 after the shot. Maybe trigger mode or colour video ❓ | Its place in the log |
| `0` or `1` to `/dev/zx_misc` | "Hard sync": 0 with the turntable, 1 otherwise | Revo Scan's log |
| `0x702 800 600` | Resolution inside the scanner | SDK function `setStreamResolution` |
| `0xa05 1` or `3` | Stripe pattern, for markers or features | SDK function `setFringePattern` |
| `0xa04 0` | Joining of several frames | SDK function `setMultiframeFusion` |
| `0x705 5` or `10` | Background setting, 10 for dark objects ❓ | SDK function `setBackGround` |
| `0x904 0` | Sent while setting "fast scan" | Only its place in the log |

Commands for firmware, recovery, network, region code and writing files are forbidden for good. See [AGENTS.md](../../AGENTS.md).

Others that the SDK knows 📄. We have tried none of them:

| Register | Purpose, as far as its code shows |
|---|---|
| `0x3001` with 8 and 12 to 15 | More laser patterns |
| `0xb00`, `0xb02`, `0xb03` | Switches |
| `0x701 1` | Continue the video in laser modes |
| `0x706`, `0x70a` | Depth quality |
| `0x912` | Automatic exposure, 0 is off |
| `0x913` | Part of the image used for depth |
| `0x914` to `0x917` | High dynamic range and contrast |
| `0x48c` | Enter or leave laser mode on some models |
| `0x4a0` | Raw messages to a small processor inside. Purpose unknown |

## 10. Calibration

The scanner keeps its calibration in `/data/camparam/`. Revo Scan's user calibration writes its results there, so the files are not always the factory ones ✅.

| File | Content | How sure |
|---|---|---|
| `camparam.yaml` | OpenCV text file: matrix and distortion of both infrared cameras, rotation and position between them, and the straightened views `pL`, `pR` and `Q`. It also has the serial number, which our app compares with the scanner | ✅ |
| `metroExtra.bin` | Where each laser line can appear, see below | ✅ |
| `calibTemperature.json` | The temperature at calibration: the average of the three inside sensors, without the processor. Missing if the user never calibrated the scanner | ✅ |
| `Prgb.bin` | Colour camera: width and height in 2 bytes each, then a 3x3 matrix of 4-byte numbers | ✅ |
| `Distort.bin` | Colour camera: 5 distortion numbers of 4 bytes, `k1 k2 p1 p2 k3` | ✅ |
| `LC_RT.bin` | From the straightened left infrared camera to the colour camera: 9 numbers of 4 bytes for the rotation, 3 for the position in mm | ✅ |
| `Q.bin`, `Pl.bin`, `mapparamL.bin`, `mapparamR.bin` | The same stereo geometry in other forms. We don't read them | 📄 |

All numbers are little-endian. Code: [files.rs](../../crates/device/src/metroy_ultra/files.rs) lists what may be read, and [crates/calibration](../../crates/calibration/src/) reads the contents.

### `metroExtra.bin` ✅

| Bytes | Content |
|---|---|
| 34 | Serial number, date and time, two unknown bytes |
| 10 per block | Its own size (2), block size (2), unknown (1), lines (1), unknown (1), block number (1), unknown (2) |
| 384 per line | 5 bands of 240 rows, then 8 numbers with the ends of the line |

- A band has 8 numbers of 8 bytes: first row, last row and six factors, for x², xy, y², x, y and 1. They give the place in the right image from the place in the left one.
- Blocks 0 and 1 are the two directions of the cross with 17 lines each, and block 2 is the 15 parallel lines. The block number is the direction number, except that parallel lines are block 2 and direction 4. Each block lists the lines from left to right, and then again from right to left.
- Block 3 is the single line, in another form that we don't need.
- The file counts pixels from their edge, and our code from their middle: half a pixel of difference.

Checked against Revo Scan's own points on the same images: typically 0.02 mm apart.

### Board images from Revo Scan's calibration ✅

A calibration in Revo Scan leaves image pairs of a flat board on the PC, in `%LOCALAPPDATA%\Revopoint\RevoScan6\calibration\RevoScanCalibration\default\<serial>\laserPlane\`. **Read only, and private.** A new calibration may overwrite them.

| Folder | Lines |
|---|---|
| `imgD0`, `imgD1` | The two directions of the cross |
| `imgD2` | Parallel lines |
| `imgD3` | The single line |
| `chkD0` to `chkD3` | Positions for checking, 4 in all |

Each `imgD` folder has 19 board positions. `LaserDataL0.bin` is the left image of the first one and `LaserDataR0.bin` the right one: 1600x1200, 8-bit grey. Our app uses the single-line set to remove points that are not on the laser's flat sheet of light.

## 11. Buttons

The scanner has no message for a button. Every video frame carries the last press in its header (section 4), so **the buttons only work while the camera is open** ✅. Code: [buttons.rs](../../crates/device/src/metroy_ultra/buttons.rs).

| Byte `0x08` | Button | In our app |
|---|---|---|
| `0x72` | Play | Starts, pauses and continues |
| `0x9E` | M | Chooses what + and − change: zoom or laser brightness |
| `0x73` | + | More |
| `0x8B` | − | Less |
| 0 | None since the scanner was switched on | |

A press counts when byte `0x09` is 1 and the time at `0x0C` is new. The first frame only sets the starting value, so an old press does nothing. Confirmed on 2026-12-24 with nine presses in a recording, and in the window during scans and pauses.

- In a pause, the camera stays open with the laser off, so that Play can continue the scan.
- After New Scan and between scans it stays open too, so that Play can start one. Opening it lights the laser for a moment. ✅ Tried on 2026-12-24 with three scans in a row.
- Revo Scan's library also looks for a second command channel for buttons. This scanner has only one. For some other models it swaps play and M 📄.

## 12. Measured results

Measured with our own app, one scene each unless noted. Names in backticks are recordings on this PC.

### Accuracy and repeatability

| What | Result |
|---|---|
| Flat board, single line, 19 positions | 21,757 points typically within 0.017 mm of flat, at most 0.144 mm |
| Flat boards, cross and parallel | Typically within 0.04 mm of flat. About 7 of 965,000 points wrong |
| Row error between the cameras | 0.07 to 0.14 pixels, no average offset. At 300 mm, one pixel is about 0.4 mm of depth |
| 20 mm aluminium profile, width | 19.71 mm with cross lines, 19.74 mm with a single line, 19.77 mm by caliper |
| The same, length | 49.2 to 49.4 mm, against 49.67 mm by caliper. Its sawn ends are rough |
| Cross against single line, same object | Typically 0.05 mm apart, 95% within 0.15 mm |
| Scatter on the profile | 0.035 mm with a single line, 0.049 mm with cross lines |
| Markers | 6.05 mm wide for 6 mm markers |

The profile was measured with the scanner about 8 °C colder than at its calibration. Its flat boards are Revo Scan's own calibration images.

### Object types with laser lines

Points per frame on a white bust and a black plate, with our values and Revo Scan's (section 4), 2026-12-23, `d7-*`:

| Pattern and object type | Bust, ours | Bust, Revo Scan | Black plate, ours | Black plate, Revo Scan |
|---|---|---|---|---|
| Single, Normal | 220 | 214 | 90 | 87 |
| Parallel, Normal | 1,038 | 1,041 | 16 | 45 |
| Single, Dark | 307 | 327 | 286 | 72 |
| Parallel, Dark | 960 | 965 | 1,607 | 964 |
| Cross, Dark | 584 | 627 | 5,489 | 4,877 |

Laser brightness on a black aluminium profile, one full turn each with the Dark values. The numbers are 0.5 mm cubes with points in them:

| Pattern | At 193 | At 255 | At 255, with twice the exposure |
|---|---|---|---|
| Single | 11,313 | 14,071 | 13,472 |
| Cross | 15,642 | 17,223 | 16,525 |
| Parallel | 16,123 | 17,100 | 16,926 |

- That is why our app starts at 255 for dark objects. The difference for cross lines is the least certain.
- On that profile, lines are only 4 to 36 grey levels above the background, and the image noise is about 0.4.
- An exposure of 4,000 lowers the rate to 76 frames per second.
- With Dark and a single line, a white bust is overexposed: 0.039 mm of noise instead of 0.023 mm.

### Full-field HD

Share of pixels with depth, for each brightness step:

| Step | Bust, 1600x1200 | Black plate, 1600x1200 | Bust, 800x600 | Black plate, 800x600 |
|---|---|---|---|---|
| 1 | 93% | 2% | 92% | 0% |
| 2 | 93% | 2% | 94% | 0% |
| 4 | 94% | 44% | 95% | 4% |
| 7 | 94% | 87% | 92% | 25% |
| 10 | 93% | 96% | 60% | 38% |

So one shot at a high step shows a white and a black object, but only at 1600x1200.

| What | Result |
|---|---|
| Triggered shots | Depth in all 100 of 5 starts. 3 triggers got no answer and were sent again |
| Continuous video at 1600x1200 | Only 3 of 8 starts gave depth, and one stopped after 11 frames. We don't use it |
| Repeated shots | 0.01 to 0.02 mm apart on the bust, about 0.1 mm on the black plate |
| Infrared images | Already straightened: 21 markers on the same row within 0.02 pixels |
| Full turn, 24 stops, white bust | Every view fits all views together within typically 0.011 mm (`h3-turn-full-1`) |

## 13. Connection problems

| What happens | What we know |
|---|---|
| The PC's USB controller resets and all USB devices drop out for some seconds | Seen on 2026-12-23 at 09:35:28 and on 2026-12-24 at 11:18:38 (Windows event USBXHCI 50), both after the camera was opened again. The second time it had been closed for 44 seconds, so waiting doesn't prevent it. Bluetooth and an external drive dropped out in the same way on 2026-12-24 at 14:00:42 and 14:09:26, both when laser video followed HD. Cause not proven. Until then our app closed the camera without stopping its video first (section 5a), which is probably the reason: since that is corrected, it has not happened again, but it was only tried once. Our app therefore keeps the camera open in pauses and between scans |
| The cable is pulled in a pause | Windows reports `0xC00D3EA2` for the camera and error 1167 for commands. Our app closes the camera and pauses. After plugging in, Continue sends the whole start again, which worked at the first try |
| No video for 2 seconds, or an incomplete image | Treated the same way |
| The scanner sends no video after HD | See section 15 |
| Opening the camera takes long | 13 to 15 seconds for the first HD frame is normal. Laser modes need about 5 seconds |

After a restart the scanner is back at its own start settings, with a dim laser, so the whole start sequence must be sent again.

## 14. Revo Scan and the SDK

- **Where its data is:** `%LOCALAPPDATA%\Revopoint\RevoScan6\`, with `logs\sdk.log` for the real commands, and `cameraparam\` and `calibration\` for calibration. Treat it as read-only.
- **How to learn a mode's commands:** switch to it in Revo Scan, then read the newest lines of `sdk.log`.
- **Video formats in the SDK:** `0x4` is the stereo pair of the laser modes, `0x109` is HD with four infrared images, and `0x3` is HD with two. The SDK adds its own numbers for single, cross and parallel lines, but they all arrive as `0x4`.
- **Why we don't use `3DCamera.dll`:** in laser modes it needs another library, `3dcameraAlg.dll`, to calculate points, and Revo Scan doesn't install that one. Revo Scan calculates the points itself. For HD the scanner calculates the depth, so there the DLL would probably work.
- **How Revo Scan scans with lasers:** find the line centres and markers, match left and right, calculate points, find the position from the markers, and afterwards improve all positions together, merge the points 0.3 mm apart and fill the markers' places. Read from its log and the names in its libraries.
- **Colour video with lasers:** its logs of November show about 15 photos per second together with laser video. We have not tried that.

## 15. Open questions

| Question | How to find out |
|---|---|
| Are Revo Scan's values for shiny metal better than ours? | Compare both on a shiny object |
| Does a laser mode after HD always work now? It failed four times out of four on 2026-12-23 and 24. Our app gave up in the middle of the change of mode, and it left the HD cameras half open. With both corrected (section 5a) it worked the first time, on 2026-12-24 at 14:18: first frame after 13.2 seconds, then 5 seconds at 88.5 frames per second with none lost, and no USB failure. Two things differed from the failures: the external drive was unplugged, and the laser came 2.5 minutes after HD. So the drive's part in it is not ruled out | Repeat it a few times, also from the window, right after HD and with the drive connected |
| Can the table turn slowly during HD? | Compare a slow turn with a still table |
| What do `0x488`, `0x48d` and `0xb07` really do? | Change one at a time and compare the images |
| Does the HD light go off at the end? | Look at the scanner after a test |
| Does the laser stay on if the app crashes, or if the video stalls while the cable stays in? | Controlled test |
| Is our size true? | Measure a warm scanner against a reference part known to a few microns |
| Does the HD depth have real 1600x1200 detail? | No 2x2 blocks repeat, so it isn't simply enlarged, but neighbouring pixels share noise. Compare fine detail with a laser scan |
| How far from the calibration temperature is too far? | Measure the same part cold and warm |
| Which exact unit do `0x910` and `0x911` have? | Compare the frame rate at several values |

## 16. Sources

| Source | Used for |
|---|---|
| Our own tests on the scanner since 2026-12-21 | Everything marked ✅ |
| Revo Scan 6 on this PC: its logs and what its window does | Commands, their order and the values per object |
| Code of Revopoint's `3DCamera.dll`, read but not copied | Message layout, frame layout and names of registers |
| [CloudClean](https://github.com/pranch555/CloudClean), a project for the same scanner on Linux | The first facts about the command channel. It has no licence, so only facts were used |

The detailed notes and evidence are in `research/`, on this PC only: they hold decompiled code and the serial number. Where its sections disagree, 16 to 21 (from code) win over 1 to 15 (from names and logs).

| Topic | Section of `research/RevoScan_SDK_Reference.md` |
|---|---|
| Commands and registers | 17, and `research/re-work/dll-hid-commands.txt` |
| Setting IDs of the SDK | 18 to 20, and `research/RevoScan_Extension_IDs.md` |
| Image formats and calibration files | 14 |
| Laser scanning in Revo Scan, from capture to mesh | 15 |
| Serial numbers and models | 16.6a |
| Frame header and direction number | 21.3, 21.4 |
| Laser processing and calibration needs | 21.5, 21.6 |
| Dangerous functions | 10, 17.3, 19.5 |
