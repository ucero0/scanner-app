# Architecture

Decided 2026-12-24: the app gets the same architecture as [SolidCraft](https://github.com/tangency-labs/solidcraft), so that both work alike and may be joined one day.

> **The code follows this, apart from a few gaps.** [What differs today](#what-differs-today) lists them, and story [S-05](USER_STORIES.md#s-05--p2-solidcrafts-architecture) says how it got here.

It is a **layered modular monolith**: one program, made of crates with clear borders. Three more ideas shape those borders:

| Idea | What it means here | The same in SolidCraft |
|---|---|---|
| Layers | A crate depends only on crates below it | L0 to L5, checked by `cargo xtask layers` |
| Hexagonal (ports and adapters) | The scanner and the turntable are behind traits that we own. The window and the command line are only two ways to use the same engine | `kernel-api` is the port, `kernel-solidcore` the adapter |
| Dependency inversion | Logic knows the trait, never the hardware. Only `main.rs` chooses the real one | Only the program's root names a kernel |
| Commands | Everything a user can do is a command, run in one place | `Session::execute` in `engine` |

## Layers

| Layer | Crate | Job | May use |
|---|---|---|---|
| **L5** Programs | `app` | Window and 3D view | `engine`, and data types from below |
| | `cli` | Command line and diagnostics | As `app`; diagnostics may also call L0 to L3 directly |
| **L4** Use cases | `engine` | The session: its state, the commands, and the order in which things happen | L0 to L3, but no adapter |
| **L3** Scan process | `scanning` | Frames to one cloud, live or afterwards | `recording`, `tracking`, `recon`, `fusion`, `device-api`, `calibration` |
| **L2** Data on disk | `part` | The scans of one part, and what was done to them | `alignment`, `tracking`, `fusion` |
| | `recording` | Record and replay raw frames | `device-api` |
| **L1** Measuring | `recon` | Lines, markers and 3D points | `calibration` |
| | `tracking` | Scanner position and marker map | `recon`, `calibration` |
| | `alignment` | Fits scans of a moved object together | `recon` |
| | `turntable` | Approved turntable commands, their logic, and the port `Link` | – |
| | `update` | Finds, checks and installs a new version of the app, and the port `Web` | – |
| **L1** Adapters | `device` | Scanners over USB and video, one folder per model | `device-api`, `calibration` |
| | `turntable-bluetooth` | `Link` over Bluetooth | `turntable` |
| | `update-web` | `Web` over HTTPS | `update` |
| **L0** Basics | `device-api` | The scanner's ports, and general frames, settings and errors | `calibration` |
| | `calibration` | Camera geometry | – |
| | `fusion` | Clouds, merging, later meshes, and their files | – |

🆕 = does not exist yet, 🔨 = has only a part of its job so far. The numbers match SolidCraft's by role: its document is L2, its engine L4 and its window L5.

Rules:

1. **Only downwards.** Within a layer, only the uses in the table are allowed. No cycles.
2. **Nothing below L5 knows the interface.** No `egui`, `eframe`, `wgpu`, `winit` or SolidCraft kit, not even as a parameter. If calculations move to the graphics card, they get a crate `gpu` in L5, as in SolidCraft. The measuring crate keeps the tested CPU version and a port, and `main.rs` passes the GPU version in, so that it can share data with the 3D view.
3. **Only adapters touch hardware.** `hidapi` and the `windows` crate appear nowhere else.
4. **Only `main.rs` of `app` and `cli` names an adapter.** It creates it and passes it down as a port. Hardware diagnostics in `cli` get it from there too.
5. **Each file format has one owner:** clouds and later meshes (PLY, STL, OBJ) `fusion`, parts `part`, recordings and turn-scan folders `recording`, window settings `app`, releases `update`. No other crate reads or writes that format.
6. **Crates hide their insides.** Modules are private, and `lib.rs` lists what others may use.

`check.ps1` enforces rules 1 to 3 with [layers.rs](../crates/layers/tests/layers.rs), which has the same table and a list of today's gaps. A new crate needs a row in both. Rules 4 to 6 are inside crates, so a reviewer has to check them.

## Ports and adapters

```mermaid
flowchart LR
    W["app: window"] -->|"commands"| E
    C["cli"] -->|"commands"| E
    E -.->|"events, also presses of<br/>the scanner's buttons"| W
    subgraph core ["No hardware, no interface"]
        E["engine"] --> S["scanning, part, recording"]
        S --> M["recon, tracking, alignment,<br/>fusion, calibration"]
        E --> P1(["port: device-api"])
        S --> P1
        E --> P2(["port: turntable Link"])
    end
    P1 -.->|"implemented by"| D["device: MetroY Ultra"]
    P1 -.-> F["made-up scanner in tests"]
    P2 -.-> T["turntable-bluetooth"]
    P2 -.-> G["Simulator in tests"]
```

A port is a trait that belongs to **our** side and says what we need. An adapter translates it to one real thing.

| Port | What it is for | Adapters |
|---|---|---|
| `ScannerModel`, `Scanner`, `ScannerLight`, `ButtonWatcher`, `FullField` | One kind of scanner, see [ADDING_A_SCANNER.md](ADDING_A_SCANNER.md) | `metroy_ultra/` |
| `Scanners`, `Video` | Finds and connects a scanner, and starts its video. It also knows which model a recording is from | `UsbScanners` in `device`, made-up ones in tests |
| `FrameSource`, `LiveSource` | Frames, live or recorded | The scanner, `SessionReader`, a fake in tests |
| `Link` | Messages to the turntable | `turntable-bluetooth`, `Simulator` |
| `Web` | Reads the releases on GitHub | `Https` in `update-web`, `FakeWeb` in tests |
| `Wake`, a callback | Tells the program that something changed | `request_repaint` in `app`, a channel in `cli` |

- **A port uses our words**, such as `set_brightness`. No port contains the register numbers or file names of one scanner; `file_names` only asks the model for them.
- **Every port has a stand-in for tests**, so that all logic runs without hardware. For a scanner model it is `OtherScanner` in `device-api`, behind the feature `other-scanner`. The simulated turntable is in `turntable`, behind the feature `simulator`. `FakeScanners` in `scanning` stands in for a connected one and notes every step, so tests can check when the laser and the camera go on and off.
- **No port without a need.** Add one for hardware, or for something that really has two versions. Files need none: their owners use `std::fs`, and tests use temporary folders.
- **Safety stays in L1, where commands are sent.** Approved settings and limits are checked where they are sent: `metroy_ultra/settings.rs` for the scanner, `turntable/src/command.rs` for the table. No check in the engine or the window replaces that. To prove the scanner's limits (S-04), that logic may move to a small crate without USB, used only by `device`.

## Commands

A command is one thing that a user can do. The ribbon, the cards, the Browser and the command line all send the same ones. A press on the scanner's own buttons reaches the window as an event, and the window sends the command, because + and − may also zoom the view, and Play may need a question first:

```rust
session.execute(ScanCommand::Start { discards: false }.into())?;
session.execute(PartCommand::Merge(Merge { spacing }).into())?;
```

| Area | Commands |
|---|---|
| `scan.` | `new`, `start`, `pause`, `resume`, `stop`, `save`, `open`, `hd_turn`, `join_shots`, `join_recording`, `set_method`, `set_surface`, `set_brightness`, `set_range`, `restore` |
| `turntable.` | `connect`, `cancel_connecting`, `disconnect`, `use`, `set_turn_speed`, `turn`, `turn_back`, `tilt`, `level`, `stop` |
| `part.` | `open`, `close`, `add_scan`, `read_to_click`, `add_by_points`, `find_places`, `add_at`, `remove_scan`, `merge`, `delete_merge`, `align_origin`, `origin_from_faces`, `origin_from_symmetry`, `reset_origin` |
| `update.` | `check`, `download`, `cancel`, `install`. Except for `cancel`, refused beside a scan, the scanner or a moving table, see [UPDATES.md](UPDATES.md) |

Rules:

1. **Commands are typed.** They are Rust enums with checked values (`TurnAngle`, `Spacing`), and each has a fixed id such as `scan.start` for the log. SolidCraft passes JSON instead, because scripts and plugins use it. We add that only when a story needs it.
2. **A command never asks and never opens a window.** If the last scan would be lost, it is refused with a typed reason. The front end asks, then sends it again with the answer as a parameter.
3. **The engine decides whether a command is possible**, and why not. The window only greys out the button and shows that reason.
4. **`execute` returns at once.** Long work runs on another thread and reports through events.
5. **A refused or failed command changes nothing**, and never leaves the laser on or the table turning.
6. **`scan.stop` and `turntable.stop` always work**, whatever else is running.
7. **Each command states its effect:** none, lights the laser, or moves the table. `cli` demands `--allow-laser` by that, and the log records it. `scan.new` counts as lighting the laser, because opening the camera does. `scan.start` also moves the table when the turntable is in use, and so does `scan.resume` when a turn is left or another one begins.
8. **What only changes the picture is not an engine command.** Camera, open cards, eyes, grid and theme stay in `app`, in a command enum of its own.

## Events and threads

```mermaid
sequenceDiagram
    participant F as app or cli
    participant E as engine
    participant T as working thread
    F->>E: execute(scan.start)
    E->>T: start with the scanner's port
    E-->>F: accepted, or the reason why not
    T-->>E: progress, points
    E-->>F: Wake
    F->>E: next_event()
    F->>F: draw or print
```

- `Session` belongs to one thread, the one that calls `execute`. Threads report to it through queues.
- Video queues have a fixed size, and capture never waits: when calculations are slow, frames are dropped and counted.
- Events carry data, such as points and markers. `app` prepares them for the graphics card, on a thread of its own when that takes long.
- A scan has parts: one laser scan, which can be paused, and any number of turns in HD. After each turn of the table it is paused (`TurnEnded`), and `scan.resume` or `scan.hd_turn` adds the next part. `scan.stop` joins them all by their markers into one cloud (`Complete`).
- `update.install` only hands the new version over. `main.rs` puts it in place after `Session` is dropped.
- Dropping `Session` ends the scan, turns the laser off and stops the table, in that order.

## Where does new code go?

| It… | Goes in |
|---|---|
| is true for one scanner only | `device/src/<model>/` |
| talks to USB, video, Bluetooth or the internet | an adapter |
| calculates from images, points or positions | `recon`, `tracking`, `alignment` or `fusion` |
| turns a stream of frames into a cloud | `scanning` |
| changes what a part contains | `part` |
| decides what happens when, or connects scan, table and part | `engine` |
| draws, or reads mouse and keys | `app` |
| prints, or reads arguments | `cli` |

**To add something a user can do:** write the calculation in its crate, add the command and its test in `engine`, then the tool in `app`: its name in `toolbar.rs`, and when it is possible in `offers.rs`. Add an argument in `cli` if it is useful there.

## What differs today

Checked in the code on 2026-12-26. This list may only get shorter: remove a line when it is fixed, also from `GAPS` in `layers.rs`.

| Gap | Where |
|---|---|
| Modules other than `main.rs` name an adapter | The diagnostics `dots.rs`, `points.rs`, `temperature.rs`, `track.rs`, `turntable_control.rs` and `video.rs` in `crates/cli/src/` |

## Moving into SolidCraft

Not planned for now, so there are no stories for it. This is what would move where. Read from SolidCraft's code, version 0.70.0, on 2026-12-26. Only opening our saved scans was tried in it (J-03).

**Its plugins can't do it.** They run in a sandbox without access to USB, Bluetooth or files, so they can't reach the scanner. Live scanning has to be built into SolidCraft itself, as crates beside its own. Until then, our app can hand over point clouds as files (J-03, M-07).

| Part of our app | What happens to it |
|---|---|
| The crates below `app`, and the adapters | They move as they are, because they know no interface |
| The commands of `engine` | Each gets an entry in SolidCraft's list of commands, which takes JSON. A thin layer translates it into our typed commands |
| `toolbar.rs` | Its Scan tab becomes sections of SolidCraft's table, which has the same shape: tab, group, number of buttons, ids |
| The cards for scanning, the turntable and merging | They move, because they use the same interface kit |
| 3D view, Browser (built like SolidCraft's, J-05), View tab, Edit Cloud, title bar, preferences, updates | They are dropped: SolidCraft has its own. A finished cloud becomes one of its point clouds |

What keeps this easy:

- **Tools have fixed ids**, and a tool that stands for one command has its id. `scan.align` is taken in SolidCraft; it fits a scan to a CAD model.
- **Nothing below `app` may know the interface**, as today.
- **`wgpu`, `egui` and the kit stay on SolidCraft's versions.**
- **Rust stays on SolidCraft's version** (J-01).
- Open: SolidCraft forbids `unsafe` in nearly all its code, and `video.rs` and `programs.rs` in `device` need it. It also runs on other systems, and our adapters only on Windows. Its makers would have to agree to both, or we keep a version of our own.

## What we don't copy

| In SolidCraft | Why not here |
|---|---|
| Its 67 crates, with `feature-*` crates and shared interface crates | Far more than we need. We use its interface kit from `vendor/` |
| Plugins, scripts, MCP, browser version | No story asks for them |
| Choosing the adapter with build features | We recognise the scanner when it is connected |
| Undo for every command | Only editing points needs it (U-07), and then it belongs in `engine`. Merge and the origin can already be deleted |
