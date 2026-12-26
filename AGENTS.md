# Agent guide

Instructions for any AI agent working on this project. Claude Code loads this file through [CLAUDE.md](CLAUDE.md).

## The project

We are building our own 3D scanning app in **Rust**. It talks **directly to the scanner over USB**, without the maker's software. The first supported scanner is the **Revopoint MetroY Ultra**; others can be added. It will support turntable scanning first, then handheld.

**This is the single project folder:** app, plan and research. Milestone M1 is reached; see the user stories for what comes next.

The `research/` folder is **not in Git**, because it holds decompiled code and the scanner's serial number. Never commit it or force-add files from it. It has no history or backup, so be careful when editing it.

## Where to find things

| You need | Read |
|---|---|
| What to build, order, status, open questions | [docs/USER_STORIES.md](docs/USER_STORIES.md) |
| Layers, ports, commands, where new code goes | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Libraries, versions, project layout, technical rules | [docs/TECH_STACK.md](docs/TECH_STACK.md) |
| Everything about the MetroY Ultra: commands, scan modes, data, calibration, results | [docs/devices/METROY_ULTRA.md](docs/devices/METROY_ULTRA.md) |
| How to support another scanner | [docs/ADDING_A_SCANNER.md](docs/ADDING_A_SCANNER.md) |
| How a release is made, and what is in it | [docs/RELEASING.md](docs/RELEASING.md) |
| Updates in the app, and when they are refused | [docs/UPDATES.md](docs/UPDATES.md) |
| Optics, tracking and surface algorithms | [docs/ALGORITHMS.md](docs/ALGORITHMS.md) |
| Everything known about the SDK and scanner | [research/RevoScan_SDK_Reference.md](research/RevoScan_SDK_Reference.md) (long: use the sections below) |
| The turntable's commands | [docs/devices/TURNTABLE.md](docs/devices/TURNTABLE.md) |
| Its full Bluetooth protocol | [revoturntable](https://github.com/ucero0/revoturntable), `spec/protocol.yaml` |
| Extension setting IDs | [research/RevoScan_Extension_IDs.md](research/RevoScan_Extension_IDs.md) |
| SolidCraft's interface kit, which our window uses (don't change it) | [vendor/README.md](vendor/README.md) |
| Raw evidence: decompiled code, extracted tables | `research/re-work/` (over 7,000 files: search it, don't read it whole) |

Which sections of the SDK reference are useful, and where Revo Scan keeps its data on this PC, is in [METROY_ULTRA.md](docs/devices/METROY_ULTRA.md), sections 14 and 16. **Treat Revo Scan's data as read-only.**

## Architecture

The app follows SolidCraft's architecture: a layered modular monolith with ports and adapters, where everything a user can do is a command. **Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before you add a crate, a dependency between crates, a trait or a command.** In short:

- **Depend only downwards:** `app` and `cli` → `engine` → `scanning` → `part`, `recording` → `recon`, `tracking`, `alignment`, `turntable` → `device-api`, `calibration`, `fusion`. The document lists exactly what each crate may use.
- **Hardware stays behind our traits.** Only adapters use `hidapi` or `windows`, and only `main.rs` chooses an adapter.
- **No interface code below `app`:** no `egui`, `wgpu` or SolidCraft kit, not even an `egui::Context` as a parameter.
- **What a user can do is a typed command in `engine`,** never logic in a panel, a button or `cli`. Commands don't ask questions or open windows, and they state whether they light the laser or move the table.
- **The engine is not a safety check.** Limits stay where commands are sent to the device, see below.

**The code follows this** (story S-05): the window and `cli` send typed commands to the `Session` in `engine`. Only the diagnostics in `cli`, such as `grab`, `speed` and `depth-frame`, call the lower layers directly.

- Don't add to the gaps listed in the document. Put new logic where it can move easily: in a module without `egui` and without direct hardware calls.
- Move existing code in a change of its own, not along with other work. It changes no behaviour.
- When a gap is closed, remove it from the document, and update the layout in `docs/TECH_STACK.md` if it changed.

## Scanner safety

The MetroY Ultra's HID command channel runs commands with **full rights on the scanner**. A mistake can permanently damage it. Treat every other scanner the same way until its own document says otherwise.

- **Never** send firmware, recovery, network, region-code or file-write commands.
- **Never** add a function that sends free-form shell text. Only approved registers with checked values (story D-03).
- The approved settings and limits are in `crates/device/src/metroy_ultra/settings.rs`. **Don't add a register or widen a limit without evidence and the user's OK.** `Light` in `light.rs` beside it sends them; all three patterns have run on the real scanner. Reading approved files and temperatures is fine: neither changes anything.
- Send one register per command, about 150 ms apart. Always set `0x910` and `0x911` together.
- **Opening the stereo camera turns on the laser**, even if no command is sent. Never add `--allow-laser` without the user's OK for that test.
- Ask the user before the first run of anything that changes a setting or turns on the laser.
- Close Revo Scan first: only one program can use the scanner.

The turntable moves real objects:

- Ask the user before moving it. `turntable info` is fine: it only asks questions.
- Send only the commands in `crates/turntable/src/command.rs`. Never use its second Bluetooth service, which is probably for firmware, or its continuous mode, which goes on without a connection.

## Working rules

- **Work by story.** Name the story ID, meet its checks, then update its status in `docs/USER_STORIES.md`. Mark it ✅ only when every check has passed.
- **Keep device facts in one place.** What is only true for one scanner belongs in its document in `docs/devices/` and its folder in `crates/device/src/`, not in general code or documents.
- **Separate facts from guesses.** Almost nothing in the SDK reference has been tested on hardware. When a test confirms or disproves something, correct the device's document and the reference, and say how it was tested.
- **Don't guess unknowns** such as unconfirmed direction values. Test them, or list them as open.
- **Keep versions as listed** in `docs/TECH_STACK.md`. In particular `wgpu` stays at 30, as `eframe` 0.38 requires it. Update the doc if a version changes.
- **Keep code origin clean.** No Revopoint DLLs or pasted decompiled code. No code from CloudClean, which has no licence; its protocol facts are fine. SolidCraft's code is fine, but not its icons, logo or name.
- **Keep recordings out of OneDrive and Git**, apart from short test extracts. Raw video is about 20 GB per minute.
- **Protect private data.** Don't publish the scanner's serial number, calibration or logs.

## Clean code

- **Names say what things are.** Use full words and include units where they matter (`baseline_mm`).
- **One job per function and module.** Split a function when its parts need separate explanations.
- **Keep it simple.** Build what the current story needs. No unused options, "for later" code, or layers beyond those in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
- **Don't repeat knowledge.** A limit, layout or constant lives in one place. Two similar lines are fine.
- **Make wrong states impossible.** Prefer enums and checked types, like `RegisterWrite`, over loose numbers, text and flags.
- **Handle every error.** Return a typed error that tells the user what to do. No `unwrap` outside tests; never ignore an error silently.
- **Separate logic from hardware.** Keep USB, files and time at the edges, as [Architecture](#architecture) says, so the logic can be tested without a scanner.
- **Comments explain why**, not what. Link the story or reference section for scanner facts.
- **Leave no dead code**, commented-out code or debug prints. Match the style around you.
- **Keep `unsafe` in as few files as possible**, each use with a `SAFETY` comment saying why it is sound.

## Proving code correct

Use the strongest check that is worth its cost:

| Check | Use it for |
|---|---|
| Types and strict lints | Everything |
| Unit tests | Every behaviour, including failures. A fixed bug gets a test that failed before the fix |
| Exhaustive tests | Small input ranges, such as all 65,536 registers (already done) |
| Random tests (`proptest`) | Parsers, file formats and geometry with many possible inputs |
| Formal verification (Kani) | Small safety-critical logic: setting limits, USB messages, frame headers |

**Formal verification is planned, not in use yet** (story S-04). Never describe code as proven or verified unless its proof ran and passed. A proof covers only the property it states, within its limits. It says nothing about the real scanner, so hardware tests are still needed. Don't try to prove the whole app, the interface or calls into Windows.

## Commands

| Task | Command |
|---|---|
| All checks that need no scanner (run before finishing any story) | `pwsh -NoProfile -File check.ps1` |
| Read-only scanner tests | `cargo test -p device --test hardware -- --ignored --test-threads=1` |
| Find the scanner | `cargo run -p cli -- info` |
| Read the calibration | `cargo run -p cli -- calibration` |
| Show the scanner's temperature (laser stays off) | `cargo run -p cli -- temperature` |
| List video formats (laser stays off) | `cargo run -p cli -- formats` |
| Measure, save images or record (**laser on**) | `cargo run --release -p cli -- speed`, `grab` or `record`, with `--allow-laser` |
| Save Full-field HD frames with depth (**light on**, story H-01) | `cargo run --release -p cli -- depth-frame <new folder> --allow-laser`, with `--brightness` 1 to 10 (high for dark objects), `--count`, `--small` for 800x600 video, or `--color` to also save coloured points |
| Scan a full turn in HD with colour (**light on, the table moves**, story H-03) | `cargo run --release -p cli -- turn-scan <new folder> --allow-laser`, with `--brightness` 1 to 10, `--stops`, or `--only 3` for a short test |
| Join the shots of a turn-scan again | `cargo run --release -p cli -- turn-join <folder>` |
| Make 3D points from a recording | `cargo run --release -p cli -- points <folder> --board <board images> --save scans/x.ply` |
| Measure flatness on the board images | `cargo run --release -p cli -- board <folder>` |
| Measure the calibration board's dot spacing | `cargo run --release -p cli -- dots <folder>` |
| Measure the markers in a recording | `cargo run --release -p cli -- markers <folder>`, with `--diameter <mm>` if they are not 6 mm |
| Follow a turntable or the scanner by its markers | `cargo run --release -p cli -- track <folder>` |
| Join a turntable recording into one cloud | `cargo run --release -p cli -- scan <folder> --board <board images> --save scans/x.ply` |
| Colour a laser turn with the photos of a turn-scan (the object must not move on the plate in between) | `cargo run --release -p cli -- scan <laser recording> --photos <turn-scan folder> --save scans/x.ply` |
| Fit a scan of a moved object to another one by its shape | `cargo run --release -p cli -- align <fixed.ply> <moved.ply> --save scans/both.ply` |
| Keep the scans of one part together (each new scan is aligned) | `cargo run --release -p cli -- part add <part folder> <scan.ply>`, or `part list` and `part remove <part folder> <name>` |
| List every place where a scan of a symmetric part fits, and choose one (it waits in the part after `part add`) | `cargo run --release -p cli -- part place <part folder> <name>`, then with `--number 1` |
| Merge a part's scans into one clean body, `combined.ply`, or change its point spacing | `cargo run --release -p cli -- part merge <part folder> --spacing 0.5`, with `--delete` to undo it |
| Show the turntable's version and position (nothing moves) | `cargo run -p cli -- turntable info` |
| Move the turntable (**it moves**) | `cargo run -p cli -- turntable`, with `turn <degrees>`, `back`, `tilt <degrees>`, `level` or `stop` |
| Give a part its own origin: largest flat face down, zero under its middle or on its round axis | `cargo run --release -p cli -- part origin <part folder>`, with `--reset` to undo it |
| Put faces of a part on the coordinate planes, or use the planes it is symmetric about | `cargo run --release -p cli -- part origin <part folder> --first bottom=<x,y,z> --second front=<x,y,z>`, or `--symmetry --standing` |
| Open the window with the 3D view | `cargo run --release -p app`, optionally with a PLY file, a part folder or a recording to play. New parts are saved in `projects/`, which is not in Git. **Laser on** if "Scanner" is chosen and started |
| Play a recording | `cargo run --release -p cli -- replay <folder>` |
| Build and pack a release on this PC, without publishing (needs `cargo-about` and Inno Setup) | `pwsh -NoProfile -File packaging/package.ps1` |
| Rehearse a release on GitHub, without publishing | `gh workflow run release.yml --ref main` |
| Publish a release (**public: ask the user first**) | Push a version tag, see [docs/RELEASING.md](docs/RELEASING.md) |
