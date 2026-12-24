//! Checks that every crate uses only what `docs/ARCHITECTURE.md` allows
//! (story S-05). Change the table there and here together.

#![allow(clippy::unwrap_used)]

use std::process::Command;

use serde_json::Value;

/// Each crate with the crates of ours that it may use.
const ALLOWED: &[(&str, &[&str])] = &[
    // Basics
    ("calibration", &[]),
    ("device-api", &["calibration"]),
    ("fusion", &[]),
    // Measuring
    ("recon", &["calibration"]),
    ("tracking", &["calibration", "recon"]),
    ("alignment", &["recon"]),
    ("turntable", &[]),
    ("update", &[]),
    // Adapters
    ("device", &["calibration", "device-api"]),
    ("turntable-bluetooth", &["turntable"]),
    ("update-web", &["update"]),
    // Data on disk
    ("part", &["alignment", "fusion", "tracking"]),
    ("recording", &["device-api"]),
    // Scan process
    (
        "scanning",
        &[
            "calibration",
            "device-api",
            "fusion",
            "recon",
            "recording",
            "tracking",
        ],
    ),
    // Use cases
    (
        "engine",
        &[
            "device-api",
            "fusion",
            "part",
            "recording",
            "scanning",
            "turntable",
            "update",
        ],
    ),
    // Programs
    (
        "app",
        &[
            "device",
            "device-api",
            "engine",
            "fusion",
            "part",
            "recording",
            "scanning",
            "turntable",
            "turntable-bluetooth",
            "update",
            "update-web",
        ],
    ),
    (
        "cli",
        &[
            "alignment",
            "calibration",
            "device",
            "device-api",
            "engine",
            "fusion",
            "part",
            "recon",
            "recording",
            "scanning",
            "tracking",
            "turntable",
            "turntable-bluetooth",
        ],
    ),
    // This check
    ("layers", &[]),
];

/// Libraries that reach hardware, and the crates that may use them.
const HARDWARE: (&[&str], &[&str]) = (&["hidapi", "windows"], &["device", "turntable-bluetooth"]);

/// Libraries that draw, and the crates that may use them. SolidCraft's kit
/// counts too.
const INTERFACE: (&[&str], &[&str]) = (
    &["eframe", "egui", "egui-wgpu", "egui-winit", "wgpu", "winit"],
    &["app"],
);
const KIT: &str = "solidcraft-";

/// Uses from before the architecture was decided. This list may only get
/// shorter.
const GAPS: &[(&str, &str)] = &[];

/// Which crate uses which other one, also only in its tests.
type Use = (String, String);

fn workspace() -> (Vec<String>, Vec<Use>) {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version=1", "--offline"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let name = |value: &Value| value["name"].as_str().unwrap().to_owned();
    let packages = metadata["packages"].as_array().unwrap();
    let uses = packages.iter().flat_map(|package| {
        let dependencies = package["dependencies"].as_array().unwrap();
        dependencies.iter().map(move |d| (name(package), name(d)))
    });
    (packages.iter().map(name).collect(), uses.collect())
}

fn is_allowed(user: &str, used: &str, crates: &[String]) -> bool {
    if HARDWARE.0.contains(&used) {
        return HARDWARE.1.contains(&user);
    }
    if INTERFACE.0.contains(&used) || used.starts_with(KIT) {
        return INTERFACE.1.contains(&user);
    }
    let is_ours = crates.iter().any(|name| name == used);
    let row = ALLOWED.iter().find(|(name, _)| *name == user);
    !is_ours || row.is_some_and(|(_, allowed)| allowed.contains(&used))
}

fn problems(crates: &[String], uses: &[Use], gaps: &[(&str, &str)]) -> Vec<String> {
    let is_listed = |name: &String| ALLOWED.iter().any(|(listed, _)| listed == name);
    let unknown = crates.iter().filter(|name| !is_listed(name));
    let unknown = unknown.map(|name| format!("{name} has no place in the layers yet"));

    let is_gap = |(user, used): &Use| gaps.contains(&(user, used));
    let wrong = uses
        .iter()
        .filter(|u| !is_allowed(&u.0, &u.1, crates) && !is_gap(u));
    let wrong = wrong.map(|(user, used)| format!("{user} must not use {used}"));

    let is_used = |gap: &(&str, &str)| uses.iter().any(|(a, b)| (&**a, &**b) == *gap);
    let closed = gaps.iter().filter(|gap| !is_used(gap));
    let closed = closed.map(|(user, used)| {
        format!("{user} no longer uses {used}: remove it from GAPS and from the document")
    });
    unknown.chain(wrong).chain(closed).collect()
}

#[test]
fn every_crate_keeps_to_its_layer() {
    let (crates, uses) = workspace();
    let problems = problems(&crates, &uses, GAPS);
    assert!(
        problems.is_empty(),
        "see docs/ARCHITECTURE.md:\n{}",
        problems.join("\n")
    );
}

#[test]
fn wrong_uses_are_found() {
    let crates = ["app", "device", "fusion", "scanning"].map(String::from);
    let check = |user: &str, used: &str, gaps: &[(&str, &str)]| {
        problems(&crates, &[(user.into(), used.into())], gaps)
    };
    assert_eq!(
        check("fusion", "scanning", &[]),
        ["fusion must not use scanning"]
    );
    assert_eq!(
        check("scanning", "hidapi", &[]),
        ["scanning must not use hidapi"]
    );
    assert_eq!(
        check("scanning", "egui", &[]),
        ["scanning must not use egui"]
    );
    assert_eq!(check("fusion", "solidcraft-theme", &[]).len(), 1);
    for (user, used) in [
        ("scanning", "fusion"),
        ("scanning", "rayon"),
        ("device", "hidapi"),
        ("app", "solidcraft-theme"),
    ] {
        assert!(check(user, used, &[]).is_empty(), "{user} may use {used}");
    }
}

#[test]
fn a_gap_is_accepted_until_it_is_closed() {
    let crates = ["device", "scanning"].map(String::from);
    let gaps = [("scanning", "device")];
    let uses = [("scanning".to_owned(), "device".to_owned())];
    assert!(problems(&crates, &uses, &gaps).is_empty());
    assert_eq!(problems(&crates, &[], &gaps).len(), 1);
}

#[test]
fn a_new_crate_needs_a_place() {
    assert_eq!(problems(&["new".to_owned()], &[], &[]).len(), 1);
}
