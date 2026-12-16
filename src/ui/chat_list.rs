//! Left column: search, chats and their actions.

use crate::i18n::t;
use eframe::egui::{self, Align, Layout, RichText, Sense};

use crate::{
    app::{Link, UiAction},
    model::{Chat, Hit, MUTE_FOREVER},
    store::fold,
    ui::short_time,
};

const ROW_HEIGHT: f32 = 52.0;

#[derive(Default)]
pub struct State {
    pub query: String,
    /// Message matches for the query, filled in by the app.
    pub hits: Vec<Hit>,
    pub archived: bool,
    /// Set by Ctrl+F.
    pub focus_search: bool,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut State,
    chats: &[Chat],
    open: Option<&str>,
    link: &Link,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        ui.heading(if state.archived {
            t("Archived")
        } else {
            t("Chats")
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(t("Settings")).clicked() {
                actions.push(UiAction::Settings);
            }
            match link {
                Link::Online => {}
                Link::Offline => {
                    ui.weak(t("Offline, reconnecting…"));
                }
                Link::Connecting | Link::Pairing => {
                    ui.weak(t("Connecting…"));
                }
            }
        });
    });
    let search = ui.add(
        egui::TextEdit::singleline(&mut state.query)
            .hint_text(t("Search (Ctrl+F)"))
            .desired_width(f32::INFINITY),
    );
    if std::mem::take(&mut state.focus_search) {
        search.request_focus();
    }
    if search.changed() {
        actions.push(UiAction::Search);
    }
    ui.separator();

    if !state.query.trim().is_empty() {
        results(ui, state, chats, actions);
        return;
    }
    let archived = chats.iter().filter(|c| c.archived).count();
    if state.archived {
        if ui.button(t("← Back to chats")).clicked() {
            state.archived = false;
        }
    } else if archived > 0
        && ui
            .button(t("Archived ({count})").replace("{count}", &archived.to_string()))
            .clicked()
    {
        state.archived = true;
    }
    let shown: Vec<&Chat> = chats
        .iter()
        .filter(|c| c.archived == state.archived)
        .collect();
    if shown.is_empty() {
        ui.weak(t("No chats here."));
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        ROW_HEIGHT,
        shown.len(),
        |ui, range| {
            for chat in &shown[range] {
                row(ui, chat, open == Some(chat.id.as_str()), actions);
            }
        },
    );
}

fn results(ui: &mut egui::Ui, state: &State, chats: &[Chat], actions: &mut Vec<UiAction>) {
    let needle = fold(&state.query);
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.weak(t("Chats"));
            for chat in chats.iter().filter(|c| fold(&c.name).contains(&needle)) {
                row(ui, chat, false, actions);
            }
            ui.separator();
            ui.weak(t("Messages"));
            for hit in &state.hits {
                let line = hit.text.lines().next().unwrap_or_default();
                let title = format!("{} · {}", hit.chat_name, short_time(hit.timestamp));
                let text = format!("{title}\n{line}");
                if ui.add(egui::Button::new(text).truncate()).clicked() {
                    actions.push(UiAction::OpenHit(hit.chat.clone(), hit.id.clone()));
                }
            }
        });
}

fn row(ui: &mut egui::Ui, chat: &Chat, selected: bool, actions: &mut Vec<UiAction>) {
    let size = egui::vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let visuals = ui.visuals();
    if selected {
        ui.painter()
            .rect_filled(rect, 6.0, visuals.selection.bg_fill);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 6.0))));
    row.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.add(label(
                RichText::new(short_time(chat.timestamp)).small().weak(),
            ));
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.add(label(RichText::new(&chat.name).strong()).truncate());
            });
        });
    });
    row.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if chat.unread > 0 {
                let count = RichText::new(format!("({})", chat.unread)).strong();
                ui.add(label(count));
            }
            if chat.pinned {
                ui.add(label(RichText::new("📌").weak()));
            }
            if chat.muted {
                ui.add(label(RichText::new("🔇").weak()));
            }
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.add(label(RichText::new(&chat.preview).weak()).truncate());
            });
        });
    });
    response.widget_info(|| {
        let mut label = format!("{}. {}", chat.name, chat.preview);
        if chat.unread > 0 {
            let unread = t("Unread messages: {count}").replace("{count}", &chat.unread.to_string());
            label = format!("{label}. {unread}");
        }
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
    });
    if response.clicked() {
        actions.push(UiAction::Open(chat.id.clone()));
    }
    response.context_menu(|ui| menu(ui, chat, actions));
}

fn menu(ui: &mut egui::Ui, chat: &Chat, actions: &mut Vec<UiAction>) {
    let id = || chat.id.clone();
    let mut pick = |ui: &mut egui::Ui, label: &str, action: UiAction| {
        if ui.button(label).clicked() {
            actions.push(action);
            ui.close();
        }
    };
    let pin = if chat.pinned { t("Unpin") } else { t("Pin") };
    pick(ui, pin, UiAction::Pin(id(), !chat.pinned));
    let archive = if chat.archived {
        t("Unarchive")
    } else {
        t("Archive")
    };
    pick(ui, archive, UiAction::Archive(id(), !chat.archived));
    if chat.muted {
        pick(ui, t("Unmute"), UiAction::Mute(id(), 0));
    } else {
        let now = chrono::Utc::now().timestamp();
        pick(
            ui,
            t("Mute for 8 hours"),
            UiAction::Mute(id(), now + 8 * 3600),
        );
        pick(
            ui,
            t("Mute for 1 week"),
            UiAction::Mute(id(), now + 7 * 86400),
        );
        pick(ui, t("Mute always"), UiAction::Mute(id(), MUTE_FOREVER));
    }
}

/// Non-selectable so clicks reach the row.
fn label(text: RichText) -> egui::Label {
    egui::Label::new(text).selectable(false)
}
