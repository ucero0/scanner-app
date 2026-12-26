# User stories: Rust 3D scanner app

Created 2026-12-21. The app talks **directly to the scanner over USB**, without the maker's software. The first supported scanner is the Revopoint MetroY Ultra: how it works and what we measured is in [METROY_ULTRA.md](devices/METROY_ULTRA.md). Technologies are in [TECH_STACK.md](TECH_STACK.md); the raw evidence is in [RevoScan_SDK_Reference.md](../research/RevoScan_SDK_Reference.md) ("Ref" below).

**Status:** ✅ done · 🔨 in progress · ⬜ to do · 🔒 blocked by an open question

**Priority:** **P1** = needed for a first real 3D scan · **P2** = needed for a usable app · **P3** = later

**Decided:** the app supports **both turntable and handheld** scanning (2026-12-21). Turntable comes first, because it can work with single-line mode alone and doesn't need `metroExtra.bin`, which was decoded later.

**Also decided:** the app is for **personal use on this PC**, so installer and sharing work is low priority. Releases on GitHub and updates in the app were added on 2026-12-24 (Q-04, Q-05).

**Assumptions, not yet confirmed:** standalone Windows app, reflective markers for tracking, one scanner.

## Overview

| Epic | Stories | Status |
|---|---|---|
| [0. Research](#epic-0-research) | R-01 to R-12 | ✅ Done |
| [1. Project setup](#epic-1-project-setup) | S-01 to S-05 | S-01 to S-03 and S-05 done |
| [2. Scanner connection](#epic-2-scanner-connection-and-commands) | D-01 to D-10 | D-02 to D-04 and D-10 done; D-01, D-05 to D-09 in progress |
| [3. Video capture](#epic-3-video-capture) | V-01 to V-05 | V-01 done; V-02 to V-04 in progress |
| [4. Recording and replay](#epic-4-recording-and-replay) | P-01 to P-03 | P-01, P-02 done |
| [5. Calibration](#epic-5-calibration) | C-01 to C-04 | C-01 to C-03 done |
| [6. Single-line 3D](#epic-6-single-line-3d) | L-01 to L-06 | L-01 to L-04 done; L-05, L-06 in progress |
| [7. Cross and parallel lines](#epic-7-cross-and-parallel-lines) | X-01 to X-04 | X-01, X-04 done; X-02, X-03 in progress |
| [8. Markers, tracking and turntable](#epic-8-markers-tracking-and-turntable) | T-01 to T-10 | T-01 done; T-02 to T-05, T-07, T-10 in progress |
| [9. App interface](#epic-9-app-interface) | U-01 to U-16 | U-09 to U-11 and U-16 done, U-01 to U-06 and U-12 to U-15 in progress |
| [10. Fusion and mesh](#epic-10-fusion-and-mesh) | M-01 to M-07 | M-01, M-02 in progress |
| [11. Full-field HD and colour](#epic-11-full-field-hd-and-colour) | H-01 to H-04 | H-01 to H-03 in progress, H-04 ⬜ |
| [12. Release](#epic-12-release) | Q-01 to Q-05 | Q-01, Q-04, Q-05 in progress |
| [13. Several positions](#epic-13-several-positions) | A-01 to A-13 | A-01, A-02 and A-04 to A-06 and A-08 done, A-03, A-07 and A-10 to A-13 in progress |
| [14. Close to SolidCraft](#epic-14-close-to-solidcraft) | J-01 to J-03, J-05 | Done |

## Milestones

| Milestone | Stories | It is reached when |
|---|---|---|
| **M1. Talk to the scanner** | S-01 to S-03, D-01 to D-03, C-01 | Calibration read from the scanner matches the copy on disk. **Reached 2026-12-21** |
| **M2. Record frames** | D-04 to D-07, V-01 to V-05, P-01 to P-03 | A laser scan is recorded and replayed without the scanner |
| **M3. First 3D points** | C-02 to C-03, L-01 to L-06 | Single-line scan of a known object has the right size |
| **M4. Turntable scan** | T-01 to T-04, T-07, U-01 to U-03 | One full turn builds one aligned cloud on screen, using single-line mode |
| **M5. Handheld scan** | X-01 to X-04, T-05, U-04 to U-05 | Moving the scanner around an object builds one aligned cloud |
| **M6. Finished model** | C-04, T-06, T-08 to T-09, U-06 to U-09, M-01 to M-07 | A scan exports as a clean STL |

Epics 11 and 12 come after M6, or earlier if they become important. T-10 was brought forward on 2026-12-23.

---

## Epic 0: Research

All done by reading files, code, logs and the Windows device list. The scanner was first contacted later, in M1, with file reads only.

| ID | Completed task | Result |
|---|---|---|
| R-01 ✅ | List the functions of `3DCamera.dll` | 120 exports catalogued (Ref 1–10) |
| R-02 ✅ | Decompile the SDK | 5,909 SDK and 1,616 algorithm functions in `research/re-work/` |
| R-03 ✅ | Recover signatures and data structures | Ref 16 and 18 |
| R-04 ✅ | Decode extension settings | 89 IDs in [RevoScan_Extension_IDs.md](../research/RevoScan_Extension_IDs.md); a few meanings still open (Ref 20.5) |
| R-05 ✅ | Document the USB/HID command protocol | Frame format, file read, register writes (Ref 17) |
| R-06 ✅ | Identify the scanner model | MetroY Ultra, code `0L8`, type 36 (Ref 14, 16.6a) |
| R-07 ✅ | Understand the 3D pipeline in laser modes | Scanner sends stereo images; the PC computes the points (Ref 15, 21) |
| R-08 ✅ | Find the frame metadata | First 100 bytes of each PAIR frame; byte `0x12` is the direction tag (Ref 21.3). From code, not yet seen in a real frame |
| R-09 ✅ | Find the calibration files | `camparam.yaml` is readable text; stereo baseline about 128 mm |
| R-10 ✅ | Extract the cross-line start-up sequence | Timed commands from `sdk.log`, listed in D-05 |
| R-11 ✅ | Check how Windows sees the scanner | USB `2207:110C`: two camera devices plus one HID device, so no custom driver |
| R-12 ✅ | Choose the approach | Direct USB, starting with single-line laser mode |

---

## Epic 1: Project setup

### S-01 ✅ P1: Install the tools
As a developer, I want Rust and its build tools installed, so that I can compile the app.
- [x] `rustc` and `cargo` run in a new terminal.
- [x] A hello-world program builds with the MSVC toolchain.

### S-02 ✅ P1: Create the project
As a developer, I want a workspace split into clear crates, so that each part can be tested alone.
- [x] The project is in Git and **outside OneDrive** (`C:\dev\scanner-app`).
- [x] The crates in [TECH_STACK.md](TECH_STACK.md#project-layout) exist and build.
- [x] No Revopoint DLL, decompiled code or CloudClean code is in the repository.

### S-03 ✅ P1: Automatic checks
As a developer, I want formatting, lint and tests to run with one command, so that mistakes are caught early.
- [x] One command runs format check, lint and all tests that need no scanner.
- [x] Tests that need the scanner are separate and never run by default.

### S-04 ⬜ P2: Prove the safety-critical code
As a user, I want the code that can change my scanner to be proven correct, so that no input can send an unsafe command.
- [ ] Kani runs in Ubuntu under WSL, because it doesn't support Windows. The logic to prove must build there without the Windows and USB libraries; it may need its own crate.
- [ ] Proven: no setting can produce a register or value outside the approved table.
- [ ] Proven: reading USB replies and frame headers never crashes, for any bytes up to a stated length.
- [ ] One command runs all proofs, and the guide says when to run it.

### S-05 ✅ P2: SolidCraft's architecture
As a developer, I want the app built like SolidCraft, so that every part has one place, the window and the command line do the same, and both apps can be joined one day. *The target, its rules and today's gaps are in [ARCHITECTURE.md](ARCHITECTURE.md), decided 2026-12-24.*

Each step is a change of its own. The app behaves the same after it, `check.ps1` passes, and the fixed gaps are removed from the document.
- [x] 1. **Check:** `check.ps1` fails on a dependency that the layers don't allow. Today's gaps are listed as exceptions, and that list may only get shorter. *It asks Cargo for every use, also in tests (2026-12-24).*
- [x] 2. **Scanner port:** the traits and general types are in `device-api`, without `hidapi` and `windows`, also in their errors. `recording` no longer uses `device`. [ADDING_A_SCANNER.md](ADDING_A_SCANNER.md) is updated. *Whoever opens a recording passes in how to find its model (2026-12-24). The programs from before and after gave identical files for a single, a cross and a parallel recording, a short turn-scan, markers and tracking.*
- [x] 3. **Scanner passed in:** `scanning` gets the scanner and its video through the port `Scanners`, and no longer uses `device`. *Tests with a made-up scanner check the order of laser and camera at start, pause, standby, failure and end (2026-12-24). On the real scanner, 5 seconds with a single line sent the same commands as before and gave 88.6 frames per second with none lost. Pause, standby and the buttons work in the window, tried by the user.*
- [x] 4. **Turntable port:** the Bluetooth part is in `turntable-bluetooth`, and `Remote` gets its `Link` passed in. *The simulated turntable passes all its tests (2026-12-24). The real one also turned 10 degrees and back, and ended 0.04 degrees from where it began by its own reading.*
- [x] 5. **Engine:** the scan, the part, the library and the scan with the turntable are in `engine`, with their tests, typed errors and no `egui`. Clouds are still prepared for the graphics card on another thread, so the window doesn't freeze. *Tests run whole scans with a made-up scanner, one of them with the simulated turntable and a pause (2026-12-24). The scan code from before and after gave identical files for a single, a cross and a 3,935-frame bust recording.*
- [x] 6. **Commands in the window:** ribbon, cards and Browser only send commands and read the session. Presses of the scanner's buttons arrive as events. The window asks the questions, such as the one about an unsaved scan. *The window can't do it any other way: everything that changes the scan, the part or the table is private to `engine` (2026-12-24). Three recordings gave the same files as before step 5. A recording and a part were opened in the real window; the user tried it with the real scanner, its buttons and the turntable, and everything worked (2026-12-24).*
- [x] 7. **Commands in `cli`:** `part`, `turn-scan` and laser scans run through `engine`, and `recording` owns the turn-scan folders. `--allow-laser` follows from the command's effect. *A turn in HD is tested with made-up pictures and the simulated turntable, also when it is stopped halfway (2026-12-24). On the real scanner and turntable, 3 stops ran as before, see the last check.*
- [x] Results are unchanged: files made before and after from the same recordings are identical. *On 2026-12-24 the `cli` from before and after step 7 gave identical files for laser scans with a single line, a cross, board images and photos, two HD turns (3 and 24 stops), and parts with one and two scans that were merged and given an origin. The window's scan code gave identical files for three recordings, see steps 5 and 6.*
- [x] Connecting, laser scan, pause, all four buttons, the turntable, HD and closing during a scan still work with the real devices. *After step 6 the user tried all of it in the window except HD, and it works. After step 7, `turn-scan --only 3` took 3 HD stops: the markers fit within 0.04 mm, and the table turned exactly 45 degrees by its own reading (2026-12-24). The change of laser mode during a scan came in between and has its own checks in D-10.*

## Epic 2: Scanner connection and commands

### D-01 ⬜ P1: Find the scanner
As a user, I want the app to detect my scanner, so that I don't have to configure anything.
- [x] Finds USB `2207:110C` and shows its serial number.
- [x] Clear message for "in use by another program". Windows lets two programs open the scanner, so we look for running Revopoint programs.
- [ ] Clear message for "not connected": written, still to be tried with the cable unplugged.

### D-02 ✅ P1: Read a file from the scanner
As a developer, I want to read files over HID, so that I can get the factory calibration.
- [x] Reads `/data/camparam/camparam.yaml` with command `00 05`.
- [x] Handles multi-report replies, "not found" and timeouts.
- [x] Only paths on an approved list can be read.

### D-03 ✅ P1: Block dangerous commands
As a user, I want the app to be unable to damage my scanner, so that a bug can't brick it.
- [x] Only approved registers can be written, each with a checked value range.
- [x] The app has no function that accepts free-form shell text.
- [x] Firmware, recovery, network, region-code and file-write commands do not exist in the code.
- [x] Unit tests prove unapproved registers and values are rejected **before D-04 is tried on the scanner**.

### D-04 ✅ P1: Send a setting
As a developer, I want to write one register at a time, so that the scanner stays stable.
- [x] Commands are sent one at a time with a safe delay (start at about 150 ms, Ref 17.1).
- [x] Frame time `0x910` and exposure `0x911` can only be set together.
- [x] Every command is logged. There are no replies: Revo Scan asks for none on this scanner (all 5,018 commands in its log).
- [x] The real scanner accepts the commands: on 2026-12-21 the frame rate rose from 28.9 to 88.5 per second and exposure dropped as set.

### D-05 🔨 P1: Start and stop laser mode
As a user, I want to turn the laser on and off, so that I can scan.
- [x] Cross-line mode follows the sequence Revo Scan logged ([METROY_ULTRA.md](devices/METROY_ULTRA.md), section 4).
- [x] Single-line uses `0x3001 9`. Confirmed on the scanner on 2026-12-21: one near-vertical line in both cameras.
- [ ] The laser turns off on stop, on normal exit, after a handled error and on Ctrl+C. The commands (`0xb04 0` → `0xb01 0` → `0xb05 0`, as logged) work: the user saw the laser go off after a normal recording on 2026-12-21. Errors and Ctrl+C are tested offline only.
- [x] Pause switches the laser off and keeps the camera open, so that Continue takes 0.15 seconds instead of 5.7. The user saw the laser go off on 2026-12-23, in three pauses with cross lines; the pictures confirmed it within 0.23 seconds. The app checks in the pictures that no long line is left. If a line stays or appears later, it closes the camera. If no line was in view before the pause, nothing can be confirmed: since 2026-12-24 the camera then stays open too, so that the scanner's buttons work, and the window shows "LASER OFF, NOT CONFIRMED". In three pauses on 2026-12-24 the pictures confirmed that the laser went off; the unconfirmed case came up later that day, with no line in view: the camera stayed open and Play continued the scan. Revo Scan also keeps the camera open, and its code shows no command that turns the laser off.
- [x] Pause switches the blue light off too, with `0xb01`. The user saw both lights go off on 2026-12-23. Continue then takes 0.3 seconds.
- [x] Tracking continues after such a pause. In `scans/scan-5.ply` (2026-12-23, single line, one Continue), points from before and after the pause are typically 0.025 mm apart, the same as within a stretch without a pause (0.030 mm).
- [x] The same with cross lines, in `scans/scan-6.ply` (2026-12-23): typically 0.026 mm apart. Both parts overlap little there, so only 781 points could be compared.
- [ ] We test and document what the laser does if the app crashes.

### D-06 🔨 P1: Recover from disconnection
As a user, I want the app to survive an unplugged cable or scanner reset, so that I don't lose my work.
- [ ] The app detects a lost scanner or stalled video and reports it.
- [x] After reconnection it replays the full start-up sequence. On 2026-12-23 the user pulled the cable during a pause. Resume, 34 seconds after the loss, opened the camera at the first try, and the scan went on for 90 seconds.
- [ ] The scan so far can be continued or saved. Continuing works on the scanner: in `scans/scan-6.ply`, points from before and after the cable was pulled are typically 0.035 mm apart, the same as within a stretch without a break (0.037 mm). Saving while the scanner is still gone is tested offline only.
- [ ] A laser scan right after Full-field HD starts. *On 2026-12-24 it hung the scanner: changing the video mode takes it 13 to 15 seconds, and the app closed the camera after 5. It also closed the HD video without pausing it first, as Revo Scan does. With both corrected, the laser video did start after 13.2 seconds, but then the computer's USB controller failed. Our app had not closed the HD cameras cleanly. It now closes them in the order of Revo Scan's SDK. The first try with that worked: `turn-scan`, then 5 seconds of laser video without a lost frame or a USB failure. Still to be repeated from the window, right after HD and with the external drive connected.*

How it works since 2026-12-23: when the video stops, no image comes for 2 seconds, an image arrives incomplete or a USB command fails, the app closes the camera and pauses the scan with a message. Points and markers stay in memory. Resume always starts the camera and the whole laser sequence again, not sooner than 3 seconds after the camera closed. If that fails, the scan stays paused and Resume can be pressed again. Stop, then Save, keeps what is there. A damaged recording still ends the scan and keeps its points.

**Tested offline, with stand-ins for the scanner:**
- Loss during a scan, during a pause and during Resume. Each one pauses the scan and is reported, and the source is closed.
- After the scanner is back, nothing starts until Resume is pressed.
- A scan continued with the scanner in another place lines up with its first part, and the saved file is right.
- A scan can be saved after a loss during a scan or a pause, without continuing.

**Not tested on the scanner:**
- A cable pulled while scanning, not during a pause. During a pause, Windows reports 0xC00D3EA2 ("device is no longer present") for the camera and error 1167 for the commands.
- How soon a loss is reported, and what happens when the USB controller resets.
- How long the scanner needs to be ready after it is plugged in again. If Resume comes too early, it should fail and can be pressed again.
- Whether the laser goes off if the video stalls while the cable stays in. The app sends the off commands and closes the camera, but without pictures it can't check. Its message says to unplug the scanner if the laser is still on.
- What happens if Windows never answers while the camera opens or closes. The app sets no time limit for opening, so Stop would then wait and the scan could not be saved.

If the app has already closed the camera during a pause, it notices a pulled cable only at Resume.

### D-07 🔨 P1: Choose the object type
As a user, I want to say whether an object is normal, dark or shiny, so that dark areas don't stay empty.
- [x] We know what Revo Scan changes for each type. Its own log and the commands it sent at the same moment (November and December 2026) agree every time. The values are in [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 4.
- [x] Laser brightness goes out as `0xb08`: 1 to 255 becomes 49 to 1045 in even steps. The slider used `0x48d` before, which Revo Scan keeps at 255 or 200 whatever the brightness.
- [x] We know why dark areas were empty: until now every scan used the Normal settings. In `m4-object-01`, about 4 in 10 image rows show a line only 10 to 40 grey levels above the background, and the line finder needs 40.
- [x] The window has a choice of object type and `scanner record` has `--object`. Tested without the scanner.
- [x] Dark parts of the aluminium profile appear with "Dark / black", and markers are still found. With parallel lines, all four sides of the black profile appear, and all 5,283 frames were tracked (2026-12-23). "Shiny metal" gave weaker lines on it.
- [x] Faint lines count for cross and parallel patterns. On the black profile, lines are only 4 to 36 grey levels above the background, but the image noise is about 0.4. The line finder now needs 6 instead of 40 there, because the calibration confirms every line. This gave 466,165 points on the sides instead of 309.
- [x] We know which brightness suits dark objects in each mode. Our app starts at **255 in every mode**, where Revo Scan uses 193: on the black profile that found more surface with all three patterns (2026-12-23). More gain or exposure did not help clearly. This is one object and one turn each. The numbers are in [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 12.
- [ ] Faint lines also count in single-line mode. It still needs 40, because nothing confirms the line.
- [x] The starting values suit each pattern. Revo Scan has nine sets, one per pattern and object, while ours depend only on the object. Compared on 2026-12-23 on a white bust on the black turntable plate (`recordings/d7-*`). **Ours stay:** with Normal the bust comes out the same, and with Dark ours finds more of the black plate with every pattern. Shiny was not compared, as there was no shiny object. This is one scene and one recording each. The numbers are in [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 12.
- [ ] A mixed scene is handled. With Dark and a single line, the white bust is overexposed: its points are rougher (0.039 mm) than with Revo Scan's weaker values (0.023 mm).
- [ ] The brightness slider visibly changes the laser.

### D-08 🔨 P2: Know the scanner's temperature
As a user, I want to know when the scanner is much colder or warmer than at calibration, so that I can trust precise measurements.
- [x] `scanner temperature` reads the sensors on the real scanner with the laser off. It only asks for values.
- [x] It shows the temperature at calibration, read from the scanner. Revo Scan stores the average of the three internal sensors, without the processor, so we compare that average.
- [x] Recordings save the temperature at the start.
- [ ] The warning limit is based on a measurement. It is 5 °C for now, which is a guess.

### D-09 🔨 P2: Support other scanners
As a developer, I want to add a scanner without touching the rest of the app, so that it can grow with new devices.
- [x] The window, command line, recordings and calculations use general traits. Everything only for the MetroY Ultra is in `crates/device/src/metroy_ultra/`.
- [x] A new model is registered in one list (`MODELS` in `crates/device/src/models.rs`). The steps are in [ADDING_A_SCANNER.md](ADDING_A_SCANNER.md).
- [x] Recordings and turn-scans store the scanner's model. Older ones, without it, still open as MetroY Ultra; an unknown model is refused with a clear message.
- [x] Nothing outside `device` depends on 1600x1200 images or the header. *Tests use a made-up scanner with 640x480 images and no header.*
- [x] Results are unchanged. *On 2026-12-24 the program from before and after gave identical files for two full laser turns, one of them with photos, a turn-scan of 24 stops, tracking, markers and board images.*
- [ ] The MetroY Ultra still works with it: connecting, laser scan, pause, buttons, HD and colour. *Tried on 2026-12-24: connecting, four single-line scans, pauses and all four buttons work. Not tried yet: cross and parallel lines, HD, colour and recording.*
- [ ] A second real scanner is supported.

### D-10 ✅ P1: Change the laser mode during a scan
As a user, I want to change the object type and the laser lines in the middle of a scan, because one object can have different materials.
- [x] "Object" and "Laser" can be changed while scanning and during a pause. Everything stays one scan. *Tested with made-up scanners (2026-12-24).*
- [x] Every frame is calculated with the lines that were on when it was taken. Once a frame with many lines is in the scan, close points are thinned out in the whole scan.
- [x] The camera stays open and nothing new is sent: it is the start sequence again, as for a new scan after another. The laser is off for a moment meanwhile, about 3 seconds in all.
- [x] If the turntable is turning for the scan, it stops, goes back a little and then finishes the turn. *Tested with the simulated turntable (2026-12-24).*
- [x] It works with the real scanner. *The user changed four times in one scan of 2 minutes: normal to dark, cross to single, dark to normal, and single to cross. It gave 553,439 points without an error (2026-12-24).*
- [x] The frames right after a change already show the new pattern. *Judged by the user in the window, not measured.*

**Not tried on the real scanner:** parallel lines and shiny objects, which use the same sequence with other values, and a change while the table turns for the scan. In the user's scan the table was turned by its own button, so it didn't have to stop and go back.

## Epic 3: Video capture

### V-01 ✅ P1: Receive stereo video
As a developer, I want raw frames from the depth camera, so that I can process them.
- [x] We list the formats Windows offers (`scanner formats`). Stereo frames come as "YUY2 1600x1200 at 5 fps", a label only: the bytes are two grey images, and the real rate is higher.
- [x] Frames arrive unmodified, with no colour conversion.
- [x] Layout confirmed on real frames: 1600×2400, 8-bit grey, left image above right.
- [x] **Opening the stereo camera turns on the laser**, before we send any command. Camera commands therefore need `--allow-laser`.

### V-02 🔨 P1: Keep up with full speed
As a user, I want no lost frames, so that my scan has no gaps.
- [x] Sustains about 88 frames/s (about 340 MB/s) for 60 seconds. On 2026-12-23, recording to disk took 88.0 frames/s (338 MB/s) for 60 seconds with none lost by us (`x4-parallel-turn-01`). In an earlier 50-second recording we lost 44 frames during one pause of about a second, probably the disk. The buffer then grew from 0.36 to 2 seconds. The scanner takes about 108 frames/s and skips about 18% itself. Revo Scan receives 88 to 89 too.
- [x] Dropped frames are counted and shown.
- [x] The window shows frames received and used per second, and frames lost during capture, which were not reported before. With `m4-object-01`: 89 received, 89 used, and the 44 frames known to be lost (2026-12-23).
- [ ] The same numbers are read during a scan with the scanner itself.
- [x] Slow processing never blocks capture: a separate thread receives frames and drops them when the queue is full.

### V-03 🔨 P1: Read the frame metadata
As a developer, I want the 100-byte header decoded, so that I know which laser pattern each frame shows.
- [x] Timestamp (`+0x14`) and direction (`+0x12`) match real frames: direction alternates 1, 0, 1, 0 and the clock always rises, in milliseconds. A frame counter at `+0x50` shows skipped frames, after which the same direction can come twice.
- [ ] The meaning of each direction value (0, 1, 2, 4, 15) is documented for each mode. Start-up state and cross mode: 0 and 1 are the two diagonal directions of the cross pattern. Single-line mode: always 2. Parallel mode: always 4 (all 6,077 frames, 2026-12-23). The value 15 has not been seen.
- [x] The header does not report movement (compared still and moving recordings on 2026-12-21): direction only names the pattern, and no other value follows the motion. `+0x04` to `+0x07` hold random-looking values of unknown meaning. Revo Scan's gyroscope requests time out on this scanner, so tracking must use the images.

### V-04 🔨 P1: Save a test image
As a developer, I want left and right images as PNG files, so that I can check them by eye.
- [ ] One command saves a pair, plus its metadata (`scanner grab`). Images checked on real frames; the metadata file is new and untested.

### V-05 ⬜ P2: Automatic exposure
As a user, I want laser brightness to adjust itself, so that lines are neither too dark nor saturated.
- [ ] Uses measured line brightness, and can be turned off.
- [ ] Handles the first single-line recording's problem: with the start-up brightness, the line on a pale statue is saturated (255) and looks too wide.

## Epic 4: Recording and replay

### P-01 ✅ P1: Record a session
As a developer, I want to save raw frames, so that I can develop without the scanner.
- [x] Saves frames, metadata, settings and calibration together (`scanner record`).
- [x] Shows disk use. Raw video is about 20 GB per minute, so recording stops safely before the disk is full (10 GB always stays free).
- [x] Default folder is outside OneDrive, and OneDrive folders are refused.

### P-02 ✅ P1: Replay a session
As a developer, I want a recording to behave like a live scanner, so that the same code handles both.
- [x] Capture and replay share one interface (`FrameSource`).
- [x] Replay runs at real speed, at full speed or frame by frame.
- [x] A real recording replays without using the scanner (886 frames, 3.4 GB).

### P-03 ⬜ P1: Reference recordings
As a developer, I want a small set of standard recordings, so that I can detect when a change makes results worse.
- [ ] Includes a flat surface, an object of known size and a marker board.
- [ ] Starts from the images Revo Scan's calibration left on this PC (see below).
- [ ] Short extracts are small enough for automatic tests.

**Sample images already on this PC:** the board images of Revo Scan's calibration ([METROY_ULTRA.md](devices/METROY_ULTRA.md), section 10). They are private: keep them out of Git. A new calibration may overwrite them, so copy them before relying on them.

## Epic 5: Calibration

### C-01 ✅ P1: Load the stereo calibration
As a developer, I want `camparam.yaml` parsed, so that I can turn pixels into millimetres.
- [x] Reads both cameras, distortion, rotation and translation.
- [x] Values read from the scanner match the copy Revo Scan saved.
- [x] A calibration whose serial doesn't match the scanner is rejected.

### C-02 ✅ P1: Rectify the images
As a developer, I want matching points to lie on the same row, so that matching is simple.
- [x] Results agree with an independent program on the same inputs. OpenCV doesn't load on this PC, so instead we compared with the 16,496 points Revo Scan made from the same board images: median difference 0.02 mm with no fitting, after a constant half-pixel difference in how pixels are counted.
- [x] Row error on real matched points is measured and reported (`scanner dots`): typically 0.07 to 0.14 pixels, with no average offset.

### C-03 ✅ P1: Triangulate a point
As a developer, I want a matched pair turned into X, Y, Z in millimetres.
- [x] Synthetic points are recovered correctly in tests (within 0.000001 mm).

### C-04 ⬜ P2: Check accuracy
As a user, I want to test accuracy with a known object, so that I can trust my measurements.
- [ ] Reports the error in millimetres and warns when it is too high.

## Epic 6: Single-line 3D

Single-line comes first because one line has no matching ambiguity and needs only the stereo calibration.

### L-01 ✅ P1: Find the laser line
As a developer, I want the line centre at sub-pixel precision, so that depth is accurate.
- [x] Works along the full line at any angle, except lines nearly parallel to the image rows. Those cannot give depth with cameras side by side.
- [x] On synthetic lines the error is at most 0.05 px, or 0.1 px when the line is saturated: white clipping destroys part of its shape, and none of the methods we compared did better than about 0.07. (At 300 mm, 1 px of error is about 0.4 mm of depth.)

### L-02 ✅ P1: Reject false lines
As a user, I want reflections and background light ignored, so that my scan has no stray points.
- [x] Too-wide, too-weak and too-short detections are filtered. Saturated ones are marked but kept, because the whole line on a pale object can be saturated.
- [x] With board images of the same line, points away from the laser's flat sheet of light are removed. On the statue this removed the stray points, but not the mirror image in the shiny table: it lies in the same sheet, so it looks like real points below the table. Use a matt surface, or remove everything below the table (U-07).

### L-03 ✅ P1: Match left and right
As a developer, I want each left point paired with its right point.
- [x] Matches along the rectified row, within the working depth range.
- [x] Ambiguous matches are dropped, not guessed, unless the laser sheet leaves only one. This covers extra lines in either image: until a fix on 2026-12-21, a reflection seen only by the left camera gave false points.

### L-04 ✅ P1: Create a 3D profile
As a user, I want each frame to give a line of 3D points.
- [x] A flat surface gives a straight profile; the deviation is reported (`scanner board`). Over 19 board positions, 21,757 points lie on one flat sheet: typically within 0.017 mm, at most 0.144 mm.

### L-05 🔨 P1: Validate the size
As a user, I want a known object measured correctly, so that we know the method works.
- [ ] Measured size is compared with a caliper measurement and with Revo Scan. Scale matches Revo Scan's points within 0.003%; the caliper check matters because both use the same calibration.
  First try on 2026-12-21, a cardboard box about 19 cm away (`recordings/m3-box-01`): height 90.5 to 90.6 mm against 91.1 with calipers, width 119.5 to 120.2 mm against 120.8. **Not passed:** we read 0.5 to 1.3 mm too small. It could be the box's rounded edges or a real scale error of about 0.6%; this test can't tell. The box was also nearer than 200 mm, and its top was cut off in the left image, so sizes came from its edges in a one-off script.
- [ ] Repeat with something that has no edges to judge: distances between the dots on the calibration board, measured by the user. We measure a spacing of 20.000 mm in every position (varies by 0.002). That only shows we agree with the calibration, which assumes a spacing, so the real board must be measured: 8 spaces should be 160.0 mm.
- [ ] Same check with 50 markers the user put on the box (`scanner markers`): we measure 10.989 mm across and 11.013 mm down, so 98.90 mm over 9 spaces and 44.05 mm over 4. Waiting for the caliper measurements.
- [ ] Same check with the aluminium profile in `recordings/m4-object-01`: we measure about 49.3 mm long, and 19.75 mm high from the markers, or about 19.87 mm from the plate.
  With calipers (2026-12-23): 49.67 mm long, 19.77 mm wide and 19.86 mm high. The height is not compared, because the profile stands on the plate and points near the plate are removed. In a new live scan, `scans/scan.ply`, we measure 49.25 to 49.4 mm long and 19.74 mm wide. The width, between two flat faces, is only 0.03 mm short. A scale error of 0.6%, as the box suggested, would make it 0.12 mm short, so that is unlikely. **Still open:** the length is about 0.3 to 0.4 mm short. The sawn ends are rough and may not be square, and calipers touch their highest points. The calibration board is still the best check of the scale.
- [ ] The accuracy target is agreed here, from real data.
  The datasheet, as quoted by the user, gives a volumetric accuracy of 0.015 + 0.04 mm x L, with L in metres: about 0.016 mm for a 20 mm part and 0.035 mm for 500 mm. We aim for that, but have not reached or tested it. Widths of the 20 mm profile are 0.02 to 0.10 mm below the caliper value (2026-12-23), with the scanner about 8 °C colder than at calibration. A real test needs a warm scanner and a reference part known to a few microns, because calipers are not precise enough.

### L-06 🔨 P1: Export raw points
As a user, I want points saved as PLY, so that I can view them in other tools.
- [ ] The file opens correctly in a standard viewer (`scanner points <recording> --save file.ply`). It opens in our own app; another program has not been tried.

## Epic 7: Cross and parallel lines

### X-01 ✅ P1: Decode `metroExtra.bin`
As a developer, I want the laser-plane calibration, so that I can tell many lines apart.
- [x] The file layout is documented, in `crates/calibration/src/laser_lines.rs` (2026-12-23). It holds 17 lines for each cross direction, 15 parallel lines and the single line. For each line, a curve gives the place in the right image from the place in the left one. No fallback was needed.
- [x] Predicted lines match lines seen in a recording. On `m2-cross-01`, the block with the frame's direction number (0 or 1) gives about 1,600 to 1,800 points per frame, and the other blocks give none.

### X-02 🔨 P1: Identify each line
As a developer, I want to know which laser line each point belongs to, so that left and right are matched correctly. *Needs X-01.*
- [x] Wrong-match rate is measured on flat boards: 1 of about 966,000 points is more than 1 mm off without an explanation, over 57 images of the cross and parallel patterns. Another 0.3 to 0.9% lie about 5 mm behind the board. They are not counted as wrong, because they are a real surface: they form their own flat plane, parallel to the board, always behind it and near its edges, in all three patterns. One parallel image (`imgD2`, number 15) gives only 24 points. 90 to 95% of line points find a partner, and points are typically within 0.04 mm of flat.
- [x] The lower limit for faint lines (D-07) adds few wrong matches: on the same boards, 7 of about 980,000 points instead of 0, counted by a slightly different script than above.
- [ ] The same is measured on an object with edges and small parts, where pieces of line are short. On the black profile, points beside it were mostly the background, whose lines got the name of a nearer line. Now lines out of range are named too before they are left out, and at least a quarter of a piece must fit its line. This lowered such points from 5.4% to 0.2% for cross lines and to under 0.01% for parallel lines. On the boards, 7 of about 965,000 points are still wrong.

### X-03 🔨 P1: Scan with cross lines
As a user, I want cross-line mode, so that I can scan faster. *Needs X-02.*
- [x] Both line directions are separated and reconstructed, about 11 ms per frame on one core (`scanner points recordings/m2-cross-01`). The shape of the statue shows in both, with no stray points seen.
- [x] The window and `scanner scan` use them. Points closer than 0.1 mm are kept once, and at most 4,000 per frame, because many lines can give over a million points per second.
- [x] A scan with cross lines works on the scanner. `scans/scan-3.ply` (2026-12-23, dark object setting, about 2 minutes): position known in 10,275 of 11,465 frames, 7 frames skipped because the computer was too slow. Before markers under a line were used (T-01), it was 1,841 of 5,318.
- [x] Results agree with single-line mode on the same object: typically 0.05 mm apart, 95% within 0.15 mm. Width 19.71 mm, against 19.74 mm with a single line and 19.77 mm by caliper. Length 49.21 and 49.18 mm, against 49.67 mm by caliper. It covers 96% of the single-line surface, and more of the grooves and the hole. About 0.5% of the points float above the object.
- [x] Turntable scans of the black profile work, with every frame tracked: `scans/profile-cross-02.ply`, and `profile-single-02.ply` for comparison (2026-12-23). The sides are 19.75 and 19.68 mm apart, against 19.77 mm by caliper. Cross lines reach deepest into the T-slots; a single line has the least scatter (0.035 mm against 0.049 mm).
- [x] The computer keeps up. Faint lines made each frame take about 100 ms on one core, and the window skipped 516 of the first 3,430 frames. Finding and matching lines is now faster with identical results: 52 ms, and no frame was skipped in 39 seconds.
- [ ] Stopping and starting again is safe. On 2026-12-23 at 09:35:28 the computer's Intel USB controller stopped answering and Windows reset it (USBXHCI event 50), which cut off every USB device for some seconds. The user saw it on stopping and starting again. Cause not proven. It happened again on 2026-12-24 at 11:18:38 (event 50), 15 seconds after the camera was opened again and 44 seconds after it had closed, so a rest of 3 seconds does not prevent it. An external drive was cut off too. Pauses now keep the camera open, and so does the time between scans (U-09), which avoids opening it again. Since then the app waits until 3 seconds after the camera closed before it uses the scanner again, and keeps a log in `logs/scanner.log`. Later the same day the camera reopened twice without problems, 194 and 7 seconds after it closed. A quick Continue, 0.2 seconds after the camera closed, made the app wait and worked too, but took 5.7 seconds.

### X-04 ✅ P2: Scan with parallel lines
As a user, I want parallel-line mode for fine detail. *Needs X-02.*
- [x] Works on Revo Scan's board images.
- [x] Uses `0x3001 11`. Confirmed on the scanner on 2026-12-23: near-vertical parallel lines in both cameras. Revo Scan sends the same command, with nothing special around it.
- [x] A turntable scan works. In `recordings/x4-parallel-turn-01` (black 20 x 20 profile standing up, dark object setting, 1.4 turns), the T-slots are visible and the sides are 19.75 and 19.68 mm apart, against 19.77 mm by caliper. Saved as `scans/profile-parallel-01.ply`, and with brightness 255 as `profile-parallel-02.ply`.
- [x] The computer keeps up: played at its original speed in the window, no frame was skipped in the first 45 seconds.

Not tried yet: parallel lines with the scanner started from the window instead of the command line.

## Epic 8: Markers, tracking and turntable

Both ways of scanning share the same tracking code. With markers fixed to the turntable plate, a turning table looks to the software like a scanner moving around the object, so any turntable works and no motor control is needed at first.

### T-01 ✅ P1: Detect markers
As a user, I want reflective dots found automatically.
- [x] Ellipse centres are found at sub-pixel precision in both images: within 0.05 px on synthetic images. Markers with a laser line on them are measured by fitting an ellipse to the visible part of the edge (2026-12-23). On `m4-table-turn-01` they lie typically 0.027 mm from their usual place, 95% within 0.074 mm, which is as good as clean markers (0.029 and 0.092 mm). A line that hides too much of the edge still makes the app leave a marker out.
- [x] Lines that only touch a marker, or pass close beside it, no longer shift its centre. Before, some of those were taken for clean markers. On `m4-object-01` the position is now unknown in 17 of 4,391 frames instead of 98.
- [x] We confirm which frames show markers clearly: normal single-line frames do, about 33 cm away (`recordings/m3-markers-01`). Cross and parallel modes do too, about 26 cm away: every frame of the turntable scans was tracked (2026-12-23).

### T-02 🔨 P1: Locate markers in 3D
As a developer, I want each marker's 3D centre and direction.
- [x] Distance between two fixed markers is stable across frames: two markers on the test box stay 44.052 mm apart, varying by 0.002 mm over 174 frames.
- [x] Wrong matches are rejected by marker size. Matching a marker with its neighbour changes its apparent size by their spacing divided by the distance between the cameras (8.6% for 11 mm), at any depth. On the test box, all 45 usable markers match over the full 150 to 600 mm range and measure 6.05 mm across (6 mm assumed); before, two wrong matchings gave neat grids too. Markers closer than about 10 mm centre to centre can still be confused.
- [ ] Each marker's direction is measured, if tracking turns out to need it.

### T-03 🔨 P1: Track position from markers
As a user, I want the app to know how the scanner and object move relative to each other, so that all sides line up.
- [x] Position is calculated from well-spread markers (`find_pose`). It needs four near the last known position, because three can fit a wrong place by chance. After a loss it needs five (T-05).
- [x] Wrong matches are rejected, and so are layouts that fit in more than one place, such as even rows. Tested on synthetic plates with noise, hidden markers and reflections.
- [x] It works on a real recording with markers placed **at random** (`scanner track`). On `recordings/m4-table-still-01` it tracks all 179 frames, with markers typically within 0.017 mm of the map, and follows the scanner drifting by about 4 mm and 1.5 degrees. On `recordings/m4-table-turn-01` it tracks all 1,776 frames over 173 degrees of table turn.
- [ ] Laser and marker data taken at different moments are time-aligned.

### T-04 🔨 P1: Build the marker map
As a user, I want new markers added as I move.
- [x] A new marker enters the map after five sightings in the same place, so brief reflections stay out. Tested on a synthetic full turn. Every later sighting improves its average position.
- [ ] Returning to the start position gives a measured drift.

### T-05 🔨 P2: Recover lost tracking
As a user, I want scanning to resume when I return to a known area.
- [x] No points are added while tracking is lost. Tested on a recording put together from two real ones: `m4-object-01`, then 5 seconds of `m2-single-01` (a statue without markers), then `m4-object-01` again. Of 1,140 frames, exactly the 700 of `m4-object-01` were used, and tracking came back by itself (2026-12-23).
- [x] Unknown markers are not mistaken for known ones. Until 2026-12-23, four markers were always enough. In simulated views of unknown markers, with 40 markers in the map, up to 3 in 1,000 fitted a wrong place by chance, or one every few seconds at 88 frames per second. With 60 in the map it was up to 16 in 1,000. Five or more never fitted by chance in 60,000 views. Now a match of only four must lie within 10 mm of the last known position. `m4-object-01` still gives the same file, byte for byte.
- [ ] It is tried with the scanner itself, including a fast movement with few markers in view.

### T-06 ⬜ P2: Refine all positions
As a user, I want the full scan optimised at the end, so that errors don't build up.
- [ ] Find the cause of a smooth error that depends on where a marker is in view. On `recordings/m4-table-turn-01`, markers miss the averaged map by 0.046 mm; a simple correction by position would leave 0.022 mm. The likely cause is that the calibration has shifted slightly since it was made; the board test (L-05) can check this.
- [ ] Drift is lower than before optimisation on reference recordings.

### T-07 🔨 P1: Scan on a turntable with markers
As a user, I want to place an object on a marked plate and turn it, so that I can scan all around with the scanner fixed.
- [ ] Works with any turntable, turned by motor or by hand.
- [x] All frames are joined into one cloud (`scanner scan`). On `recordings/m4-table-turn-01`, 1,776 frames give 536,333 points in 7 s, from a 20-second recording. The laser and the markers agree on the plate's height within 0.05 mm, and 95% of plate points are within 0.2 mm of flat.
- [x] Points from the plate and background are removed. On the empty table, 13 of 536,333 points are left. Markers are erased before finding the laser line, because they were mistaken for pieces of it and gave 7,000 false points.
- [x] It works with an object on the plate. `recordings/m4-object-01` shows a piece of aluminium profile, scanned while the table turned and the scanner moved by hand: 203,848 points, 98% of frames tracked.
- [ ] Views from different sides agree. In that recording, views from above agree on the top face within about 0.1 mm, but steep side views read the plate about 0.15 mm higher than views from above do. See the smooth error in T-06.
- [ ] After a full turn, the start and end line up; the gap is reported. They do line up in `x4-parallel-turn-01`: the same surfaces are typically 0.065 mm apart after one turn, against 0.045 mm within the first 3 seconds. This was measured with a one-off script; the app doesn't report it yet.

### T-08 ⬜ P2: Find the rotation axis
As a user, I want the turntable's axis measured, so that its angle can be used for alignment.
- [ ] The axis is calculated from marker positions during one turn.
- [ ] The app detects when the scanner has moved and asks to measure again.
- [ ] A known angle fills in when too few markers are visible.

### T-09 ⬜ P2: Combine several positions
As a user, I want to flip the object or change the scanner angle, so that I can capture the top and bottom.
- [ ] Separate scans are aligned using shared markers or shared shape. *Split into the stories of [epic 13](#epic-13-several-positions).*

### T-10 🔨 P3: Control the turntable
As a user, I want the app to turn the table and stop it after a full turn. The turntable is Revopoint's dual-axis one (`REVO_DUAL_AXIS_TABLE`, Bluetooth). Its protocol is in [revoturntable](https://github.com/ucero0/revoturntable), `spec/protocol.yaml`.
- [x] The app finds it, connects, and reads its version and position. Tested on the real one on 2026-12-23, from the command line and in the window; connecting takes 4 to 8 s.
- [x] A table that is already turning when the app connects is noticed, and can be stopped. It happened in the first test: the table was turning by itself, 42 s per turn. The real one stopped at once and reported its angle.
- [x] Turning and tilting work on the real one from the command line (2026-12-23, empty plate). Turns of 10° and −10° at 60 s per turn took 1.7 s each and ended within 0.01° of their targets, by the table's own report. A tilt to 5° ended at 4.7°, and level at 0.7°.
- [x] Start, stop, speed and angle work from the buttons in the window. The user tested them on the real table on 2026-12-23, and saw Stop turntable stop it at once.
- [x] The direction is known: positive angles turn the table clockwise, seen from above. Watched by the user on 2026-12-23.
- [x] The checkbox "Use turntable" next to the scan buttons decides whether Start, Pause, Resume and Stop count for the table too. It is off by default. Ticking it connects the table without moving it (tried with the real table on 2026-12-23).
- [x] A scan with the scanner turns the table once and then stops it. The table waits until the scanner knows its position, stops during a pause and then does the rest of the turn. *Tried twice on the real ones on 2026-12-23, each time with one pause; every frame was tracked. In the first scan 1.5 degrees were missing at the pause, because the table rolls on for 0.25 s after the laser goes off. Now it goes back a little before the rest: in the second scan no step without a frame was larger than 0.15 degrees.*
- [ ] After a full turn the scan is paused instead of ended, so that another turn can complete it: with a tilted table, another object type or another method, laser or HD. Resume begins the next turn, and Stop joins everything into one scan. *Asked for by the user and built on 2026-12-24. Tested without the scanner: a second turn after a pause with simulated devices, and joining with recordings. Two turns in HD (`h3-turn-full-1` and `-2`) placed all 48 stops, the worst within 0.084 mm. A laser scan and a turn in HD of the same black profile (`h3-black-laser`, `h3-black-hd`) shared all 30 markers; laser points are typically 0.10 mm from the nearest HD point, whose own spacing is 0.15 mm. Not yet tried on the scanner, nor with a tilted table. Going from HD to the laser in one scan is the change after which USB has failed before, see D-06; if the laser is lost, the scan is paused again and keeps its parts.*
- [x] The table stops when the app closes. Tested by the user on the real table on 2026-12-23; afterwards it stood still.

The app never uses the turntable's continuous mode, because the table would go on turning if the connection broke.

## Epic 9: App interface

### U-01 🔨 P1: Main window
As a user, I want to see scanner status and start, pause and stop.
- [x] Start, Pause, Resume, Stop and Save work with a recording. Tried in the real window on 2026-12-21.
- [x] Saving never replaces a file, and a scan from the scanner is only discarded after a second press.
- [x] One press on Start turns the laser on. A warning that needed a second press was removed on 2026-12-24, as the user asked. While the laser is on, the window shows "LASER ON".
- [x] Start, Pause, Resume, Stop and Save run on the scanner, with 1,158 frames tracked and none skipped (2026-12-21). First frames came 3.3 s after Start, and the final cloud was ready 0.9 s after Stop. Pause closes the camera, because that is the known way to turn the laser off.
- [x] The laser is seen to go off at Pause and at Stop. Watched by the user on 2026-12-21; the camera had closed 0.8 s after each press, and the "LASER ON" sign stayed until then.
- [x] Parts scanned before and after a pause line up. The same surface differs by typically 0.028 mm (95% within 0.11 mm) across the pause, and by 0.026 to 0.030 mm within one part (`live-02`, 2026-12-23, scanner 12 °C colder than at calibration).
- [ ] The window shows whether the scanner is connected, and its temperature.

### U-02 🔨 P1: Camera preview
As a user, I want left and right live images with detected lines and markers drawn on top.
- [x] Both images appear under the 3D view during a scan, up to 15 times a second, with laser lines in blue and markers outlined in green. Tried in the real window with `m4-object-01` (2026-12-23).
- [x] It changes nothing in the scan: that recording was played with no frame skipped, and `scanner scan` still gives the same file, byte for byte.
- [x] After a scan, the last images stay and are labelled as such.
- [ ] Find out what gives 20 to 30 tiny false markers together at the bottom of the right image, around frame 2,160 of `m4-object-01`. The finished scan still has its usual 30 markers.
- [ ] The "Camera Images" switch and resizing are tried in the real window.
- [x] It is tried with the scanner itself: a turn of the black profile at about 88 frames per second, all of them used (2026-12-23).

### U-03 🔨 P1: Live 3D view
As a user, I want points to appear as I scan, and to rotate, pan and zoom.
- [x] A finished scan can be turned, moved and zoomed. Automatic tests check that it follows the mouse the right way round.
- [x] The graphics card has room to spare: 200,000 points could be drawn about 2,500 times a second and 5 million over 300 times (RTX 2070 SUPER, 2026-12-21). The screen's own rate is the limit, which was 30 Hz on the 4K screen.
- [x] Points appear while a recording plays at its original speed. `m4-object-01` (50 s, 4,391 frames): no frame skipped, points ready for drawing typically 17 ms after their frame (95% within 29 ms), about one of eight processor cores busy, and the final cloud is byte for byte the one from `scanner scan` (2026-12-21).
- [x] Points appear while the scanner itself is running (2026-12-21).
- [x] A running scan has the same light and shade as a saved one, and the same switch for it. New points face the scanner until the direction of the surface is known, typically within a second. *Asked for by the user on 2026-12-26. It uses one core and rests most of the time. Playing the first 20 s of `a6-bust-face-laser` in the real window used every frame received, as before (558,000 points).*
- [x] The shade is seen in a scan with the scanner, which used 90 of 90 frames per second (2026-12-26).
- [x] The shade is seen in a turn in HD, together with the colours of the photos. Its stops get theirs before they appear. *12 stops with the scanner (2026-12-26).*
- [x] Markers are drawn too, as flat discs on the plate: green when the scanner sees them now, gray otherwise, with both counts and a "Markers" switch. Tried with `m4-object-01`, including the switch, Pause and Stop (2026-12-23).
- [x] Markers are tried with the scanner itself: 5 to 18 in view while tracking, 24 found in total (2026-12-23).
- [x] Tracking comes back by itself. In that test the user moved the scanner and no marker was in view for about 12 s; what was scanned afterwards lines up.
- [ ] Display stays smooth and never slows capture. (Reading has its own thread: frames that don't fit in the queue are skipped, counted and shown. None were skipped in 48 s with the scanner; a long scan is still to be tried.)
- [x] The display settings have their own tab: view, markers, camera images, grid and theme. They never change a scan.
- [x] The origin shows as in SolidCraft: a dot at zero with the x, y and z axes in red, green and blue, as large on screen from any distance. Unlike there, points don't hide it, because zero is mostly under or inside the part. *Seen in the real window with a saved scan and a copy of a project (2026-12-23).*
- [x] The "Origin" switch in the View tab and the eyes of the origin and of the "Bodies" folder are tried in the real window (2026-12-23).
- [ ] The "Origin" switch in Preferences is tried in the real window.
- [x] The window shows only settings that make a difference: laser settings for the scanner, the distance filter for the scanner and recordings, and neither for a saved scan.

### U-04 🔨 P1: Distance guide
As a user, I want to see if I'm too close or too far, and to choose which distances are kept, because the error grows with the square of the distance.
- [x] A gauge shows the distance during a scan: red under 200 mm, green to 300, yellow to 400, red beyond. 200 to 400 mm is Revopoint's working distance. Only the object counts: laser points inside the marker area and more than 1 mm above the plate.
- [x] The gauge is small and upright beside the Browser, with far above, so that it doesn't cover the object. *Asked for by the user on 2026-12-24.*
- [x] The number above the gauge says by its colour whether the object is being scanned well. Green: good distance. Yellow: less precise, or the laser is not on the object. Red: too close, too far, left out by the filter, or position unknown. When the laser leaves the object, the distance comes from what was scanned so far. *The words and the background were removed at the user's wish on 2026-12-24.*
- [x] Two sliders choose which laser points are kept, from 150 to 600 mm, starting at 200 to 400. Changes during a scan count for new points. Markers always count, so tracking goes on. The app says when more than 5% of the object's points are left out. Nothing new is sent to the scanner.
- [ ] The gauge and the sliders are tried with the scanner itself. The gauge, then still with words, showed a good distance on the black profile (264 to 274 mm), and that the laser was not on the object in a turn that found nearly nothing (2026-12-23). The other states and moving the sliders are open.
- [ ] The green limit is confirmed. In `m4-object-01`, points scatter about 0.04 mm around a smooth surface at 250 to 300 mm, and 0.07 to 0.08 mm at 325 to 375 mm. Results under 250 mm are mixed.
- [ ] The distance is compared with a ruler. It is measured from the cameras, not from the front of the scanner.
- [x] Saved scans keep the distance of every point to the cameras.
- [ ] Find out why the scatter differs between passes from similar distances. The dark surface or the angle may matter more than the distance.

### U-05 🔨 P1: Tracking warning
As a user, I want a clear signal when tracking is lost.
- [x] A large red sign and a red frame around the 3D view appear when the position has been unknown for 22 frames in a row (a quarter of a second). They go away once it is known again. Tried in the real window with the recording described in T-05 (2026-12-23).
- [x] The sign says what to do, and how many markers are in view and needed: four to start, five after a loss.
- [x] Short gaps give no warning. The longest in `m4-object-01` is 14 frames.
- [ ] It is tried with the scanner itself, and can be noticed while looking at the object.

### U-06 🔨 P2: Save and open projects
As a user, I want to continue my work later.
- [ ] A crash loses at most the last few seconds of scanning.
- [ ] A project screen lists saved scans with name, date and preview image, and opens one with a click.
- [ ] The list appears without waiting for previews, and loading never freezes the window. (So far: the window lists the files in `scans` and loads them in the background; the Open card lists them and the parts in `projects` by name. There are no previews yet.)
- [ ] Projects and recordings can be dropped onto the window from Arke or File Explorer. (PLY files and recordings: built, dropping not tried yet.)
- [ ] The Windows file window is only a backup, never needed for everyday use.

### U-07 ⬜ P2: Edit points
As a user, I want to select and delete unwanted points, with undo.

### U-08 ⬜ P2: Choose files with Arke
As a user, I want to pick files in Arke, because the Windows file window is too slow.
- [ ] "Browse in Arke" opens Arke at the right folder.
- [ ] Back in our app, the file selected in Arke is shown and loads after I confirm it.
- [ ] A search shows matching scans from the whole PC. It explains what to do if Arke is closed or its PC search is off.
- [ ] A slow or missing reply never freezes our app.
- [ ] Without Arke, everything else still works and the Windows file window is offered.
- [ ] Tested with the installed version (0.14.1 when this was written).

### U-09 ✅ P1: Use the scanner's own buttons
As a user, I want to control the app with the play, M, + and − buttons on the scanner, so that I can scan without touching the PC.
- [x] Simulated buttons in the window send the same presses through the same queue as the real ones (`Remote` in `crates/app/src/buttons.rs`).
- [x] Play starts, pauses and continues. M chooses what + and − change: zoom or laser brightness. Revo Scan describes the same choices for M; it can also switch laser lines, which needs X-03 first.
- [x] We find out how the scanner reports its buttons. *Every video frame carries the last button in its header ([METROY_ULTRA.md](devices/METROY_ULTRA.md), section 11). Read from Revo Scan's code and confirmed on 2026-12-24 with a recording: all nine presses of the four buttons were in it. Its library also looks for a second USB data channel (HID), but this scanner has only one.*
- [x] The real buttons send their presses to the queue. *In the window on 2026-12-24, all four buttons arrived during a scan and during pauses, and Play paused and continued it three times with the camera open. The user confirmed that they work. `crates/device/src/metroy_ultra/buttons.rs` is also tested with recorded presses.*
- [x] Play on the scanner starts a scan. *After New Scan and between scans the camera stays open with the laser off (`crates/scanning/src/standby.rs`). Tried on the scanner on 2026-12-24 from 12:02 to 12:05: Play started three scans in a row with the camera open all the time, the first one 2 seconds after New Scan. The user confirmed it. If the last scan is not saved, the first press only shows the question about it, and the second press discards it and starts. That happened before the second and third scan.*
- The buttons only work while the camera is open. New Scan opens it, which lights the laser for a moment until it is switched off. If the pictures show that it stays on, the camera closes, and Start in the window still works. Start needs one press only; the user asked on 2026-12-24 to remove the question about the laser.

### U-10 ✅ P2: SolidCraft's look
As a user, I want the app to look and work like SolidCraft, so that a later move there is easy. *The app stays a program of its own.*
- [x] The window uses SolidCraft's own interface kit, colours and typeface, dark and light, with our own icons, because theirs may only be used in SolidCraft. *Tried in the real window with a saved scan, a project and a recording (2026-12-23).*
- [x] It is laid out the same: title bar, ribbon with tabs, Browser tree over the 3D view, compass, tool bar at the bottom and cards on the right.
- [x] The Browser holds the open scan, the part with its merged body and scans, and all saved scans, recordings and projects. Each cloud has an eye, a point count and a menu, and a double click edits it. *Changed by J-05: files are only in the Open card, and the point count is in the Edit card.*
- [x] A scan and a part are built like a part there: an Origin folder with the point, axes and planes and a Bodies folder, with eyes as there. *Changed by J-05: point clouds are in a folder of their own, as in SolidCraft. Seen in the real window (2026-12-23). The planes are hidden at first, because they would tint the points.*
- [x] Point clouds look the same: round dots with a fixed size in pixels, coloured by the file, one colour, height, X or Y, with SolidCraft's colour ramp. The automatic range leaves out the lowest and highest 2%. Filters hide points outside a range, and hidden points can't be clicked. *The numbers are checked by tests.*
- [x] "LASER ON", Pause, Stop and "Stop Turntable" have a strip above everything else, because another ribbon tab would hide the buttons.
- [x] Playing `a6-bust-face-laser` still used all 88 frames per second.
- [x] A laser turn works with the scanner and the turntable. *Black aluminium profile, "Dark / Black", parallel lines, 30 s (`scan-11`, 2026-12-23): 427,380 points, the position known in all 2,649 frames. "LASER ON", Pause, Stop and "Stop Turntable" showed during the turn; it ended by itself and the camera closed. With "Normal", a turn before it found only 3,352 points.*
- [x] "Stop Turntable" and closing the window work during a real scan (2026-12-23). *"Stop Turntable" stops the table and pauses the scan with the laser off, and Resume scans on. In the first try the scan ended instead: the table told the end of its turn before it answered the stop command, so the turn counted as complete. A test now covers that order. Closing stops the scan, the laser and the table and asks about the unsaved scan; a second press closes the app, and the table stood still afterwards. Now a dialog asks instead (U-15).*

*Different from SolidCraft on purpose:* the surface is shaded, because fine details are hard to see without it (a switch turns it off), and the clean cloud starts with dots of 4 pixels instead of 2, because it has fewer points.

### U-11 ✅ P2: SolidCraft's mouse controls
As a user, I want the same mouse controls as in SolidCraft.
- [x] Four of its presets can be chosen: Fusion (the standard, as there), SolidWorks, Onshape and Blender. Ctrl and the left button always orbit. *Tests check the direction of each movement.*
- [x] The wheel zooms at the pointer, and what is under it stays there.
- [x] The compass turns the view, looks along an axis, and at a second click from the other side. The bar at the bottom has orbit, pan, zoom, fit and home.
- [x] The preset, theme and grid are remembered, in `logs/window.toml`.
- [x] The controls work with a real mouse. *Tried by the user on 2026-12-23.*

### U-12 🔨 P1: Follow the scanner's view
As a user, I want the 3D view to show the scan from where the scanner is, so that I see what it sees while I scan. *Asked for by the user on 2026-12-24, as the next story after pausing between turns (T-10).*
- [x] While scanning, the 3D view looks from the place and in the direction of the scanner, and moves along with it. This works with laser scans and with turns in HD. *Built on 2026-12-24. The place is halfway between the two cameras, looking straight ahead. Tried in the window with recordings: in `h3-turn-full-1` the bust and the markers are where the colour photo shows them, and `x4-cross-turn-01` turns as in its camera images.*
- [x] Zooming, shifting or turning the view moves it beside the scanner, and it goes on following from there, like a second camera mounted on the scanner. *Changed at the user's wish on 2026-12-24; before, this switched it off. Tried in the window with `x4-cross-turn-01` and simulated mouse input: a turn, a shift and a zoom stayed while the table turned on.*
- [ ] Fit or a double click goes back to exactly what the scanner sees. So does a new scan. Choosing a side, such as Top or Home, leaves the scanner. *Built and covered by tests, not yet tried by hand.*
- [ ] A button switches it on and off with one click, and shows which it is. *It is "Follow Scanner" in the bar below the 3D view, on when the app starts. Not yet clicked by hand.*
- [x] The view moves smoothly, and stays where it is while the scanner's position is unknown. When the scan is finished, it shows the whole object upright. *Tested without the scanner.*
- [ ] It is tried with the scanner itself.

### U-13 🔨 P2: Start with the last settings
As a user, I want the app to start with the scan settings of the last time, so that I don't choose them again. *Asked for by the user on 2026-12-24. It is a text file and not a database, because it is about ten values that are read once; a searchable history of scans would be a reason for one.*
- [x] Object, method, both brightnesses, distance filter, stops per turn, "Use Turntable" (now "Use Table") and the time per turn are kept in `logs/scan.toml`. *Tested without the scanner.*
- [x] The file is replaced as a whole, so that a crash leaves a complete one. The same now goes for `logs/window.toml`.
- [x] A damaged file, or one of a newer version, gives the usual settings, and impossible values are corrected or left out. Brightness and distances only come back for the same scanner model.
- [x] The turntable connects at the start if it was in use. Nothing moves and no light goes on. *Tested with the simulated turntable.*
- [x] HD Turn needs a connected turntable, so the app starts with the last laser method and changes to HD Turn once it is connected. A laser scan or another method before that cancels it. *Seen in the log of the real app on 2026-12-24: it changed 4 seconds after the start, when the real turntable had connected. No test covers the change itself.*
- [ ] Settings changed by hand in the window are there at the next start. *Starting with a prepared file, a damaged one and none was tried with the real app and turntable on 2026-12-24; saving from the window was not.*

### U-14 🔨 P2: One toolbar for scans and point clouds
As a user, I want every scan and point cloud tool on one toolbar that works like SolidCraft's, so that it can become part of SolidCraft later. *Asked for by the user on 2026-12-26: scanning and point clouds belong on the same tab.*
- [x] The Scan tab has everything: Prepare, Capture, Turntable, Part, Point Cloud, Align, Combine and Show. The former Part tab is gone, and View stays for the picture.
- [x] What was only in the Browser, the History or inside a card is there too: Open, Edit Cloud, Show Only This, Take Out of the Part, Delete Merge, Align by 3 Points, Stop Table, Connect and Disconnect. *Rare ones, and the simulated scanner buttons, are only in the menu below their group, which lists all its tools.*
- [x] Resting the mouse on a tool says what it does, and why it is grey. *The reasons come from the engine, and tests check them.*
- [x] Forms have OK and Cancel, with Enter and Escape. Cards that work at once only have Close. Merge Bodies still merges with the first click (A-11).
- [x] No tool of the toolbar turns or tilts the table by itself: that needs a button in the Move Table card that names the movement. *A test checks it. Scans turn the table as before when it is in use.*
- [x] The toolbar is a table of names in `crates/app/src/toolbar.rs`, in the shape of SolidCraft's own. *See [ARCHITECTURE.md](ARCHITECTURE.md#moving-into-solidcraft).*
- [x] It is tried in the real window with copies of a part and saved scans (2026-12-26): tooltip, menus, Edit Cloud, Open, Merge, Delete Merge, Take Out, the start of Align by 3 Points, Escape, and a narrow window. *With simulated clicks.*
- [x] A scan with the scanner and the turntable is done with it: New Scan, Start, Pause, Resume, the end of the turn, and Merge Bodies. *One laser turn of 30 s on the bust, 2,863 of 2,863 frames placed, about 709,000 points (2026-12-26). With simulated clicks. The Save button itself was not pressed, because the dialog of U-15 saved the scan.*
- [x] A turn in HD, Connect and Disconnect are tried from the toolbar with the real devices (2026-12-26).
- [ ] Save and Stop Table are tried from the toolbar with the real devices. *Save works (2026-12-26). Stop Table is not tried yet.*

### U-15 🔨 P1: A question before closing
As a user, I want a small window that asks me to save or not when I close the app, as in SolidCraft, instead of a text. *Asked for by the user on 2026-12-26.*
- [x] Closing with a scan that would be lost opens SolidCraft's own dialog with Save, Don't Save and Cancel. Enter saves and Escape cancels. *Until now, a text asked to close again.*
- [x] During a laser scan, it pauses the scan: the laser goes off and the table stops. Cancel lets it go on with Resume. *Tried with the scanner and the turntable (2026-12-26).*
- [x] Save ends the scan, saves it, waits until the part has it, and closes the window. If one of these fails, the window stays open. *The good case is tried with the scanner (2026-12-26).*
- [x] The scanner's buttons do nothing while the dialog is open, so that Play can't light the laser behind it.
- [x] Closing during a turn in HD asks too. The turn goes on until the question is answered, and Cancel lets it finish. *Tried with 12 stops (2026-12-26).*
- [x] Don't Save closes the window without saving. *Tried after that turn: no scan was saved, and its pictures stayed in the recordings folder (2026-12-26).*
- [ ] Save is tried during a turn in HD.
- [ ] The other questions about an unsaved scan, such as at New Scan, use the dialog too. They still are a text, and doing the same again discards the scan.

### U-16 ✅ P2: Several point clouds at once
As a user, I want to select several point clouds with Shift and Ctrl and delete them together, as with the bodies in SolidCraft. *Asked for by the user on 2026-12-26. SolidCraft's own point clouds can't be selected in its tree; its bodies can.*
- [x] In the Browser, a click selects one line, Ctrl adds it or takes it out, Shift takes all from the last clicked one, and both together add those. *The kit in `vendor/` reads the keys, as in SolidCraft. Shift only takes point clouds.*
- [x] Del and Backspace delete the selected clouds, but not while a field has the keyboard.
- [x] A right click on a selected line keeps the selection, and Delete and Show/Hide are about all of it. On another line it selects that one first. "Take Out of the Part" on the toolbar takes all selected scans too.
- [x] Two or more are deleted after a question, because there is no undo. One is deleted at once, as before. The files of the scans are kept.
- [x] It is one step: all are deleted or none, and the merged body is calculated again only once. If it is selected too, it goes with them.
- [x] It is tried in the real window with a copy of a part with five scans (2026-12-26): the clicks with Shift and Ctrl, right click, Del, Escape and Enter. *With simulated input. The entries of the menu don't react to that, so a test clicks them inside the interface instead.*

## Epic 10: Fusion and mesh

### M-01 🔨 P2: Merge frames
As a user, I want one clean cloud at a chosen point spacing. *Built with A-07 for the scans of a project, from 0.05 to 5 mm. A single scan needs a project for it.*

### M-02 🔨 P2: Remove noise
As a user, I want isolated points removed. *Built with A-07 for the scans of a project: pieces with fewer than 60 points are left out.*

### M-03 ⬜ P2: Create a mesh
As a user, I want a surface I can print or import into CAD.

### M-04 ⬜ P2: Fill holes
As a user, I want small gaps and marker spots filled, with a size limit I control.

### M-05 ⬜ P2: Simplify the mesh
As a user, I want fewer triangles without losing important detail.
- [ ] Before writing our own, we try SolidCore's mesh reduction code (`solidcore-faceted`, `mesh_reduce`) on a real scan.
- [ ] The largest distance between the original and the simplified mesh is reported.

### M-06 ⬜ P2: Export
As a user, I want STL, OBJ and PLY files in millimetres.
- [ ] Exported dimensions match the app's measurements.

### M-07 ⬜ P2: Send to SolidCraft
As a user, I want to open my scan in SolidCraft with one click, so that I can turn it into a CAD model there. *Needs M-06.*
- [ ] A mesh arrives as a mesh body and a point cloud as a point cloud, both in millimetres and at the right size.
- [ ] We find out how to open a file in SolidCraft from our app. If there is no reliable way, the button exports the file and shows where it is.
- [ ] Aligning by hand, converting to CAD and comparing with a part stay in SolidCraft; our app doesn't copy those tools. *Only the automatic origin is ours (A-10).*
- [ ] Without SolidCraft installed, the button explains this and normal export still works.

## Epic 11: Full-field HD and colour

### H-01 🔨 P3: Start Full-field HD
As a user, I want dense depth without laser lines, with and without the turntable.
- [x] One frame arrives over USB without sending any setting (`scanner depth-frame`). On 2026-12-23 the first came after 14.4 seconds, then about two per second. All three had infrared images but **no depth**. The images show no light pattern, which is the likely reason.
- [x] The direct USB start-up sequence gives depth every time, at 800x600 (`scanner depth-frame --small`). On 2026-12-23 all 9 small starts at exposure 1500 or more gave depth, about 8 frames per second, once the first frame was skipped. The sequence is in [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 5a. The user approved `0x483` (pause) and `0x481 1` (resume) that day. We did not test the small size without them, so we don't know whether they are needed.
- [x] The same at 1600x1200, with a trigger for each shot (`0x484 1`, approved by the user on 2026-12-23). That day five fresh starts of 20 shots each gave depth in all 100 shots, about 0.7 seconds apart (`h1-shot-retry`, `-b1`, `-b4`, `-b7`, `-b10`). A few triggers get no answer: 3 in those runs, and one before the app asked again by itself, which ended that run (`h1-shot-b2`). Continuous video at this size lost its depth: only 3 of 8 starts gave any, and in one it stopped after 11 frames. At step 10, 93% of the white bust and 96% of the black plate had depth, so one shot shows both. At 800x600 the bust got holes at that step. The numbers are in [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 12.
- [ ] The first frame after the light goes on is left out. It has mixed settings and often no depth.
- [ ] The light is seen to go off at the end. The usual off commands were sent; the user has not confirmed it for this mode.
- [x] The brightness suits the object (`--brightness`, 1 to 10). These are the steps of "Exposure" in Revo Scan, which changes gain, `0xb07` and `0x488`, and leaves the real exposure at 3000. We pressed its buttons on 2026-12-23 and read each command in its log. Our start never sent the gain, so an old value stayed in the scanner. That is the likely reason why the white bust stayed mostly empty in our earlier tests; Revo Scan shows the same striped holes at step 10. Measured with our app at 800x600 (`h1-bright-*`): away from its edges, the bust is 99 to 100% filled at steps 1 to 4. The earlier tests with `--exposure` (`h1-small-exp-*`, `h1-still-*`) had an unknown gain, so they can't be compared.
- [x] Single shots can be triggered. See 1600x1200 above.
- [ ] Several shots are joined by markers, with the scanner or object moved between them.
- [ ] The turntable turns a step, stops and waits for the shot, for one full turn.
- [ ] Later: shots are joined without markers, by their shape and the turntable's angle (T-08). Decided on 2026-12-23: markers come first.
- [ ] **Fallback:** load `3DCamera.dll` from the user's own Revo Scan installation, for this mode only.

What Revo Scan's log shows about both kinds of HD is in [METROY_ULTRA.md](devices/METROY_ULTRA.md), sections 5b and 5c.

### H-02 🔨 P3: Decode the depth image
As a developer, I want depth in millimetres from format `0x109`. *Needs H-01.*
- [x] The layout is read from the SDK's code: depth, left and right infrared image, then the "original" left and right infrared images, which are the extra plane.
- [x] The size and the places of the four infrared images are confirmed on real frames (`recordings/h1-frame-01`, 2026-12-23). `recordings/h1-frame-02` confirmed the depth part.
- [x] The infrared images are already rectified: 21 markers lie on the same row in the left and right image (0.02 pixels apart on average). In 3D, with the scanner's own `Q` matrix, 20 of them lie on a flat plate within about 0.09 mm, measured with a rough one-off script. So markers can be used in this mode, but our marker code expects unrectified images. The "original" images are rectified too. They were darker without the light and are brighter with it.
- [x] Depth scale 0.01 is confirmed. At 20 markers, 210 to 333 mm away, the depth map and our own distance from the two images typically differ by 0.14 mm (0.05%), more when farther away. Both use the same calibration, so this does not prove the size is right. One other marker was left out, 11.5 mm off, probably a wrong match.
- [ ] Accuracy is compared with the laser modes on an object of known size. So far only the repeat noise is known, from 5 frames: about 0.01 mm on the white bust and 0.15 mm on the black plate, where 94% is filled.
- [ ] We know whether the depth has real 1600x1200 detail. Revo Scan also sends `0x702 800 600`; Without that command, no 2x2 blocks are repeated, so it is not simply an enlarged image. Neighbouring pixels share noise, so the scanner smooths over a few pixels.

### H-03 🔨 P3: Add colour
As a user, I want colour from the RGB camera on my model.

Revo Scan 6.4.5 offers colour only in its turntable mode (tried on 2026-12-23). Our app doesn't need the table for it. Details: [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 8.
- [x] The app reads the colour camera's calibration: `Prgb.bin`, `Distort.bin` and `LC_RT.bin`, approved by the user on 2026-12-23. The layout is confirmed: markers placed by depth were 0.6 pixels from the same markers in the photo (middle value of 25).
- [x] The photo has natural colours: the light goes off for it, without any new command.
- [x] One HD view is saved as a PLY file with a colour for each point (`scanner depth-frame --color`). Points that the colour camera can't see are left out: about 1,200 of 716,000.
- [x] The same for a full turn of the table, with all views joined (`scanner turn-scan`). On the white bust with 24 stops and brightness 7, all 24 found their place (`h3-turn-full-1`, 2026-12-23). Each view differs from all views together by typically 0.011 mm, and 95% by less than 0.034 mm. A second turn at brightness 1 also placed all 24, with 0.017 and 0.050 mm (`h3-turn-full-2`). That shows how well the views fit, not whether the size is true. Small gaps stay under the chin and at one eye, which the scanner can't see from its place.
- [x] A dark object works too: on a black aluminium profile at brightness 10, all 24 stops found their place (`h3-black-hd`, 2026-12-23).
- [x] A laser scan gets its colours from the photos of a turn-scan (`scanner scan --photos`). On the black profile, all 30 markers of both turns matched within 0.031 mm and 99.94% of the points got a colour (`h3-black-laser`, 2026-12-23). Details: [METROY_ULTRA.md](devices/METROY_ULTRA.md), section 8.
- [ ] The size is checked on an object with known measures.
- [x] The app's window shows the colours. *Seen on 2026-12-24 with the saved result of a turn of 3 stops (`d06-hd-clean-close`).*
- [x] A turn in HD can be started in the window. "HD Turn" is a method in the Scan Settings, beside the laser lines, and is offered when the turntable is connected. The object type sets its brightness: 1 for normal and shiny objects, 10 for dark ones; shiny is not tried yet. *Built on 2026-12-24 and tested without the scanner: progress and Stop are above the 3D view, a stopped turn joins the shots it has, and "Save" adds the result to the part with its colours. On the scanner the user then ran a turn from the window, stopped it after 22 of 24 stops, and all 22 were joined (`hd-1`).*
- [ ] During a turn in HD the window shows every stop as it is taken: the points in their colours, the markers in view in green, both infrared images with the markers found, the colour photo and the depth. *Built on 2026-12-24 and tested with the shots of `hd-1`: each stop takes 0.2 to 0.3 s to show, on its own thread, so the turn does not wait for it. The view has a quarter of the points; the result still uses all, and is the same file as before. Not yet seen during a turn on the scanner.*
- [ ] The model gets an image texture. *Needs a mesh, M-03.*

### H-04 ⬜ P3: Continuous HD
As a user, I want to scan in HD while the scanner or the table keeps moving, without a stop for every shot. *Asked for by the user on 2026-12-24. Needs H-01.*

What we know: the scanner sends HD as a running video of about 8 frames per second, but reliably only at 800x600. Every start gives depth. Nothing is known yet about frames taken during movement.
- [ ] We know how fast the table and a hand may move before the depth gets worse.
- [ ] Every frame finds its place by its markers, and frames without a place are left out.
- [ ] A turn of the table without stops gives one cloud, compared with a turn with stops of the same object.
- [ ] It works by hand.
- [ ] It can be chosen in the window, and the points appear while scanning.

## Epic 12: Release

### Q-01 🔨 P3: Installer
As a user, I want to install the app without developer tools. *How: [RELEASING.md](RELEASING.md#the-installer).*
- [x] A release has an `.exe` installer, which GitHub builds and tries. *[0.2.0](https://github.com/ucero0/scanner-app/releases/tag/v0.2.0): GitHub installed, repeated and uninstalled it, and the user installed and started it on this PC (2026-12-26).*
- [x] Only the app's window opens. *In 0.2.0 a terminal still opens beside it. Corrected afterwards: a release build started on this PC without one, while 0.2.0 had one (2026-12-26). Errors that end the app are now in `logs/scanner.log`.*
- [ ] The work is saved in a sensible folder, see [UPDATES.md](UPDATES.md#work-folder-of-an-installed-copy). *The installed 0.2.0 writes its log in the chosen folder (2026-12-26). No scan has been saved there yet.*

### Q-02 ⬜ P3: Problem report
As a user, I want to export logs, so that problems can be diagnosed.
- [ ] The scanner serial number is removed unless I choose to include it.

### Q-03 ⬜ P3: Licence check
*Only needed if the app is ever shared.*

As a developer, I want the licences of all libraries checked before sharing the app.
- [ ] The Revo Scan licence terms have been read.
- [ ] This project has a licence of its own. *Without one, others may not use the code, even if it is public.*

### Q-04 🔨 P2: Releases from a tag
As a developer, I want a version tag to build and publish the app, so that every release is made the same way and is checked first. *How: [RELEASING.md](RELEASING.md).*
- [x] A tag that doesn't match the version in `Cargo.toml` is refused. *Tried with right and wrong tags (2026-12-24).*
- [x] The zip holds only the program, its licences, a short text and an empty `scans` folder. *Packed from a fresh clone, unpacked elsewhere and started on this PC. The program doesn't contain the serial number (2026-12-24).*
- [x] A library with a licence that is not on our list stops the packaging.
- [x] `check.ps1` passes on GitHub's Windows, which first needs Media Foundation. *A rehearsal on GitHub passed all tests in 14 minutes and built the same files as here (2026-12-24).*
- [x] A pushed tag publishes the release with the zip and `SHA256SUMS.txt`. *[0.1.0](https://github.com/ucero0/scanner-app/releases/tag/v0.1.0), loaded without a login, and its SHA-256 is right (2026-12-24).*
- [ ] The zip starts on a PC without developer tools.

### Q-05 🔨 P2: Updates in the app
As a user, I want the app to offer me a new version, so that I don't have to look for it. *How: [UPDATES.md](UPDATES.md). Tried on this PC with a copy that called itself 0.0.9: with three clicks it became the published 0.1.0 and started again (2026-12-24).*
- [x] A newer release shows a button in the title bar, with its notes, and can be skipped or put off. *Seen in the trial; when a skipped version comes back is tested without a window.*
- [x] Nothing is downloaded or replaced without a click.
- [x] Nothing starts or goes on during a scan, with the camera open or while the table moves. *Tested with the made-up scanner and the simulated table, not with the real ones.*
- [x] A download with a wrong SHA-256 or signature is deleted, and the old version stays.
- [x] Scans, recordings, parts, settings and logs are still there after an update. *Also in the trial.*
- [x] If replacing fails halfway, the old version is back in its place.
- [ ] Releases are signed. *The key is made, and the app accepts a signature by it (2026-12-24). The job on GitHub has not run yet, see [RELEASING.md](RELEASING.md#signing).*
- [ ] A release with the updater updates itself to the next one. *0.1.0 has none yet.*

## Epic 13: Several positions

Often the piece must be moved to scan all of it. A part keeps its scans in one flat list, like the point clouds in SolidCraft. Each scan has only its own movement, so the original points never change. Scans between which the part stood still fit together by the plate's markers. After it was moved, scans are aligned by the object itself, without the plate.

The speeds below are goals for a turntable object of about 300,000 points per scan.

### A-01 ✅ P2: Fit two scans exactly
As a user, I want two roughly aligned scans to fit exactly.
- [x] A bust scan that is moved on purpose returns to within 0.02 mm. Two real turns, one moved to 20 random places: at most 0.004 mm from the result without moving it. With 12 mm cut off opposite ends: 0.009 mm, with 20 mm: 0.012 mm (2026-12-23). That shows how repeatable it is, not whether the scans themselves are true.
- [x] It takes less than 1 second: 0.5 to 0.7 s for 200,000 to 290,000 points each, including A-02 and A-03.
- [x] It works with a really moved object, A-05.

### A-02 ✅ P2: Find the rough position by shape
As a user, I want a scan of a moved object to find its place by itself.
- [x] It works from any starting rotation: 60 of 60 random starts with the bust, and 12 of 12 with an invented shape.
- [x] It never accepts a wrong place in our tests: bust on profile is refused.
- [x] It works with a really moved object, A-05. *Scans that share less than half of their surface are refused.*

### A-03 🔨 P2: Refuse uncertain results
As a user, I want to be told when the shape can't show the right place.
- [x] Shared surface and remaining distance are shown (`scanner align`).
- [x] A shape that can slide or turn without a difference is refused, such as the aluminium profile without its ends.
- [x] A shape that fits in more than one place is refused, such as the whole profile.
- [ ] The limits also hold for other objects. *So far tried with one bust, one profile and invented shapes.*

### A-04 ✅ P2: Project tree
As a user, I want to add, remove and list the scans of a part.
- [x] A project reopens with the same result, without reading recordings again. *It keeps a copy of each scan's PLY file and the movements in `project.toml`.*
- [x] No original point is ever changed. *A removed scan goes to the folder `removed`.*
- [x] Nobody has to say how the part stood. A scan is placed by the markers on the plate when they are recognised and the shape agrees, which also works for the aluminium profile. Otherwise it is placed by its shape. *Tried with real scans of the bust and the profile, each added twice (2026-12-23).*
- [x] The markers are not trusted when the part was moved on the plate. The limit is 0.1 mm of difference between markers and shape. *Since positions are gone, such a scan is placed by its shape instead of refused; only tried with a made-up shape.* *Tested on 2026-12-23 with two pairs that stood still (0.05 mm) and one bust nudged by about 1 degree (0.20 mm).*

### A-05 ✅ P2: Test with a moved object
As a user, I want one complete bust from a standing and a lying scan, including under the chin.
- [x] The bust was laid down by hand, about 85 degrees, and scanned with one laser turn (2026-12-23, `a5-bust-lying-laser`). It found its place in 0.4 s. Against the standing laser scan it shares 85% of the surface, typically 0.017 mm apart; against the standing HD scan 84% and 0.027 mm.
- [x] The chin, neck, eyes and the underside of the base are filled.
- [x] Three scans agree with each other: going from lying to HD directly or over the standing laser scan gives the same place within typically 0.033 mm, at most 0.066 mm.
- [x] Small holes behind the shoulders and in the back of the base are filled by a third position, lying on its face (2026-12-23, `a6-bust-face-laser`). It was placed by its shape in 0.8 s, 0.017 mm from the other scans.

### A-06 ✅ P2: Balance all positions
As a user, I want small errors not to add up along the tree. *Needs A-04.*
- [x] With three or more positions, the last one fits as well as the first. *Every added scan adjusts all positions together; the first stays. Tested with five made-up views around an object, where errors that had added up went away. On the real bust with four positions (2026-12-23), all pairs fit within 0.004 mm as well as when aligned alone, and the worst place went from 0.048 to 0.038 mm off.*
- [x] It stays fast: adding the fourth scan takes 1.2 s in total, of which the adjusting takes about 0.45 s.

### A-07 🔨 P2: One clean cloud
As a user, I want one cloud with even spacing, less noise and sharp edges. *Includes M-01 and M-02.*
- [x] The spacing is even. *At 0.2 mm, 96% of the bust's points had their nearest neighbour 0.20 to 0.28 mm away (2026-12-23); a test with a made-up ball checks it too.*
- [x] There is less noise. *Around the flat sides of the profile, the points spread by 0.034 mm instead of 0.066 mm.*
- [x] Two scans that differ a little make one layer. *On the bust's nose, the HD scan was up to 0.23 mm off and first left a second layer. Now the scan with less noise decides.*
- [x] Edges stay sharp on a made-up block with a 90-degree edge: points reach within 0.15 mm of it.
- [ ] Widths are checked against a caliper. *Merging doesn't change them by more than 0.003 mm. The profile measures 19.66 and 19.77 mm; the caliper said 19.77 mm for one side. The other side and the bust are not measured yet.*
- [ ] Adding a scan recalculates only the places it touches, in less than 1 second. *For now everything is merged again, because balancing (A-06) moves all scans a little: 0.98 s for four bust scans with 2.3 million points, after 1.2 s for finding the place. More scans take longer.*

### A-08 ✅ P2: The tree in the window
As a user, I want to add, hide, align and colour scans in the window.
- [x] The window lists the scans. I can add a scan, take one out, hide it, switch to the clean cloud, and colour by scan, height or photo. *Tried on 2026-12-23 with a copy of the bust project. The work runs in the background. Creating a project was only tested without a window, and dropping its folder on the window not at all.*
- [x] When the shape is not enough, I click three matching points on both scans. *Tried with the bust on its face: rough clicks on two corners of the base and an ear gave the same fit as the automatic way, typically 0.019 mm apart. In tests with made-up shapes, clicks off by about 1.4 mm also decide between two possible places and join scans that share less than half of their surface; less than 20% is refused. A shape that can slide, such as the profile without its ends, is still refused, because clicks are not exact enough (A-09).*

### A-11 🔨 P2: A part with bodies and features
As a user, I want a part to be built as in SolidCraft: scans are its bodies, and a merge turns them into one clean body.
- [x] What was called a project is a part, in the window, the commands and the code. The names on disk stay (`projects/`, `project.toml`), and `scanner project` still works.
- [x] New scans stay separate bodies until "Merge Bodies" is pressed. *One click merges; the form that opens then only changes the point spacing. Before, the button only opened the form, and a user took that for a merge that didn't work (2026-12-23).* Like SolidCraft's Combine it uses up the bodies: the scans were then listed below the merged body. *Since J-05 they are hidden beside it.*
- [x] What was done to the part is in a timeline below the 3D view, not in the Browser: scans as they were added, then Align Origin and Merge. *SolidCraft shows features in both places; its setting "Hide the Features folder" gives what we have.*
- [x] The merge keeps its point spacing and is calculated again when scans change or the origin moves. *Before, it fell back to 0.2 mm.*
- [x] Merge and Align Origin can be deleted, and no scan changes.
- [x] A part from before this story opens with its merge.
- [x] Adding, editing and deleting the merge, and the menus of the timeline, are tried in the real window with a copy of a part with one scan (2026-12-23).
- [x] The timeline has SolidCraft's marker. Dragging it back shows the part as it was then: later steps are faded and kept, a merged part is separate scans again, and before Align Origin it lies as its first scan did. *Seen in the real window with a copy of a bust with three scans, at steps 2, 4 and 5 of 5 (2026-12-23). Only the view goes back, so changing the part moves the marker to the end, and it isn't saved. In SolidCraft new steps go in at the marker.*
- [x] Dragging the marker forward to the end brings the merged body back in the real window (2026-12-23).
- [x] Scans are one flat list, in the tree, the commands and the file. The positions they were sorted into are gone, because SolidCraft's point clouds have none and both apps may be joined one day. *`project.toml` has version 2 with a list of `[[scan]]`; a number, `setup`, remembers which scans the markers join, so that balancing keeps them together. Older parts open as before and are saved in the new form with their next change, which older versions of the app can't read.*
- [x] "Save" also adds the scan to the open part, or starts a new one (`part-1` and so on). *Tried in the real window with recordings of a standing and a lying bust, which made one part, 0.017 mm apart (2026-12-23). A scan that finds no place, tried with a profile, is saved all the same, and "Add Scan" opens with it, ready for "Click 3 Points" (now "Align by 3 Points", U-14).*
- [x] The button "Scanner" is called "New Scan", because it empties the view for the next one. *It asks first when the last scan is not saved.*
- [ ] Saving into a part is tried with the scanner itself.
- [ ] A scan that was slid along itself on the plate is noticed. *A shape that can slide, such as a profile without its ends, can't show this, so the window says that its place is only right if the part was not moved.*
- [ ] The merge can also give a clean mesh. *Needs M-03.*

### A-12 🔨 P2: Parts that look the same from several sides
As a user, I want to add scans of a symmetric part, such as an aluminium profile scanned standing on either end.
- [x] A scan without a certain place stays in the part. The Browser shows it as "no place yet", and it can be placed or deleted later. It is left out of the merge until then. *`project.toml` lists it as `[[waiting]]` and has version 3 for as long as there is one, which older versions of the app refuse to open. Before, such a scan was only in the folder of saved scans.*
- [x] "Possible Places" shows every place where the scan fits, one after the other on the part, and I choose one. Those where the part stands in a new way come first. *Four scans of a real profile gave the 8 expected places for each pair tried: 4 turns, standing the same way or turned over (2026-12-26).*
- [x] The plate shows where the hidden end of the part is, so a profile that was turned over doesn't slide along itself. *On the real profile, the end that one scan sees lies within about 0.15 mm of the plate of the other one.*
- [x] Scans that can slide along each other are not balanced by their shape alone. *Before, each new scan moved those of the profile by up to 0.2 mm along it. With the plate it was 0.07 mm in total after two more scans.*
- [x] Three rough clicks, up to about 15 mm off, choose between the possible places. *Tested with a made-up bar only.*
- [x] Choosing a place is tried in the real window with a copy of the profile scans (2026-12-26).
- [ ] The form opens by itself after "Save" of such a scan in the real window.
- [ ] The length of a joined profile is compared with a caliper.

For a part that is really the same from all these sides, each of the places gives the right shape. If it has a small difference, such as a scratch or a hole, only looking at it shows the right one, or markers on it (A-09).

### A-09 ⬜ P2: Markers on the object
As a user, I want objects without a clear shape aligned by markers stuck on them.
- [ ] The aluminium profile aligns correctly.

### A-10 🔨 P2: Origin from the part itself
As a user, I want the merged part to stand straight on zero, so that its origin doesn't depend on how the first scan lay on the plate.
- [x] The axes come from the flat faces and walls, the largest flat face is down, the long side is along x, and zero is under the middle or on the axis of a round part. *Tested with made-up blocks, rods and a vase in four poses.*
- [x] The underside may be missing: a block scanned without it is not turned over.
- [x] Small stray pieces beside the part don't move zero. *They did at first, by up to 26 mm, in two scans of the aluminium profile.*
- [x] The scans keep their places, and scans added later use the same origin. It can be undone (`scanner part origin --reset`).
- [x] It works on real scans. *Copies of the bust project (4 scans, 0.7 s) and of two scans of the profile (0.3 s), 2026-12-23. The base that each part stands on is flat within 0.05 degrees and 0.01 mm from zero. The other faces of both profiles are square to the axes within 0.17 degrees, and their middle is within 0.1 mm of zero.*
- [x] A part without clear faces or round shape is reported as a guess.
- [x] The toolbar has "Align Origin" (now "Auto Origin", A-13) and "Reset Origin". A message says where zero is now, and whether the directions are only a guess. Chosen height ranges and filters are cleared, because they would hide the wrong points. *Tried in the real window with a copy of the bust project (2026-12-23): the bust then faces straight forward on its base.*
- [ ] It is tried with more real parts, including a round one.
- [ ] A bust with a single scan stands on its base. *It doesn't: made from `scan-9` alone, zero is under its middle, but the bust lies on its side with its flat base upright (2026-12-23).*

### A-13 🔨 P2: Choose the origin
As a user, I want to decide where the coordinate frame of a part is, for example with the end of a profile on a coordinate plane. The automatic way (A-10) stays as it is.
- [x] "From Faces": I click a flat face and choose the side it becomes, such as "Bottom, on XY". It is then exactly on that plane. A second face stops the part from turning. *The idea is the 3-2-1 alignment that ScanRuler has too; none of its code is used, because of its licence (AGPL).*
- [x] Zero is in the middle of the part, on the faces (with a third one, in a corner) or level with a clicked point.
- [x] A round surface is refused, and it doesn't matter where on a face I click. *24 places at random on the six sides of a real profile (2026-12-26): one was the wall of a slot instead, and all others on a side gave the same face.*
- [x] "Mirror Planes": the planes that the part is symmetric about become the coordinate planes, lying or with its long side up. *A real profile, in two parts: 92 to 98% of its surface has a mirror image, typically 0.02 mm away, and its sides are then at -9.9 and 9.9 mm. Three parts that are not symmetric were refused.*
- [x] Only the part's origin changes. The scans keep their places on each other, and "Reset Origin" undoes it.
- [x] Everything about the origin has its own group in the toolbar, because "Align" is about scans.
- [x] Both are tried in the real window with a copy of a profile with three scans (2026-12-26).
- [ ] The other choices of both forms are tried in the window. *Zero on the faces, at a point, the long side up and half way up were only tried with `scanner part origin` and in tests.*
- [ ] Planes between the part's own axes are found, such as the diagonal of an angle profile.

**A small end is a bad base for a long part.** On the real profile, one end leans by 0.8 degrees in the scans, which don't agree about it, so the profile leaned too when that end was the first face. The message says when two faces are not square. The larger face should come first, or the mirror planes be used.

---

## Epic 14: Close to SolidCraft

Our app has the same Rust version, interface kit and tree as SolidCraft. *The stories for moving into SolidCraft were removed on 2026-12-26, as the user doesn't plan it for now.*

### J-01 ✅ P1: The same Rust version
As a developer, I want both projects built with the same Rust, so that our code compiles there without changes.

SolidCraft builds with 1.99.1 and promises to work from 1.98 on. We used 1.100.1, so this was a step **back** to theirs, not to the newest. Our `rust-version` of 1.100 was only what was installed when the project began: no library asks for more than 1.95. Clippy's `incompatible_msrv` found nothing in our code that is newer than 1.98 (2026-12-26). It checks library functions, not the language itself.
- [x] `rust-toolchain.toml` pins 1.99.1 with `rustfmt` and `clippy`, and `rust-version` is 1.98.
- [x] The release workflow takes the version from that file, and `docs/TECH_STACK.md` agrees.
- [x] `check.ps1` passes with it, and both programs build for release.
- [x] A release is rehearsed on GitHub without publishing. *Checks, installer and signature passed ([run](https://github.com/ucero0/scanner-app/actions/runs/51957428042), 2026-12-26).*
- [x] A recording still plays at full speed, and the points made from it are identical to before. *A single, a parallel and a cross recording gave identical files. The last, a bust of 15 GB, took 22.2 s instead of 22.7 s, and the window used 89 of 89 frames per second (2026-12-26).*
- [x] When SolidCraft changes its version, we follow. `docs/TECH_STACK.md` says so.

### J-02 ✅ P2: The same interface kit
As a developer, I want the kit in `vendor/` from SolidCraft's current version, so that our cards fit when they move. *Updated from 0.70.0 to 0.73.0 on 2026-12-26. Our own code needed no change.*
- [x] `vendor/` is updated as [its README](../vendor/README.md) says, and `wgpu` and `egui` match SolidCraft's.
- [x] The window looks and works as before, compared with pictures. *The same clicks in the old and new program gave eight pictures, two of them in the dark theme. They are equal in every pixel, except for the turntable still connecting in the dark ones. A list and the dialog of U-15 were looked at in the new one, and a recording still plays at full speed.*

### J-03 ✅ P1: A saved scan opens in SolidCraft
As a user, I want to see how my scans look there before we build anything. *Tried by hand with copies. The button for it is M-07.*
- [x] A laser scan and a coloured HD scan open as point clouds, at the right size and the right way up. *Tried with copies in SolidCraft 0.73.0 on 2026-12-26, also with a merged body: the limits of all three are the same as in our files.*
- [x] We know what happens to the number of points, the colours, the shade and the other values in our files.
  - All points arrive (708,985, 207,613 and 67,605). *By its code, it keeps 5 million unless told otherwise, and 20 million at most; that was not tried.*
  - The photo colours of the HD scan arrive. A laser scan has none, but can be coloured by height, as here.
  - `frame`, `distance` and the direction to the scanner arrive as values to colour or filter by.
  - There is no shade: a merged body, which is grey, looks like a flat shape.
  - The markers are lost. They are comments in our files, which SolidCraft skips.
- [x] What is missing is written down: the shade and the markers.

### J-05 ✅ P1: The same tree
As a user, I want our Browser to be built like SolidCraft's, so that I find my scans in the same place later. *Compared with its code on 2026-12-26.*
- [x] The part is the only root, with a component icon that we drew ourselves. As in SolidCraft, one scanned object is one design. *Before the first scan is saved it is called "New Part". A saved scan that is opened by itself is its own root, as a file is in SolidCraft, and an open part is closed then.*
- [x] Scans and the merged cloud are in one flat folder "Point Clouds". "Bodies" is kept for surfaces and solids, and is left out until there are some (M-03).
- [x] A new scan appears inside the part. Without an open part, a new one is started. *Save starts it. Until then the scan has no place on the part, so the view shows either the scan or the part: opening an eye of one side switches to it.*
- [x] Merging hides the scans, but doesn't nest them. *The merged cloud is still called "Merged Body", as on the toolbar.*
- [x] Saved scans, recordings and parts are in the Open card, not in the tree.
- [x] The menu has Edit Point Cloud, Delete and Show/Hide. Delete only takes a scan out of the part and says that the saved file stays.
- [x] The eye for the markers is on the View tab. The number of points and the colour are in the Edit card.
- [x] It is tried in the real window with copies of a part and a saved scan, and with recordings (2026-12-26): the menu, the eyes, Save into a new part, a second scan with the part open, Delete, and changing between a saved scan, a recording and a part. *With simulated clicks; the files were opened by a test build, not picked in the lists of the Open card.*
- [x] It is tried with the scanner (2026-12-26): a laser turn of 30 s with `part-1` open, then Stop and Save on the toolbar. *All 2,652 frames were placed. The scan became the second one of the part, placed by 30 markers, typically 0.007 mm from the first. Found and fixed: the new scan was drawn over the merged body, which has it already. Now it is added hidden while the merged body is on screen; tried with a recording.*

---

## Open questions

| Question | Affects | How we answer it |
|---|---|---|
| What accuracy do you need? | L-05, C-04 | Your decision, after the first real data |
| Does the laser stay on if the app crashes? | D-05 | Controlled test |
| Can we choose or combine near points for a more precise scan? See below | U-04, M-01, M-02 | At the end of the project, with the tests below |

### More precise points from near ones
Tried on 2026-12-23 and removed, because it gave no better scans. Saved scans keep every point's distance to the cameras, so it can be tried again on old ones.

| Tried | Result |
|---|---|
| Leave out far points where there are at least 5 closer ones in the same 0.5 mm spot | `m4-object-01`: scatter stays at 0.041 mm. `scan-7` (cross lines, dark surface): 0.054 to 0.053 mm |
| Of points nearer than 0.1 mm to each other, keep the one measured from closest | `m4-object-01`: scatter goes up from 0.046 to 0.054 mm. Stray points have no near points that could replace them. It makes the file smaller |
| Average all points within 0.2 mm, closer ones counting more (a trial outside the app) | Part of `m4-object-01`: 0.053 to 0.024 mm. Edges and widths were not measured |

The idea to try at the end:
1. Fit a small flat surface through all points within about 0.2 mm, closer ones counting more, and ignore strays by the scatter measured there.
2. Move the point onto that surface, never sideways. Leave it alone near edges.
3. Choose the point spacing last, for example 0.1 mm. That only sets detail and file size.
4. Judge it by scatter, sharpness of edges, and width against a caliper. 0.015 mm is the goal, not a limit for choosing neighbours, because the points scatter about 0.046 mm.

It can't correct errors that all points share, such as a part that comes out too narrow.
