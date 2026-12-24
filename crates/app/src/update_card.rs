//! Offers a new version of the app (story Q-05): when to ask for one, the button
//! in the title bar and the card.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use eframe::egui::{self, Label, ProgressBar, RichText, ScrollArea, Ui};
use engine::{Refusal, Session, UpdateCommand, UpdatePhase, Updater};
use serde::{Deserialize, Serialize};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, Button};

use crate::commands::Command;
use crate::{forms, settings_file};

const NAME: &str = "update.toml";
const NEXT_CHECK: Duration = Duration::from_secs(24 * 3600);
const AFTER_FAILURE: Duration = Duration::from_secs(3600);
const REMIND_AFTER: Duration = Duration::from_secs(3 * 24 * 3600);
/// Between two pictures of a running download.
const PICTURE: Duration = Duration::from_millis(200);
const NOTES_HEIGHT: f32 = 220.0;

/// A version that the user doesn't want to see now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Hidden {
    version: String,
    /// In seconds since 1970. `None` for always.
    until: Option<u64>,
}

impl Hidden {
    fn hides(&self, version: &str, now: SystemTime) -> bool {
        self.version == version && self.until.is_none_or(|until| seconds(now) < until)
    }
}

pub struct UpdatePanel {
    hidden: Option<Hidden>,
    /// `None` while a check that began by itself has not ended.
    next_check: Option<Instant>,
}

impl UpdatePanel {
    pub fn new() -> Self {
        Self {
            hidden: settings_file::read(&settings_file::place(NAME)),
            next_check: Some(Instant::now()),
        }
    }

    /// The check that is due, unless the app has something more important to do.
    pub fn due(&mut self, context: &egui::Context, session: &Session) -> Option<UpdateCommand> {
        let updater = session.updater();
        if !updater.is_possible() {
            return None;
        }
        if matches!(updater.phase(), UpdatePhase::Downloading { .. }) {
            context.request_repaint_after(PICTURE);
        }
        let now = Instant::now();
        let Some(next) = self.next_check else {
            if updater.phase() != UpdatePhase::Checking {
                let has_failed = updater.problem().is_some();
                let pause = if has_failed {
                    AFTER_FAILURE
                } else {
                    NEXT_CHECK
                };
                self.next_check = Some(now + pause);
            }
            return None;
        };
        if now < next {
            context.request_repaint_after(next - now);
            return None;
        }
        // Later, if a scan is running or a download waits for its installation.
        session.check(&UpdateCommand::Check.into()).ok()?;
        self.next_check = None;
        Some(UpdateCommand::Check)
    }

    /// The text of the button in the title bar.
    pub fn offer(&self, updater: &Updater) -> Option<String> {
        let release = updater.release()?;
        let version = release.version.to_string();
        match updater.phase() {
            UpdatePhase::Downloading { done } => {
                let percent = done * 100 / release.size.max(1);
                Some(format!("Updating {percent} %"))
            }
            UpdatePhase::Ready | UpdatePhase::Closing => Some("Restart to update".to_owned()),
            UpdatePhase::Idle | UpdatePhase::Checking => {
                let hidden = self.hidden.as_ref();
                let is_hidden = hidden.is_some_and(|h| h.hides(&version, SystemTime::now()));
                (!is_hidden).then(|| format!("Update to {version}"))
            }
        }
    }

    /// Hides the button for this version, or only for some days.
    pub fn hide(&mut self, updater: &Updater, is_forever: bool) -> Result<()> {
        let Some(release) = updater.release() else {
            return Ok(());
        };
        let until = seconds(SystemTime::now() + REMIND_AFTER);
        let hidden = Hidden {
            version: release.version.to_string(),
            until: (!is_forever).then_some(until),
        };
        let result = settings_file::write(&settings_file::place(NAME), &hidden);
        self.hidden = Some(hidden);
        result
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The rows of the card.
pub fn rows(ui: &mut Ui, session: &Session, commands: &mut Vec<Command>) {
    let updater = session.updater();
    let phase = updater.phase();
    ui_kit::value_row(ui, "This Version", env!("CARGO_PKG_VERSION"));
    if let Some(release) = updater.release() {
        ui_kit::value_row(ui, "New Version", &release.version.to_string());
        ScrollArea::vertical()
            .max_height(NOTES_HEIGHT)
            .show(ui, |ui| notes(ui, &release.notes));
        if ui_kit::button(ui, "Show on GitHub", Button::Normal).clicked() {
            ui.open_url(egui::OpenUrl::new_tab(&release.page));
        }
    }
    if let Some(problem) = updater.problem() {
        forms::warning(ui, problem);
    }
    match (phase, updater.release()) {
        (UpdatePhase::Checking, _) => forms::note(ui, "Asking GitHub for the newest version..."),
        (UpdatePhase::Idle, None) => {
            if updater.was_checked() {
                forms::note(ui, "This is the newest version.");
            }
            allowed_button(ui, session, "Check Again", UpdateCommand::Check, commands);
        }
        (UpdatePhase::Idle, Some(_)) => {
            let text = "Loads the new version and checks it. Nothing changes until you restart.";
            forms::note(ui, text);
            allowed_button(ui, session, "Update Now", UpdateCommand::Download, commands);
            ui.horizontal(|ui| {
                for (label, command) in [
                    ("Skip This Version", Command::SkipUpdate),
                    ("Remind Me Later", Command::PostponeUpdate),
                ] {
                    if ui_kit::button(ui, label, Button::Normal).clicked() {
                        commands.push(command);
                    }
                }
            });
        }
        (UpdatePhase::Downloading { done }, release) => {
            let size = release.map_or(1, |r| r.size.max(1));
            ui.add(ProgressBar::new(done as f32 / size as f32).show_percentage());
            cancel_button(ui, commands);
        }
        (UpdatePhase::Ready, _) => {
            let text = "The new version is loaded and checked. The app closes, changes to it and \
                        starts again. Your scans, parts and settings stay as they are.";
            forms::note(ui, text);
            let install = UpdateCommand::Install { discards: true };
            let reason = session.check(&install.into()).err();
            let is_chosen = button_or_reason(ui, "Restart and Update", reason);
            if is_chosen {
                commands.push(Command::InstallUpdate);
            }
            cancel_button(ui, commands);
        }
        (UpdatePhase::Closing, _) => forms::note(ui, "The app closes and starts again..."),
    }
}

fn cancel_button(ui: &mut Ui, commands: &mut Vec<Command>) {
    if ui_kit::button(ui, "Cancel", Button::Normal).clicked() {
        commands.push(UpdateCommand::Cancel.into());
    }
}

fn allowed_button(
    ui: &mut Ui,
    session: &Session,
    label: &str,
    command: UpdateCommand,
    commands: &mut Vec<Command>,
) {
    let reason = session.check(&command.into()).err();
    if button_or_reason(ui, label, reason) {
        commands.push(command.into());
    }
}

/// While it is not possible, the user reads why.
fn button_or_reason(ui: &mut Ui, label: &str, reason: Option<Refusal>) -> bool {
    if let Some(reason) = reason {
        forms::warning(ui, &format!("Not now: {reason}."));
    }
    ui.add_enabled_ui(reason.is_none(), |ui| {
        ui_kit::primary_button(ui, label).clicked()
    })
    .inner
}

/// The notes of a release, with just enough of Markdown to be easy to read.
fn notes(ui: &mut Ui, markdown: &str) {
    let tokens = Tokens::get();
    for line in markdown.lines() {
        let (text, is_heading) = plain(line);
        if text.is_empty() {
            continue;
        }
        let text = RichText::new(text).size(tokens.font_small);
        let text = if is_heading { text.strong() } else { text };
        ui.add(Label::new(text).wrap());
    }
}

/// A line without its signs, and whether it is a heading.
fn plain(line: &str) -> (String, bool) {
    let line = line.trim().replace("**", "").replace('`', "");
    let heading = line.trim_start_matches('#');
    if heading.len() < line.len() && heading.starts_with(' ') {
        return (heading.trim().to_owned(), true);
    }
    let item = line.strip_prefix("* ").or(line.strip_prefix("- "));
    (item.map_or(line.clone(), |item| format!("• {item}")), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_version_comes_back_in_time_and_a_newer_one_at_once() {
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let later = Hidden {
            version: "0.2.0".to_owned(),
            until: Some(1500),
        };
        assert!(later.hides("0.2.0", now));
        assert!(!later.hides("0.3.0", now));
        assert!(!later.hides("0.2.0", now + Duration::from_secs(500)));
        let skipped = Hidden {
            until: None,
            ..later
        };
        assert!(skipped.hides("0.2.0", now + REMIND_AFTER));
        assert!(!skipped.hides("0.3.0", now));
        for hidden in [
            skipped.clone(),
            Hidden {
                until: Some(7),
                ..skipped
            },
        ] {
            let text = toml::to_string(&hidden).unwrap();
            assert_eq!(toml::from_str::<Hidden>(&text).unwrap(), hidden);
        }
    }

    #[test]
    fn notes_lose_their_signs() {
        for (line, text, is_heading) in [
            ("## What's Changed", "What's Changed", true),
            ("* Better **scans**", "• Better scans", false),
            ("- `cli` is faster", "• cli is faster", false),
            ("#4 is fixed", "#4 is fixed", false),
            ("  ", "", false),
        ] {
            assert_eq!(plain(line), (text.to_owned(), is_heading));
        }
    }
}
