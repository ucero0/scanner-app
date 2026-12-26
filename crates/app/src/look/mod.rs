//! SolidCraft's look (story U-10): its colours and typefaces, with our own
//! icons. SolidCraft's icons, logo and name may not be used in other programs.

mod glyphs;
mod icons;

use std::sync::{Arc, LazyLock};

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, TextStyle};
use solidcraft_ui_kit::type_face::{self, SYMBOL_FALLBACK, sans_families};
use solidcraft_ui_text::Catalog;

const SANS: &[u8] = include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-Variable.ttf");
const MONO: &[u8] = include_bytes!("../../fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf");
/// Regular, medium, semibold and bold, as `sans_families` lists them.
const WEIGHTS: [f32; 4] = [400.0, 500.0, 600.0, 700.0];

/// The texts that the kit writes by itself.
static ENGLISH: Catalog = Catalog::new("en", "English", include_str!("english.json"));
static LANGUAGES: LazyLock<[&Catalog; 1]> = LazyLock::new(|| [&ENGLISH]);

/// Call once, before the first picture.
pub fn install(context: &egui::Context, is_dark: bool) {
    solidcraft_ui_text::install(LazyLock::force(&LANGUAGES));
    icons::install();
    glyphs::install();
    context.set_fonts(fonts());
    context.global_style_mut(|style| {
        if let Some(heading) = style.text_styles.get_mut(&TextStyle::Heading) {
            heading.family = type_face::semibold(heading.size).family;
        }
    });
    set_dark(context, is_dark);
}

pub fn set_dark(context: &egui::Context, is_dark: bool) {
    solidcraft_theme::set_dark(is_dark);
    solidcraft_theme::apply(context);
}

/// The kit draws nothing for a name that it doesn't know.
#[cfg(test)]
pub fn has_icon(name: &str) -> bool {
    icons::is_drawn(name)
}

/// IBM Plex, then egui's own fonts for symbols that it lacks.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned();
    let mut others = defaults.unwrap_or_default();
    // Arrows and similar signs are only in this one.
    others.retain(|name| name != SYMBOL_FALLBACK);
    others.push(SYMBOL_FALLBACK.to_owned());
    for (weight, family) in WEIGHTS.into_iter().zip(sans_families()) {
        let mut data = FontData::from_static(SANS);
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
        let name = format!("plex-sans-{weight}");
        fonts.font_data.insert(name.clone(), Arc::new(data));
        let names = std::iter::once(name).chain(others.iter().cloned());
        fonts.families.insert(family, names.collect());
    }
    let mono = "plex-mono".to_owned();
    let data = Arc::new(FontData::from_static(MONO));
    fonts.font_data.insert(mono.clone(), data);
    let family = fonts.families.entry(FontFamily::Monospace).or_default();
    family.insert(0, mono);
    fonts
}
