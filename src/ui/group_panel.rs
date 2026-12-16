//! Right column with a group's details and, for admins, its management.

use crate::i18n::t;
use eframe::egui;

use crate::{app::UiAction, model::GroupInfo, wa::GroupAction};

#[derive(Default)]
pub struct State {
    name: String,
    phone: String,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut State,
    info: &GroupInfo,
    online: bool,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        if ui.button("✖").clicked() {
            actions.push(UiAction::ToggleGroupPanel);
        }
        ui.heading(t("Group info"));
    });
    ui.separator();
    ui.add(egui::Label::new(egui::RichText::new(&info.subject).strong()).wrap());
    if !info.description.is_empty() {
        ui.add(egui::Label::new(&info.description).wrap());
    }
    ui.add_enabled_ui(online, |ui| {
        if info.am_admin {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.name)
                        .hint_text(t("New name"))
                        .desired_width(150.0),
                );
                let name = state.name.trim();
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new(t("Rename")))
                    .clicked()
                {
                    actions.push(UiAction::Group(GroupAction::Rename(name.to_owned())));
                    state.name.clear();
                }
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.phone)
                        .hint_text(t("Phone with country code"))
                        .desired_width(150.0),
                );
                let phone: String = state.phone.chars().filter(char::is_ascii_digit).collect();
                if ui
                    .add_enabled(phone.len() >= 8, egui::Button::new(t("Add")))
                    .clicked()
                {
                    actions.push(UiAction::Group(GroupAction::Add(phone)));
                    state.phone.clear();
                }
            });
        }
        if ui.button(t("Leave group…")).clicked() {
            actions.push(UiAction::ConfirmGroup(GroupAction::Leave));
        }
    });
    ui.separator();
    ui.weak(t("{count} members").replace("{count}", &info.members.len().to_string()));
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        20.0,
        info.members.len(),
        |ui, range| {
            for member in &info.members[range] {
                let role = if member.admin {
                    format!(" ({})", t("admin"))
                } else {
                    String::new()
                };
                let response = ui.add(
                    egui::Label::new(format!("{}{role}", member.name))
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if !info.am_admin || member.me || !online {
                    continue;
                }
                response
                    .on_hover_text(t("Right-click to manage"))
                    .context_menu(|ui| {
                        let label = if member.admin {
                            t("Dismiss as admin")
                        } else {
                            t("Make admin")
                        };
                        if ui.button(label).clicked() {
                            let action = GroupAction::SetAdmin(member.id.clone(), !member.admin);
                            actions.push(UiAction::ConfirmGroup(action));
                            ui.close();
                        }
                        if ui.button(t("Remove from group")).clicked() {
                            let action = GroupAction::Remove(member.id.clone());
                            actions.push(UiAction::ConfirmGroup(action));
                            ui.close();
                        }
                    });
            }
        },
    );
}
