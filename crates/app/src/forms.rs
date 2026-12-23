//! Small helpers for the rows of the cards.

use eframe::egui::{Label, RichText, Ui};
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
