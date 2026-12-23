# Code of others

Our window uses SolidCraft's interface kit, so that it looks and works like
SolidCraft (stories U-10 and U-11). The kit is not on crates.io, so its source is
copied here. We don't change it.

| Folder | What | From | Licence |
|---|---|---|---|
| `solidcraft/` | Interface kit, theme and what they need, with parts of `solidcore` | [SolidCraft](https://github.com/tangency-labs/solidcraft) 0.70.0, commit `47aabcd0` | MIT or Apache 2.0; `solidcore` Apache 2.0 |
| `egui/` | egui and eframe 0.38.1 with SolidCraft's changes | `vendor/egui` of the same commit | MIT or Apache 2.0 |
| `winit/` | winit 0.30.13 with SolidCraft's changes | `vendor/winit` of the same commit | Apache 2.0 |

The typefaces in `crates/app/fonts/` are IBM Plex, under the SIL Open Font
Licence.

- **Left out:** tests, examples and benchmarks with their dependencies, and all
  crates that the kit doesn't need. The `Cargo.toml` files are shortened to match.
- **Not allowed:** SolidCraft's name, logo, app icon and interface icons are under
  its own brand licence, for use in SolidCraft only. None of them are here. We
  drew our own icons, in `crates/app/src/look/icons.rs`.
- `ATTRIBUTION.md` and `NOTICE` are SolidCraft's own and also name files that are
  not here.
- **Updating:** copy the same folders from a newer version, shorten the
  `Cargo.toml` files again, and check that `wgpu` stays at the version in
  `docs/TECH_STACK.md`.
- `check.ps1` builds this code but doesn't format or lint it.
