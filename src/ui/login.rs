//! Linking screen: QR code or phone pairing code.

use crate::i18n::t;
use eframe::egui::{self, Color32, Rect, Sense, Vec2};
use qrcode::{Color, QrCode};

use crate::app::UiAction;

#[derive(Default)]
pub struct State {
    pub qr: Option<String>,
    pub pair_code: Option<String>,
    phone: String,
}

pub fn show(ui: &mut egui::Ui, state: &mut State, actions: &mut Vec<UiAction>) {
    ui.vertical_centered(|ui| {
        ui.add_space(24.0);
        ui.heading(t("Link this computer"));
        ui.label(t(
            "On your phone: WhatsApp > Linked devices > Link a device",
        ));
        ui.add_space(12.0);
        match state.qr.as_deref().and_then(|qr| QrCode::new(qr).ok()) {
            Some(code) => draw_qr(ui, &code),
            None => {
                ui.spinner();
                ui.label(t("Connecting…"));
                return;
            }
        }
        ui.add_space(16.0);
        ui.label(t(
            "Or link with your phone number (country code, digits only):",
        ));
        ui.add(egui::TextEdit::singleline(&mut state.phone).desired_width(220.0));
        let phone: String = state.phone.chars().filter(char::is_ascii_digit).collect();
        let button = ui.add_enabled(phone.len() >= 8, egui::Button::new(t("Get pairing code")));
        if button.clicked() {
            state.pair_code = None;
            actions.push(UiAction::PairWithPhone(phone));
        }
        if let Some(code) = &state.pair_code {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(code).size(28.0).monospace().strong());
        }
    });
}

fn draw_qr(ui: &mut egui::Ui, code: &QrCode) {
    let width = code.width();
    let module = (280.0 / (width + 8) as f32).floor().max(2.0);
    let side = module * (width + 8) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, Color32::WHITE);
    for (index, color) in code.to_colors().into_iter().enumerate() {
        if color == Color::Dark {
            let offset = Vec2::new((index % width + 4) as f32, (index / width + 4) as f32);
            let cell = Rect::from_min_size(rect.min + offset * module, Vec2::splat(module));
            painter.rect_filled(cell, 0.0, Color32::BLACK);
        }
    }
}
