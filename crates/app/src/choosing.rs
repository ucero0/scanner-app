//! Looks through the places where a scan fits, for a part that looks the same from
//! several sides (story A-12). The scan is drawn at one of them on the part.

use eframe::egui::Ui;
use engine::{NewScan, PartCommand};
use part::{PossiblePlace, Stance};
use solidcraft_ui_kit::{self as ui_kit, Button};

use crate::cloud_look::CloudLook;
use crate::cloud_view::{TooManyPoints, Uploader};
use crate::scene::{Drawing, Shown};

pub struct Choosing {
    scan: NewScan,
    /// As it was scanned.
    drawing: Drawing,
    places: Vec<PossiblePlace>,
    index: usize,
    /// At the place with this number.
    shown: (usize, Shown),
}

/// What was pressed.
pub enum Pressed {
    Nothing,
    Use(PartCommand),
    Cancel,
}

impl Choosing {
    /// There must be at least one place.
    pub fn new(
        uploader: &Uploader,
        scan: NewScan,
        drawing: Drawing,
        places: Vec<PossiblePlace>,
        look: CloudLook,
    ) -> Result<Self, TooManyPoints> {
        let shown = Shown::new(uploader, at(&drawing, &places[0]), look)?;
        Ok(Self {
            scan,
            drawing,
            places,
            index: 0,
            shown: (0, shown),
        })
    }

    /// Draws the scan at another place after that was chosen.
    pub fn follow(&mut self, uploader: &Uploader) -> Result<(), TooManyPoints> {
        if self.shown.0 != self.index {
            let drawing = at(&self.drawing, &self.places[self.index]);
            let look = self.shown.1.look.clone();
            self.shown = (self.index, Shown::new(uploader, drawing, look)?);
        }
        Ok(())
    }

    pub fn shown(&self) -> &Shown {
        &self.shown.1
    }

    pub fn bar(&mut self, ui: &mut Ui, is_free: bool) -> Pressed {
        let mut pressed = Pressed::Nothing;
        ui.horizontal_centered(|ui| {
            let button = |ui: &mut Ui, text: &str, is_enabled| {
                ui_kit::button(ui, text, Button::Enabled(is_enabled)).clicked()
            };
            let count = self.places.len();
            if button(ui, "Previous", is_free && count > 1) {
                self.index = (self.index + count - 1) % count;
            }
            if button(ui, "Next", is_free && count > 1) {
                self.index = (self.index + 1) % count;
            }
            if button(ui, "Use This Place", is_free) {
                let motion = self.places[self.index].fit.motion;
                pressed = Pressed::Use(PartCommand::AddAt(self.scan.clone(), motion));
            }
            if button(ui, "Cancel", is_free) {
                pressed = Pressed::Cancel;
            }
            ui.label(describe(&self.places, self.index));
        });
        pressed
    }
}

fn at(drawing: &Drawing, place: &PossiblePlace) -> Drawing {
    drawing.moved(&place.fit.motion.cast())
}

fn describe(places: &[PossiblePlace], index: usize) -> String {
    let place = &places[index];
    let stance = match place.stance {
        Stance::Same => ", standing as in the first scan",
        Stance::TurnedOver => ", turned over",
        Stance::OnItsSide => ", on its side",
        Stance::Unknown => "",
    };
    format!(
        "Place {} of {}{stance}: {:.0}% of the surface is shared, typically {:.3} mm apart.",
        index + 1,
        places.len(),
        place.fit.overlap * 100.0,
        place.fit.error
    )
}
