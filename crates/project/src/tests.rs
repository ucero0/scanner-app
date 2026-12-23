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

    fn project(&self) -> PathBuf {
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
fn a_tree_of_two_positions_reopens_the_same() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let turned = motion([0.0, 0.0, 1.2], [9.0, -4.0, 0.0]);
    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let mut project = Project::new(&desk.project());
    let first = desk.scan("first", rest, rest);
    assert_eq!(
        project.add(&first, "first", "standing").unwrap(),
        Placed::First
    );
    // The whole plate was turned, so the markers show the place.
    let second = desk.scan("second", turned, turned);
    let placed = project.add(&second, "second", "standing").unwrap();
    assert!(matches!(placed, Placed::ByMarkers(20, _)), "{placed:?}");
    let third = desk.scan("third", lying, rest);
    let placed = project.add(&third, "third", "lying").unwrap();
    assert!(matches!(placed, Placed::ByShape(_)), "{placed:?}");

    for (scan, at) in project.tree.scans().zip([rest, turned, lying]) {
        assert!(error(&scan.1, &at) < 0.02, "{scan:?}");
    }
    assert!(project.combined().unwrap().is_none());
    let (path, points) = project.combine(Spacing::default()).unwrap();
    // One layer of points on the lump instead of three.
    let count = points.len();
    assert!(count > 0 && count < lump().len(), "{count}");
    assert_eq!(project.combined().unwrap().unwrap().points.len(), count);
    for scan in project.placed_scans().unwrap() {
        for (found, truth) in scan.cloud.points.iter().zip(lump()) {
            assert!(
                (found.position - truth.position).norm() < 0.03,
                "{}",
                scan.name
            );
        }
    }
    let before = fs::read(&path).unwrap();

    let reopened = Project::open(&desk.project()).unwrap();
    assert_eq!(reopened.tree, project.tree);
    reopened.combine(Spacing::default()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    for (scan, original) in reopened.tree.scans().zip([first, second, third]) {
        let copy = fs::read(reopened.scan_path(scan.0)).unwrap();
        assert_eq!(copy, fs::read(original).unwrap(), "never changed");
    }
}

#[test]
fn a_moved_part_is_not_added_to_the_same_position() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut project = Project::new(&desk.project());
    let first = desk.scan("first", rest, rest);
    project.add(&first, "first", "standing").unwrap();
    // The lump moved, but the plate did not. A small nudge counts too.
    let far = desk.scan("far", motion([0.0, 0.0, 0.5], [30.0, 0.0, 0.0]), rest);
    let moved = desk.scan("moved", motion([0.0, 0.0, 0.02], [0.3, 0.0, 0.0]), rest);
    let before = project.tree.clone();
    for scan in [&far, &moved] {
        let result = project.add(scan, "moved", "standing");
        assert!(matches!(result, Err(ProjectError::Moved)), "{result:?}");
        assert_eq!(project.tree, before);
    }
    assert_eq!(Project::open(&desk.project()).unwrap().tree, before);
    assert!(project.add(&moved, "moved", "turned").is_ok());
}

#[test]
fn clicked_points_place_a_scan_that_shares_little() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let mut project = Project::new(&desk.project());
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
    project.add(&upper, "upper", "standing").unwrap();
    let result = project.add(&lower, "lower", "lying");
    assert!(matches!(result, Err(ProjectError::NotAligned(_))));

    let middle = lump().into_iter().filter(|p| p.position.z.abs() < 2.0);
    let middle: Vec<_> = middle.map(|p| p.position.cast::<f64>()).collect();
    let matches = [0, 30, 65].map(|share| {
        let place = middle[middle.len() * share / 100];
        [lying * place + Vector3::new(0.5, -0.6, 0.4), place]
    });
    let result = project.add_by_points(&lower, "lower", "standing", &matches);
    assert!(matches!(result, Err(ProjectError::PositionTaken(_))));
    let placed = project.add_by_points(&lower, "lower", "lying", &matches);
    assert!(matches!(placed, Ok(Placed::ByPoints(_))), "{placed:?}");
    assert!(error(&project.positions()[1].to_part.0, &lying) < 0.05);
}

#[test]
fn a_new_position_corrects_the_ones_before() {
    let desk = Desk::new();
    let mut project = Project::new(&desk.project());
    let places = [
        Isometry3::identity(),
        motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]),
        motion([-0.9, 0.0, 0.7], [-4.0, 2.0, 25.0]),
    ];
    let names = ["one", "two", "three"];
    for (name, at) in names.iter().zip(places).take(2) {
        let scan = desk.scan(name, at, Isometry3::identity());
        project.add(&scan, name, name).unwrap();
    }
    // As if the second one had been placed badly.
    let nudge = motion([0.002, 0.0, 0.0], [0.05, 0.05, 0.0]);
    project.tree.positions[1].to_part.0 = nudge * project.tree.positions[1].to_part.0;
    let scan = desk.scan("three", places[2], Isometry3::identity());
    project.add(&scan, "three", "three").unwrap();
    for (position, at) in project.positions().iter().zip(places) {
        assert!(error(&position.to_part.0, &at) < 0.02, "{position:?}");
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
    let mut project = Project::new(&desk.project());
    let first = desk.scan("first", rest, rest);
    project.add(&first, "first", "standing").unwrap();
    let second = desk.scan("second", lying, rest);
    project.add(&second, "second", "lying").unwrap();
    let place = project.tree.positions[1].to_part;

    assert!(matches!(
        project.remove("other"),
        Err(ProjectError::NoScan(_))
    ));
    let removed = project.remove("first").unwrap();
    assert_eq!(fs::read(removed).unwrap(), fs::read(&first).unwrap());
    let mut project = Project::open(&desk.project()).unwrap();
    assert_eq!(project.positions().len(), 1);
    assert_eq!(project.positions()[0].to_part, place);

    // The name is free again, but the file name is not.
    project.add(&first, "first", "standing").unwrap();
    let files: Vec<_> = project.tree.scans().map(|(s, _)| s.file.clone()).collect();
    assert_eq!(files, ["002.ply", "003.ply"]);
    project.remove("first").unwrap();
    project.remove("second").unwrap();
    assert_eq!(project.combine(Spacing::default()).unwrap().1, []);
}

#[test]
fn explains_what_is_wrong() {
    let desk = Desk::new();
    let folder = desk.project();
    let open = || Project::open(&folder).err().unwrap();
    assert!(matches!(open(), ProjectError::NoProject(_)));

    let mut project = Project::new(&folder);
    let scan = desk.scan("scan", Isometry3::identity(), Isometry3::identity());
    let missing = desk.folder.path().join("missing.ply");
    assert!(matches!(
        project.add(&missing, "a", "standing"),
        Err(ProjectError::Scan { .. })
    ));
    assert!(matches!(
        project.add(&scan, " ", "standing"),
        Err(ProjectError::NoName)
    ));
    project.add(&scan, "a", "standing").unwrap();
    assert!(matches!(
        project.add(&scan, "a", "lying"),
        Err(ProjectError::NameTaken(_))
    ));

    let path = folder.join(TREE_FILE);
    let good = fs::read_to_string(&path).unwrap();
    for bad in [
        good.replace("turn = [0.0", "turn = [0.5"),
        good.replace("[[position]]", "[[position"),
    ] {
        assert_ne!(bad, good);
        fs::write(&path, bad).unwrap();
        assert!(matches!(open(), ProjectError::Damaged { .. }));
    }
    fs::write(&path, good.replace("version = 1", "version = 2")).unwrap();
    assert!(matches!(open(), ProjectError::Newer));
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
    let mut project = Project::new(&desk.project());
    assert!(matches!(project.align_axes(), Err(ProjectError::Empty)));
    let scan = block(&desk, motion([0.5, 0.2, 0.9], [40.0, 3.0, 25.0]));
    project.add(&scan, "scan", "standing").unwrap();
    let to_part = project.positions()[0].to_part;

    project.align_axes().unwrap();
    let mut project = Project::open(&desk.project()).unwrap();
    assert!(project.has_own_axes());
    assert_eq!(project.positions()[0].to_part, to_part);
    let combined = project.combine(Spacing::default()).unwrap().1;
    let combined: Vec<_> = combined.iter().map(|p| p.position).collect();
    let shown = &project.placed_scans().unwrap()[0].cloud.points;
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

    project.reset_axes().unwrap();
    assert!(!Project::open(&desk.project()).unwrap().has_own_axes());
    project.align_axes().unwrap();
    project.remove("scan").unwrap();
    assert!(!project.has_own_axes(), "another part could come next");
}

#[test]
fn scans_can_be_added_after_the_part_got_its_own_axes() {
    let desk = Desk::new();
    let rest = Isometry3::identity();
    let mut project = Project::new(&desk.project());
    let first = desk.scan("first", rest, rest);
    project.add(&first, "first", "standing").unwrap();
    project.align_axes().unwrap();
    let to_axes = project.tree.to_axes();

    let lying = motion([1.5, 0.3, 0.0], [5.0, 8.0, 30.0]);
    let second = desk.scan("second", lying, rest);
    project.add(&second, "second", "lying").unwrap();
    // Clicked where the window shows the part, which is along its own axes.
    let places = lump();
    let matches = [100, 9000, 20_000].map(|i| {
        let place: Point3<f64> = places[i].position.cast();
        [lying * place, to_axes * place]
    });
    project
        .add_by_points(&second, "third", "clicked", &matches)
        .unwrap();
    for position in &project.positions()[1..] {
        assert!(error(&position.to_part.0, &lying) < 0.02, "{position:?}");
    }
    assert_eq!(project.tree.to_axes(), to_axes, "zero stays where it is");
}
