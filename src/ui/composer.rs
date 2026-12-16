//! Text input with reply/edit banner, emoji and attachments.

use crate::i18n::t;
use std::path::PathBuf;

use eframe::egui;

use crate::{app::UiAction, model::Member, store::fold};

/// What the draft is for.
pub enum Mode {
    New,
    Reply { id: String, preview: String },
    Edit { id: String },
}

pub struct Composer {
    pub draft: String,
    pub mode: Mode,
    /// `(name, member id)` for each mention picked from the suggestions.
    pub mentions: Vec<(String, String)>,
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            draft: String::new(),
            mode: Mode::New,
            mentions: Vec::new(),
        }
    }
}

const EMOJI: [&str; 48] = [
    "😀", "😁", "😂", "🤣", "😊", "😍", "😘", "😎", "🤔", "😐", "🙄", "😴", "😢", "😭", "😡", "😱",
    "🥳", "😇", "😉", "😋", "😜", "🤗", "🤝", "🙏", "👍", "👎", "👏", "🙌", "👌", "✌", "💪", "👋",
    "❤", "💔", "🔥", "✨", "🎉", "🎂", "🎁", "☕", "🍕", "⚽", "🚗", "🏠", "📌", "✅", "❌", "❓",
];

/// The text after a trailing "@", if the draft ends in an unfinished mention.
fn mention_query(draft: &str) -> Option<&str> {
    let (before, query) = draft.rsplit_once('@')?;
    let starts_word = before.chars().last().is_none_or(char::is_whitespace);
    (starts_word && !query.contains(char::is_whitespace)).then_some(query)
}

fn suggestions(ui: &mut egui::Ui, composer: &mut Composer, members: &[Member]) {
    let Some(query) = mention_query(&composer.draft) else {
        return;
    };
    let needle = fold(query);
    let start = composer.draft.len() - query.len();
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for member in members
            .iter()
            .filter(|m| !m.me && fold(&m.name).contains(&needle))
            .take(6)
        {
            if ui.button(&member.name).clicked() {
                picked = Some(member);
            }
        }
    });
    if let Some(member) = picked {
        composer.draft.truncate(start);
        composer.draft.push_str(&member.name);
        composer.draft.push(' ');
        composer
            .mentions
            .push((member.name.clone(), member.id.clone()));
    }
}

pub fn show(
    ui: &mut egui::Ui,
    composer: &mut Composer,
    members: &[Member],
    online: bool,
    actions: &mut Vec<UiAction>,
) {
    ui.add_space(4.0);
    if !matches!(composer.mode, Mode::Edit { .. }) {
        suggestions(ui, composer, members);
    }
    let banner = match &composer.mode {
        Mode::New => None,
        Mode::Reply { preview, .. } => Some(t("Replying to: {text}").replace("{text}", preview)),
        Mode::Edit { .. } => Some(t("Editing message").to_owned()),
    };
    if let Some(banner) = banner {
        ui.horizontal(|ui| {
            if ui
                .button("✖")
                .on_hover_text(t("Cancel reply or edit"))
                .clicked()
            {
                actions.push(UiAction::CancelCompose);
            }
            ui.add(egui::Label::new(egui::RichText::new(banner).weak()).truncate());
        });
    }
    ui.horizontal(|ui| {
        let emoji = ui.menu_button("😀", |ui| {
            egui::Grid::new("emoji").show(ui, |ui| {
                for (index, emoji) in EMOJI.iter().enumerate() {
                    if ui.button(*emoji).clicked() {
                        composer.draft.push_str(emoji);
                        ui.close();
                    }
                    if index % 8 == 7 {
                        ui.end_row();
                    }
                }
            });
        });
        emoji.response.on_hover_text(t("Emoji"));
        ui.add_enabled_ui(online && matches!(composer.mode, Mode::New), |ui| {
            ui.menu_button(t("Attach"), |ui| {
                if ui.button(t("File…")).clicked() {
                    actions.push(UiAction::PickFile);
                    ui.close();
                }
                if ui.button(t("Image from clipboard")).clicked() {
                    actions.push(UiAction::PasteImage);
                    ui.close();
                }
            });
        });
        // Enter sends, Shift+Enter inserts a new line.
        let id = ui.make_persistent_id("draft");
        let focused = ui.memory(|memory| memory.has_focus(id));
        let enter = focused
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        ui.add(
            egui::TextEdit::multiline(&mut composer.draft)
                .id(id)
                .hint_text(t("Type a message"))
                .desired_rows(1)
                .desired_width(ui.available_width() - 64.0),
        );
        let ready = online && !composer.draft.trim().is_empty();
        let clicked = ui
            .add_enabled(ready, egui::Button::new(t("Send")))
            .clicked();
        if ready && (clicked || enter) {
            actions.push(UiAction::Send);
        }
    });
    ui.add_space(4.0);
}

/// Ctrl+V with an image on the clipboard. egui swallows the key press and reports nothing when
/// there is no text to paste, but the release still arrives.
pub fn pasted_image_shortcut(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        let text_pasted = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Paste(_)));
        !text_pasted
            && input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key { key: egui::Key::V, pressed: false, modifiers, .. }
                        if modifiers.ctrl
                )
            })
    })
}

/// Files dropped onto the window.
pub fn dropped_files(ctx: &egui::Context) -> Vec<PathBuf> {
    ctx.input(|input| {
        input
            .raw
            .dropped_files
            .iter()
            .map(|file| file.path().to_path_buf())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::mention_query;

    #[test]
    fn finds_unfinished_mentions_only() {
        assert_eq!(mention_query("hi @an"), Some("an"));
        assert_eq!(mention_query("@"), Some(""));
        assert_eq!(mention_query("mail@host"), None);
        assert_eq!(mention_query("@ann hello"), None);
    }
}
