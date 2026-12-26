//! The Origin from Faces card: faces clicked on the part, and the coordinate planes they
//! get onto (story A-13).

use eframe::egui::Ui;
use nalgebra::{Isometry3, Point3};
use part::{ChosenFace, FaceOrigin, FaceSide, Zero};
use solidcraft_ui_kit::{self as ui_kit, Button};

use crate::forms;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZeroChoice {
    Middle,
    Faces,
    Point,
}

impl ZeroChoice {
    const ALL: [Self; 3] = [Self::Middle, Self::Faces, Self::Point];

    fn name(self) -> &'static str {
        match self {
            Self::Middle => "Middle of the Part",
            Self::Faces => "On the Faces",
            Self::Point => "At a Point",
        }
    }

    /// How many places can be clicked, and how many are needed.
    fn places(self) -> (usize, usize) {
        match self {
            Self::Middle => (2, 1),
            Self::Faces => (3, 2),
            Self::Point => (3, 3),
        }
    }
}

pub struct FaceCard {
    /// Along the axes of the first scan, so that they stay on their faces when the
    /// part gets another origin.
    clicked: Vec<Point3<f64>>,
    first: FaceSide,
    second: FaceSide,
    zero: ZeroChoice,
}

impl FaceCard {
    pub fn new() -> Self {
        Self {
            clicked: Vec::new(),
            first: FaceSide::Bottom,
            second: FaceSide::Front,
            zero: ZeroChoice::Middle,
        }
    }

    pub fn forget_places(&mut self) {
        self.clicked.clear();
    }

    /// `to_axes` moves the part from the axes of its first scan to where it is shown.
    /// More places than the form asks for are ignored.
    pub fn click(&mut self, place: Point3<f32>, to_axes: &Isometry3<f64>) {
        let (most, _) = self.zero.places();
        if self.clicked.len() < most {
            self.clicked.push(to_axes.inverse() * place.cast::<f64>());
        }
    }

    /// Where the part is shown, in the order in which they were clicked.
    pub fn places(&self, to_axes: &Isometry3<f64>) -> Vec<Point3<f64>> {
        let (most, _) = self.zero.places();
        let places = self.clicked.iter().take(most);
        places.map(|place| to_axes * place).collect()
    }

    /// `None` until enough places are clicked.
    pub fn origin(&self, to_axes: &Isometry3<f64>) -> Option<FaceOrigin> {
        let places = self.places(to_axes);
        let (_, least) = self.zero.places();
        if places.len() < least {
            return None;
        }
        let face = |index: usize, side| {
            let place = places.get(index).copied();
            place.map(|place| ChosenFace { place, side })
        };
        let third = places.get(2).copied();
        Some(FaceOrigin {
            first: face(0, self.first)?,
            second: face(1, self.second),
            zero: match self.zero {
                ZeroChoice::Middle => Zero::Middle,
                ZeroChoice::Faces => Zero::Faces(third),
                ZeroChoice::Point => Zero::At(third?),
            },
        })
    }

    pub fn rows(&mut self, ui: &mut Ui, is_free: bool) {
        let first = forms::choice(ui, "Face 1", self.first, &FaceSide::ALL, side_name);
        if let Some(first) = first {
            self.choose_first(first);
        }
        let others = sides_beside(self.first);
        let second = forms::choice(ui, "Face 2", self.second, &others, side_name);
        self.second = second.unwrap_or(self.second);
        let zero = forms::choice(ui, "Zero", self.zero, &ZeroChoice::ALL, ZeroChoice::name);
        self.zero = zero.unwrap_or(self.zero);
        forms::note(ui, self.next_step());
        let can_undo = is_free && !self.clicked.is_empty();
        ui_kit::row(ui, "Clicked", |ui| {
            let (most, _) = self.zero.places();
            ui.label(format!("{} of {most}", self.clicked.len().min(most)));
            if ui_kit::button(ui, "Undo", Button::Enabled(can_undo)).clicked() {
                self.clicked.truncate(most);
                self.clicked.pop();
            }
            if ui_kit::button(ui, "Clear", Button::Enabled(can_undo)).clicked() {
                self.clicked.clear();
            }
        });
    }

    /// Both faces can't be on one plane.
    fn choose_first(&mut self, side: FaceSide) {
        self.first = side;
        let others = sides_beside(side);
        if !others.contains(&self.second) {
            self.second = others[0];
        }
    }

    fn next_step(&self) -> &'static str {
        match (self.clicked.len(), self.zero) {
            (0, _) => {
                "Click the middle of a flat face on the part, the largest one first. It gets onto its \
             plane exactly."
            }
            (1, ZeroChoice::Middle) => {
                "Click a second face, square to the first, so that the part can't turn. Or press \
                 Set Origin without it."
            }
            (1, _) => "Click a second face, square to the first.",
            (2, ZeroChoice::Faces) => {
                "Click a third face to have zero in that corner. Or press Set Origin: zero is then in \
                 the middle along the first two."
            }
            (2, ZeroChoice::Point) => {
                "Click the point that zero is level with. Its height is that of face 1."
            }
            _ => "Press Set Origin. You can choose other sides and press it again.",
        }
    }
}

/// The sides that are square to it.
fn sides_beside(side: FaceSide) -> Vec<FaceSide> {
    // Front first, which most parts have.
    let order = [
        FaceSide::Front,
        FaceSide::Back,
        FaceSide::Left,
        FaceSide::Right,
        FaceSide::Bottom,
        FaceSide::Top,
    ];
    let others = order.into_iter();
    others.filter(|s| s.axis() != side.axis()).collect()
}

fn side_name(side: FaceSide) -> &'static str {
    match side {
        FaceSide::Bottom => "Bottom, on XY",
        FaceSide::Top => "Top, on XY",
        FaceSide::Front => "Front, on XZ",
        FaceSide::Back => "Back, on XZ",
        FaceSide::Left => "Left, on YZ",
        FaceSide::Right => "Right, on YZ",
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::Vector3;

    use super::*;

    #[test]
    fn it_is_ready_when_the_places_for_the_chosen_zero_are_there() {
        let rest = Isometry3::identity();
        let ready = |zero| {
            let mut card = FaceCard::new();
            card.zero = zero;
            let mut after = Vec::new();
            for x in 0..4 {
                after.push(card.origin(&rest).is_some());
                card.click(Point3::new(x as f32, 0.0, 0.0), &rest);
            }
            (after, card.places(&rest).len())
        };
        let (no, yes) = (false, true);
        assert_eq!(ready(ZeroChoice::Middle), (vec![no, yes, yes, yes], 2));
        assert_eq!(ready(ZeroChoice::Faces), (vec![no, no, yes, yes], 3));
        assert_eq!(ready(ZeroChoice::Point), (vec![no, no, no, yes], 3));
    }

    #[test]
    fn places_stay_on_the_part_when_its_origin_changes() {
        let before = Isometry3::new(Vector3::new(1.0, 2.0, 3.0), Vector3::new(0.3, 0.0, 0.9));
        let after = Isometry3::new(Vector3::new(-7.0, 0.0, 4.0), Vector3::new(0.0, 1.2, 0.0));
        let on_part = Point3::new(5.0, 6.0, 7.0);
        let mut card = FaceCard::new();
        card.click((before * on_part).cast(), &before);
        let place = card.origin(&after).unwrap().first.place;
        assert!((place - after * on_part).norm() < 1e-5, "{place}");
    }

    #[test]
    fn two_faces_never_get_the_same_plane() {
        let mut card = FaceCard::new();
        for side in FaceSide::ALL {
            card.choose_first(side);
            assert_ne!(card.second.axis(), side.axis());
        }
    }
}
