use fusion::{CloudPoint, write_ply};
use nalgebra::{Translation3, UnitQuaternion};
use tempfile::TempDir;

use super::*;

/// An uneven lump that looks different from every side.
fn lump() -> Vec<CloudPoint> {
    let mut points = Vec::new();
    for row in 0..200 {
        let polar = (f64::from(row) + 0.5) / 200.0 * std::f64::consts::PI;
        let count = (400.0 * polar.sin()).ceil() as i32;
        for column in 0..count {
            let around = f64::from(column) / f64::from(count) * std::f64::consts::TAU;
            let d = Vector3::new(
                polar.sin() * around.cos(),
                polar.sin() * around.sin(),
                polar.cos(),
            );
            let bumps = 2.5 * (3.0 * d.x + 1.0).sin() * (2.0 * d.y).cos()
                + 2.0 * (4.0 * d.z + 2.0 * d.x).sin()
                + 1.5 * (5.0 * d.y + 0.5).sin();
            points.push(CloudPoint {
                position: Point3::from(d * (20.0 + bumps)).cast(),
                frame: 0,
                distance: 0.0,
                to_scanner: d.cast(),
            });
        }
    }
    points
}

/// Uneven places around the lump.
fn markers() -> Vec<Point3<f32>> {
    let marker = |i: i32| {
        let (angle, reach) = (f64::from(i) * 2.4, 35.0 + f64::from(i * i % 37));
        Point3::new(reach * angle.cos(), reach * angle.sin(), -25.0).cast()
    };
    (0..20).map(marker).collect()
}

fn motion(turn: [f64; 3], shift: [f64; 3]) -> Isometry3<f64> {
    Translation3::from(shift) * UnitQuaternion::from_scaled_axis(turn.into())
}

struct Desk {
    folder: TempDir,
}

impl Desk {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn part(&self) -> PathBuf {
        self.folder.path().join("part")
    }

    /// A scan of the lump after moving it, and of the plate after moving that.
    fn scan(&self, name: &str, lump_at: Isometry3<f64>, plate_at: Isometry3<f64>) -> PathBuf {
        let path = self.folder.path().join(format!("{name}.ply"));
        let (lump_at, plate_at) = (lump_at.cast::<f32>(), plate_at.cast::<f32>());
        let mut points = lump();
        for point in &mut points {
            point.position = lump_at * point.position;
            point.to_scanner = lump_at * point.to_scanner;
        }
        let markers: Vec<_> = markers().iter().map(|m| plate_at * m).collect();
        write_ply(&path, &points, &markers).unwrap();
        path
    }
}

/// The largest distance from the lump itself, in millimetres.
fn error(found: &Isometry3<f64>, scanned_at: &Isometry3<f64>) -> f64 {
    let corners = [Vector3::x(), Vector3::y(), Vector3::z(), -Vector3::x()];
    let corners = corners.map(|c| Point3::from(c * 20.0));
    let errors = corners.map(|c| (found * (scanned_at * c) - c).norm());
    errors.into_iter().fold(0.0, f64::max)
}

#[test]
fn a_moved_and_a_turned_scan_reopen_the_same() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let turned = motion([0.0, 0.0, 1.2], [9.0, -4.0, 0.0]);
    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let mut part = Part::new(&desk.part());
    let first = desk.scan("first", rest, rest);
    assert_eq!(part.add(&first, "first").unwrap(), Placed::First);
    // The whole plate was turned, so the markers show the place.
    let second = desk.scan("second", turned, turned);
    let placed = part.add(&second, "second").unwrap();
    assert!(matches!(placed, Placed::ByMarkers(20, _)), "{placed:?}");
    let third = desk.scan("third", lying, rest);
    let placed = part.add(&third, "third").unwrap();
    assert!(matches!(placed, Placed::ByShape(_)), "{placed:?}");

    for (scan, at) in part.scans().iter().zip([rest, turned, lying]) {
        assert!(error(&scan.to_part.0, &at) < 0.02, "{scan:?}");
    }
    assert!(part.rebuild().unwrap().is_none(), "separate until merged");
    let spacing = Spacing::new(0.3).unwrap();
    part.set_merge(Merge { spacing }).unwrap();
    let (path, points) = part.rebuild().unwrap().unwrap();
    // One layer of points on the lump instead of three.
    let count = points.len();
    assert!(count > 0 && count < lump().len(), "{count}");
    assert_eq!(part.merged_body().unwrap().unwrap().points.len(), count);
    for scan in part.placed_scans().unwrap() {
        for (found, truth) in scan.cloud.points.iter().zip(lump()) {
            assert!(
                (found.position - truth.position).norm() < 0.03,
                "{}",
                scan.name
            );
        }
    }
    let before = fs::read(&path).unwrap();

    let reopened = Part::open(&desk.part()).unwrap();
    assert_eq!(reopened.tree, part.tree);
    reopened.rebuild().unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    for (scan, original) in reopened.scans().iter().zip([first, second, third]) {
        let copy = fs::read(reopened.scan_path(scan)).unwrap();
        assert_eq!(copy, fs::read(original).unwrap(), "never changed");
    }
}

#[test]
fn markers_are_not_trusted_after_the_part_was_moved_on_the_plate() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut part = Part::new(&desk.part());
    let first = desk.scan("first", rest, rest);
    part.add(&first, "first").unwrap();
    // The lump moved, but the plate did not. A small nudge counts too.
    let far = motion([0.0, 0.0, 0.5], [30.0, 0.0, 0.0]);
    let nudged = motion([0.0, 0.0, 0.02], [0.3, 0.0, 0.0]);
    for (name, at) in [("far", far), ("nudged", nudged)] {
        let placed = part.add(&desk.scan(name, at, rest), name).unwrap();
        assert!(matches!(placed, Placed::ByShape(_)), "{placed:?}");
        let scan = part.scans().last().unwrap();
        assert!(error(&scan.to_part.0, &at) < 0.02, "{scan:?}");
    }
    // The same markers were seen with the part in three places. The shape
    // shows which one is meant.
    let again = desk.scan("again", far, rest);
    let placed = part.add(&again, "again").unwrap();
    assert!(matches!(placed, Placed::ByMarkers(20, _)), "{placed:?}");
    let setups: Vec<_> = part.scans().iter().map(|s| s.setup).collect();
    assert_eq!(setups, [1, 2, 3, 2]);
}

#[test]
fn scans_joined_by_markers_are_balanced_as_one() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let side = motion([-0.9, 0.0, 0.7], [-4.0, 2.0, 25.0]);
    let mut part = Part::new(&desk.part());
    for (name, at) in [("one", rest), ("two", lying), ("three", lying)] {
        part.add(&desk.scan(name, at, rest), name).unwrap();
    }
    assert_eq!(part.scans()[1].setup, part.scans()[2].setup);
    let nudge = motion([0.002, 0.0, 0.0], [0.05, 0.05, 0.0]);
    for scan in &mut part.tree.scans[1..] {
        scan.to_part.0 = nudge * scan.to_part.0;
    }
    let between = |part: &Part| part.scans()[1].to_part.0.inverse() * part.scans()[2].to_part.0;
    let before = between(&part);
    part.add(&desk.scan("four", side, rest), "four").unwrap();
    assert!((between(&part).to_homogeneous() - before.to_homogeneous()).amax() < 1e-9);
    for (scan, at) in part.scans().iter().zip([rest, lying, lying, side]) {
        assert!(error(&scan.to_part.0, &at) < 0.02, "{scan:?}");
    }
}

#[test]
fn a_part_with_positions_becomes_one_list() {
    let desk = Desk::new();
    let folder = desk.part();
    fs::create_dir(&folder).unwrap();
    let old = r#"
version = 1
next_file = 1001

[merge]
spacing = 0.5

[[position]]
name = "standing"
to_part = { turn = [0.0, 0.0, 0.0, 1.0], shift = [1.0, 0.0, 0.0] }

[[position.scan]]
name = "a"
file = "001.ply"
to_position = { turn = [0.0, 0.0, 0.0, 1.0], shift = [0.0, 0.0, 0.0] }

[[position.scan]]
name = "d"
file = "1000.ply"
to_position = { turn = [0.0, 0.0, 0.0, 1.0], shift = [0.0, 2.0, 0.0] }

[[position]]
name = "lying"
to_part = { turn = [0.0, 0.0, 1.0, 0.0], shift = [0.0, 0.0, 5.0] }

[[position.scan]]
name = "b"
file = "002.ply"
to_position = { turn = [0.0, 0.0, 0.0, 1.0], shift = [3.0, 0.0, 0.0] }

[[position.scan]]
name = "c"
file = "999.ply"
to_position = { turn = [0.0, 0.0, 0.0, 1.0], shift = [0.0, 0.0, 0.0] }
"#;
    fs::write(folder.join(TREE_FILE), old).unwrap();
    let mut part = Part::open(&folder).unwrap();
    let scans: Vec<_> = part.scans().iter().map(|s| (&*s.name, s.setup)).collect();
    assert_eq!(scans, [("a", 1), ("b", 2), ("c", 2), ("d", 1)]);
    let places = part.scans().iter().map(|s| s.to_part.0 * Point3::origin());
    let expected = [
        [1.0, 0.0, 0.0],
        [-3.0, 0.0, 5.0],
        [0.0, 0.0, 5.0],
        [1.0, 2.0, 0.0],
    ];
    for (place, expected) in places.zip(expected) {
        assert!((place - Point3::from(expected)).norm() < 1e-12, "{place}");
    }
    let saved = fs::read_to_string(folder.join(TREE_FILE)).unwrap();
    assert_eq!(saved, old, "opening changes nothing");

    let spacing = Spacing::new(0.4).unwrap();
    part.set_merge(Merge { spacing }).unwrap();
    assert_eq!(Part::open(&folder).unwrap().tree, part.tree);
}

#[test]
fn clicked_points_place_a_scan_that_shares_little() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let mut part = Part::new(&desk.part());
    let keep = |path: &Path, is_kept: &dyn Fn(f32) -> bool, at: Isometry3<f64>| {
        let points = lump().into_iter().filter(|p| is_kept(p.position.z));
        let at = at.cast::<f32>();
        let points = points.map(|p| CloudPoint {
            position: at * p.position,
            to_scanner: at * p.to_scanner,
            ..p
        });
        write_ply(path, &points.collect::<Vec<_>>(), &[]).unwrap();
    };
    let [upper, lower] = ["upper", "lower"].map(|n| desk.folder.path().join(n));
    keep(&upper, &|z| z > -4.0, rest);
    keep(&lower, &|z| z < 5.0, lying);
    part.add(&upper, "upper").unwrap();
    let result = part.add(&lower, "lower").unwrap();
    assert!(matches!(result, Placed::Waiting(_)), "{result:?}");
    let (_, lower) = part.waiting().remove(0);

    let middle = lump().into_iter().filter(|p| p.position.z.abs() < 2.0);
    let middle: Vec<_> = middle.map(|p| p.position.cast::<f64>()).collect();
    let matches = [0, 30, 65].map(|share| {
        let place = middle[middle.len() * share / 100];
        [lying * place + Vector3::new(0.5, -0.6, 0.4), place]
    });
    let placed = part.add_by_points(&lower, "lower", &matches);
    assert!(matches!(placed, Ok(Placed::ByPoints(_))), "{placed:?}");
    assert!(error(&part.scans()[1].to_part.0, &lying) < 0.05);
}

#[test]
fn a_new_scan_corrects_the_ones_before() {
    let desk = Desk::new();
    let mut part = Part::new(&desk.part());
    let places = [
        Isometry3::identity(),
        motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]),
        motion([-0.9, 0.0, 0.7], [-4.0, 2.0, 25.0]),
    ];
    let names = ["one", "two", "three"];
    for (name, at) in names.iter().zip(places).take(2) {
        let scan = desk.scan(name, at, Isometry3::identity());
        part.add(&scan, name).unwrap();
    }
    // As if the second one had been placed badly.
    let nudge = motion([0.002, 0.0, 0.0], [0.05, 0.05, 0.0]);
    part.tree.scans[1].to_part.0 = nudge * part.tree.scans[1].to_part.0;
    let scan = desk.scan("three", places[2], Isometry3::identity());
    part.add(&scan, "three").unwrap();
    for (scan, at) in part.scans().iter().zip(places) {
        assert!(error(&scan.to_part.0, &at) < 0.02, "{scan:?}");
    }
}

#[test]
fn only_useful_spacings_are_accepted() {
    for bad in [0.0, 0.04, 5.1, -0.2, f32::NAN, f32::INFINITY] {
        assert_eq!(Spacing::new(bad), None);
    }
    assert_eq!(Spacing::new(0.2), Some(Spacing::default()));
}

#[test]
fn removing_keeps_the_file_and_the_other_places() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let mut part = Part::new(&desk.part());
    let first = desk.scan("first", rest, rest);
    part.add(&first, "first").unwrap();
    let second = desk.scan("second", lying, rest);
    part.add(&second, "second").unwrap();
    let place = part.tree.scans[1].to_part;

    assert!(matches!(
        part.remove(&["other".to_owned()], false),
        Err(PartError::NoScan(_))
    ));
    let removed = part.remove(&["first".to_owned()], false).unwrap().remove(0);
    assert_eq!(fs::read(removed).unwrap(), fs::read(&first).unwrap());
    let mut part = Part::open(&desk.part()).unwrap();
    assert_eq!(part.scans().len(), 1);
    assert_eq!(part.scans()[0].to_part, place);

    // The name is free again, but the file name is not.
    part.add(&first, "first").unwrap();
    let files: Vec<_> = part.scans().iter().map(|s| s.file.clone()).collect();
    assert_eq!(files, ["002.ply", "003.ply"]);
    part.remove(&["first".to_owned()], false).unwrap();
    part.remove(&["second".to_owned()], false).unwrap();
    assert!(part.rebuild().unwrap().is_none());
}

#[test]
fn removes_several_scans_with_the_merge_or_none() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut part = Part::new(&desk.part());
    for name in ["one", "two", "three"] {
        let scan = desk.scan(name, rest, rest);
        part.add(&scan, name).unwrap();
    }
    part.set_merge(Merge::default()).unwrap();
    part.rebuild().unwrap();
    let names = |names: [&str; 2]| names.map(str::to_owned);

    let wrong = part.remove(&names(["one", "other"]), true);
    assert!(matches!(wrong, Err(PartError::NoScan(name)) if name == "other"));
    assert_eq!(part.scans().len(), 3, "all or none");
    assert_eq!(part.merge(), Some(Merge::default()));

    let removed = part.remove(&names(["one", "three"]), true).unwrap();
    assert_eq!(removed.len(), 2);
    assert!(removed.iter().all(|file| file.exists()));
    let part = Part::open(&desk.part()).unwrap();
    let left: Vec<_> = part.scans().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(left, ["two"]);
    assert_eq!(part.merge(), None);
}

#[test]
fn explains_what_is_wrong() {
    let desk = Desk::new();
    let folder = desk.part();
    let open = || Part::open(&folder).err().unwrap();
    assert!(matches!(open(), PartError::NoPart(_)));

    let mut part = Part::new(&folder);
    let scan = desk.scan("scan", Isometry3::identity(), Isometry3::identity());
    let missing = desk.folder.path().join("missing.ply");
    assert!(matches!(
        part.add(&missing, "a"),
        Err(PartError::Scan { .. })
    ));
    assert!(matches!(part.add(&scan, " "), Err(PartError::NoName)));
    part.add(&scan, "a").unwrap();
    assert!(matches!(part.add(&scan, "a"), Err(PartError::NameTaken(_))));

    let path = folder.join(TREE_FILE);
    let good = fs::read_to_string(&path).unwrap();
    for bad in [
        good.replace("turn = [0.0", "turn = [0.5"),
        good.replace("[[scan]]", "[[scan"),
    ] {
        assert_ne!(bad, good);
        fs::write(&path, bad).unwrap();
        assert!(matches!(open(), PartError::Damaged { .. }));
    }
    fs::write(&path, good.replace("version = 2", "version = 4")).unwrap();
    assert!(matches!(open(), PartError::Newer));
}

/// A block in the pose `at`, 30 x 20 x 10 mm.
fn block(desk: &Desk, at: Isometry3<f64>) -> PathBuf {
    let half = Vector3::new(15.0, 10.0, 5.0);
    let mut points = Vec::new();
    for (axis, sign) in (0..3).flat_map(|axis| [(axis, 1.0), (axis, -1.0)]) {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let steps = |axis: usize| (half[axis] / 0.15) as i32;
        for (i, j) in
            (-steps(a)..=steps(a)).flat_map(|i| (-steps(b)..=steps(b)).map(move |j| (i, j)))
        {
            let mut place = Vector3::zeros();
            place[axis] = sign * half[axis];
            place[a] = f64::from(i) * 0.15;
            place[b] = f64::from(j) * 0.15;
            let mut outwards = Vector3::zeros();
            outwards[axis] = sign;
            points.push(CloudPoint {
                position: (at * Point3::from(place)).cast(),
                frame: 0,
                distance: 0.0,
                to_scanner: (at * outwards).cast(),
            });
        }
    }
    let path = desk.folder.path().join("block.ply");
    write_ply(&path, &points, &[]).unwrap();
    path
}

#[test]
fn a_part_gets_its_own_axes_and_loses_them_again() {
    let desk = Desk::new();
    let mut part = Part::new(&desk.part());
    assert!(matches!(part.align_axes(), Err(PartError::Empty)));
    let scan = block(&desk, motion([0.5, 0.2, 0.9], [40.0, 3.0, 25.0]));
    part.add(&scan, "scan").unwrap();
    let to_part = part.scans()[0].to_part;

    part.align_axes().unwrap();
    let mut part = Part::open(&desk.part()).unwrap();
    assert!(part.own_axes().is_some());
    assert_eq!(part.scans()[0].to_part, to_part);
    part.set_merge(Merge::default()).unwrap();
    let combined = part.rebuild().unwrap().unwrap().1;
    let combined: Vec<_> = combined.iter().map(|p| p.position).collect();
    let shown = &part.placed_scans().unwrap()[0].cloud.points;
    let shown: Vec<_> = shown.iter().map(|p| p.position).collect();
    for points in [&combined, &shown] {
        for (axis, expected) in [[-15.0, 15.0], [-10.0, 10.0], [0.0, 10.0]]
            .iter()
            .enumerate()
        {
            let places = points.iter().map(|p| p[axis]);
            let low = places.clone().fold(f32::MAX, f32::min);
            let high = places.fold(f32::MIN, f32::max);
            assert!((low - expected[0]).abs() < 0.1, "{axis} {low}");
            assert!((high - expected[1]).abs() < 0.1, "{axis} {high}");
        }
    }

    part.reset_axes().unwrap();
    assert_eq!(Part::open(&desk.part()).unwrap().own_axes(), None);
    part.align_axes().unwrap();
    part.remove(&["scan".to_owned()], false).unwrap();
    assert_eq!(part.own_axes(), None, "another part could come next");
}

#[test]
fn faces_chosen_on_the_shown_part_lie_on_the_planes() {
    let desk = Desk::new();
    let mut part = Part::new(&desk.part());
    let pose = motion([0.5, 0.2, 0.9], [40.0, 3.0, 25.0]);
    part.add(&block(&desk, pose), "scan").unwrap();
    // The end of the block, and one of its sides.
    let ends = |shown: Isometry3<f64>| {
        let face = |place: [f64; 3], side| ChosenFace {
            place: shown * Point3::from(place),
            side,
        };
        FaceOrigin {
            first: face([-15.0, 2.0, 1.0], FaceSide::Bottom),
            second: Some(face([3.0, -10.0, 1.0], FaceSide::Front)),
            zero: Zero::Middle,
        }
    };
    // Along the axes of the first scan, and then again from there.
    let mut shown = pose;
    for _ in 0..2 {
        let found = part.origin_from_faces(&ends(shown)).unwrap();
        shown = found.motion * shown;
        let end = shown * Point3::new(-15.0, 0.0, 0.0);
        assert!(end.coords.norm() < 0.02, "{end}");
        assert!((shown * Vector3::x() - Vector3::z()).norm() < 0.002);
        assert!((shown * Vector3::y() - Vector3::y()).norm() < 0.002);
        let saved = Part::open(&desk.part()).unwrap().own_axes().unwrap();
        assert!(error(&(saved * pose), &shown.inverse()) < 0.02);
    }

    let mut wrong = ends(shown);
    wrong.first.place.z += 20.0;
    let before = part.own_axes();
    let refused = part.origin_from_faces(&wrong);
    assert!(matches!(
        refused,
        Err(PartError::NotOnFaces(FaceError::NotOnSurface(1)))
    ));
    assert_eq!(part.own_axes(), before);
}

#[test]
fn scans_can_be_added_after_the_part_got_its_own_axes() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut part = Part::new(&desk.part());
    let first = desk.scan("first", rest, rest);
    part.add(&first, "first").unwrap();
    part.align_axes().unwrap();
    let to_axes = part.tree.to_axes();

    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let second = desk.scan("second", lying, rest);
    part.add(&second, "second").unwrap();
    // Clicked where the window shows the part, which is along its own axes.
    let places = lump();
    let matches = [100, 9000, 20_000].map(|i| {
        let place: Point3<f64> = places[i].position.cast();
        [lying * place, to_axes * place]
    });
    part.add_by_points(&second, "third", &matches).unwrap();
    for scan in &part.scans()[1..] {
        assert!(error(&scan.to_part.0, &lying) < 0.02, "{scan:?}");
    }
    assert_eq!(part.tree.to_axes(), to_axes, "zero stays where it is");
}

#[test]
fn a_deleted_merge_leaves_the_scans_and_stays_deleted() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut part = Part::new(&desk.part());
    let nothing = part.set_merge(Merge::default());
    assert!(matches!(nothing, Err(PartError::Empty)));
    let scan = desk.scan("scan", rest, rest);
    part.add(&scan, "scan").unwrap();
    part.set_merge(Merge::default()).unwrap();
    let (path, _) = part.rebuild().unwrap().unwrap();

    part.delete_merge().unwrap();
    assert!(!path.exists());
    let part = Part::open(&desk.part()).unwrap();
    assert_eq!(part.merge(), None);
    assert_eq!(part.placed_scans().unwrap().len(), 1);
}

#[test]
fn nothing_is_merged_after_the_last_scan_is_gone() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut part = Part::new(&desk.part());
    for name in ["one", "two"] {
        let scan = desk.scan(name, rest, rest);
        part.add(&scan, name).unwrap();
    }
    part.set_merge(Merge::default()).unwrap();
    part.remove(&["one".to_owned()], false).unwrap();
    assert_eq!(part.merge(), Some(Merge::default()));
    part.remove(&["two".to_owned()], false).unwrap();
    assert_eq!(part.merge(), None);
}

#[test]
fn a_part_from_before_the_merge_feature_is_still_merged() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut part = Part::new(&desk.part());
    let scan = desk.scan("scan", rest, rest);
    part.add(&scan, "scan").unwrap();
    fs::copy(&scan, desk.part().join(COMBINED_FILE)).unwrap();
    let part = Part::open(&desk.part()).unwrap();
    assert_eq!(part.merge(), Some(Merge::default()));
}

/// What a scanner sees of a square bar that stands on the plate, with its markers.
fn save_bar(path: &Path, at: Isometry3<f64>) {
    let steps = |length: f32| (0..=(length / 0.4) as i16).map(|i| f32::from(i) * 0.4);
    let mut points = Vec::new();
    let mut add = |position: [f32; 3], to_scanner: Vector3<f32>| {
        let (position, to_scanner) = (Point3::from(position), to_scanner);
        let at = at.cast::<f32>();
        points.push(CloudPoint {
            position: at * position,
            frame: 0,
            distance: 0.0,
            to_scanner: at * to_scanner,
        });
    };
    for x in steps(20.0).map(|x| x - 10.0) {
        for y in steps(20.0).map(|y| y - 10.0) {
            add([x, y, 40.0], Vector3::z());
        }
        for z in steps(39.0).map(|z| z + 1.0) {
            add([x, -10.0, z], -Vector3::y());
            add([x, 10.0, z], Vector3::y());
            add([-10.0, x, z], -Vector3::x());
            add([10.0, x, z], Vector3::x());
        }
    }
    let on_plate = |m: Point3<f32>| at.cast() * Point3::new(m.x, m.y, 0.0);
    // Others than in the scan before, so that they don't join the two.
    let markers = markers().into_iter().map(on_plate).take(8);
    write_ply(path, &points, &markers.collect::<Vec<_>>()).unwrap();
}

/// The bug report: an aluminium profile, scanned standing on either end, was not
/// kept at all.
#[test]
fn a_part_that_fits_in_several_places_waits_until_one_is_chosen() {
    let desk = Desk::new();
    let [first, second] = ["first", "second"].map(|n| desk.folder.path().join(n));
    save_bar(&first, Isometry3::identity());
    save_bar(&second, motion([0.0, 0.0, 0.4], [7.0, -4.0, 0.0]));
    let mut part = Part::new(&desk.part());
    part.add(&first, "first").unwrap();
    assert_eq!(part.tree.version(), 2, "older versions can read it");
    // The plate has the same markers, but the bar was moved on it.
    let mut cloud = read(&second).unwrap();
    cloud.markers.rotate_left(1);
    cloud.markers.iter_mut().for_each(|m| m.x *= 1.3);
    write_ply(&second, &cloud.points, &cloud.markers).unwrap();

    let placed = part.add(&second, "second").unwrap();
    assert!(matches!(placed, Placed::Waiting(_)), "{placed:?}");
    let mut part = Part::open(&desk.part()).unwrap();
    assert_eq!(part.scans().len(), 1, "not among those with a place");
    assert_eq!(part.placed_scans().unwrap().len(), 1);
    let again = part.add(&second, "second");
    assert!(matches!(again, Err(PartError::NameTaken(_))), "{again:?}");
    let (name, copy) = part.waiting().remove(0);
    assert_eq!(name, "second");
    // Still uncertain, and it still waits.
    assert!(matches!(
        part.add(&copy, &name),
        Err(PartError::NotAligned(_))
    ));

    let places = part.places(&cloud).unwrap();
    assert_eq!(places.len(), 8);
    assert_eq!(places[0].stance, Stance::TurnedOver);
    let placed = part.add_at(&copy, &name, &places[0].fit.motion).unwrap();
    assert!(matches!(placed, Placed::Chosen(_)), "{placed:?}");
    assert!(part.waiting().is_empty());
    let part = Part::open(&desk.part()).unwrap();
    let place = part.scans()[1].to_part.0;
    assert!(
        (place.inverse() * places[0].fit.motion)
            .translation
            .vector
            .norm()
            < 1e-9
    );
    assert_eq!(fs::read_dir(desk.part().join("scans")).unwrap().count(), 2);
}

#[test]
fn rough_clicks_choose_one_of_the_places() {
    let desk = Desk::new();
    let [first, second] = ["first", "second"].map(|n| desk.folder.path().join(n));
    save_bar(&first, Isometry3::identity());
    save_bar(&second, Isometry3::identity());
    let mut part = Part::new(&desk.part());
    part.add(&first, "first").unwrap();
    let over = motion([std::f64::consts::PI, 0.0, 0.0], [0.0, 0.0, 40.0]);
    let corners = [[10.0, -10.0, 5.0], [10.0, 10.0, 35.0], [-10.0, 10.0, 5.0]];
    let slips = [[0.0, 5.0, 3.0], [0.0, -4.0, -4.0], [3.0, 0.0, 6.0]];
    let matches = [0, 1, 2].map(|i| {
        let corner = Point3::from(corners[i]);
        [corner, over * corner + Vector3::from(slips[i])]
    });
    let placed = part.add_by_points(&second, "second", &matches).unwrap();
    assert!(matches!(placed, Placed::ByPoints(_)), "{placed:?}");
    let found = part.scans()[1].to_part.0;
    let far = Point3::new(10.0, 10.0, 40.0);
    assert!((found * far - over * far).norm() < 0.1, "{found}");
}

#[test]
fn a_waiting_scan_can_be_taken_out() {
    let desk = Desk::new();
    let [first, second] = ["first", "second"].map(|n| desk.folder.path().join(n));
    save_bar(&first, Isometry3::identity());
    save_bar(&second, motion([0.0, 0.0, 0.4], [7.0, -4.0, 9.0]));
    let mut part = Part::new(&desk.part());
    part.add(&first, "first").unwrap();
    let mut cloud = read(&second).unwrap();
    cloud.markers.clear();
    write_ply(&second, &cloud.points, &[]).unwrap();
    let placed = part.add(&second, "second").unwrap();
    assert!(matches!(placed, Placed::Waiting(_)), "{placed:?}");
    let kept = part.remove(&["second".to_owned()], false).unwrap();
    assert!(kept[0].is_file());
    assert!(part.waiting().is_empty());
    assert_eq!(part.scans().len(), 1);
}
