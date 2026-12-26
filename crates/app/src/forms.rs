//! Small helpers for the rows of the cards.

use std::path::PathBuf;

use eframe::egui::{Label, RichText, Ui};
use engine::library::Entry;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit as ui_kit;

/// An explanation below a row.
pub fn note(ui: &mut Ui, text: &str) {
    let tokens = Tokens::get();
    let text = RichText::new(text).size(tokens.font_small);
    ui.add(Label::new(text.color(tokens.form_dim)).wrap());
}

pub fn warning(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).color(Tokens::get().warning);
    ui.add(Label::new(text).wrap());
}

/// A row with a list to choose from. Returns the new choice.
pub fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    current: T,
    options: &[T],
    name: fn(T) -> &'static str,
) -> Option<T> {
    let names: Vec<_> = options.iter().map(|option| name(*option)).collect();
    let mut index = options.iter().position(|o| *o == current)?;
    ui_kit::row(ui, label, |ui| {
        ui_kit::dropdown_with_keyboard_close(ui, label, &mut index, &names)
    });
    options.get(index).copied().filter(|o| *o != current)
}

/// A list of files to choose from. Returns whether the choice changed.
pub fn file_choice(ui: &mut Ui, id: &str, entries: &[Entry], chosen: &mut Option<PathBuf>) -> bool {
    let names = std::iter::once("Choose").chain(entries.iter().map(|e| e.name.as_str()));
    let names: Vec<_> = names.collect();
    // Something that isn't in the list can be chosen, such as a dropped file.
    let current = entries
        .iter()
        .position(|e| Some(&e.path) == chosen.as_ref());
    let current = current.map_or(0, |i| i + 1);
    let mut index = current;
    ui_kit::dropdown_with_keyboard_close(ui, id, &mut index, &names);
    if index == current {
        return false;
    }
    let entry = index.checked_sub(1).and_then(|i| entries.get(i));
    *chosen = entry.map(|entry| entry.path.clone());
    true
}
