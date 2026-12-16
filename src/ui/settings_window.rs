//! The settings dialog.

use eframe::egui;

use crate::{
    i18n::t,
    settings::{SCALE_RANGE, Settings, Theme},
};

pub enum Outcome {
    Open,
    Close,
    ClearMedia,
    Logout,
}

/// Edits `settings` in place; the app applies and saves changes.
pub fn show(ui: &mut egui::Ui, settings: &mut Settings, media_bytes: u64) -> Outcome {
    let mut outcome = Outcome::Open;
    ui.set_width(380.0);
    ui.heading(t("Settings"));
    ui.separator();

    ui.label(t("Theme"));
    ui.horizontal(|ui| {
        for (theme, label) in [
            (Theme::System, t("Follow Windows")),
            (Theme::Light, t("Light")),
            (Theme::Dark, t("Dark")),
        ] {
            ui.radio_value(&mut settings.theme, theme, label);
        }
    });
    ui.label(t("Language"));
    ui.horizontal(|ui| {
        ui.radio_value(&mut settings.turkish, true, "Türkçe");
        ui.radio_value(&mut settings.turkish, false, "English");
    });
    ui.weak(t("The tray menu changes language after a restart."));
    let label = ui.label(t("Text size"));
    // Applied when released: zooming while dragging would move the slider away.
    let mut scale = ui
        .data(|data| data.get_temp::<f32>(label.id))
        .unwrap_or(settings.scale);
    let slider = ui
        .add(egui::Slider::new(&mut scale, SCALE_RANGE).step_by(0.1))
        .labelled_by(label.id);
    if slider.dragged() {
        ui.data_mut(|data| data.insert_temp(label.id, scale));
    } else {
        ui.data_mut(|data| data.remove_temp::<f32>(label.id));
        settings.scale = scale;
    }
    ui.checkbox(
        &mut settings.hide_previews,
        t("Hide message text in notifications"),
    );
    ui.separator();

    let megabytes = media_bytes.div_ceil(1024 * 1024).to_string();
    ui.label(t("Downloaded media: {size} MB").replace("{size}", &megabytes));
    if ui
        .add_enabled(
            media_bytes > 0,
            egui::Button::new(t("Clear downloaded media")),
        )
        .clicked()
    {
        outcome = Outcome::ClearMedia;
    }
    ui.separator();
    ui.weak(t("Version {version}").replace("{version}", env!("CARGO_PKG_VERSION")));
    ui.weak(t(
        "Unofficial client, not affiliated with WhatsApp or Meta.",
    ));
    ui.horizontal(|ui| {
        if ui.button(t("Close")).clicked() {
            outcome = Outcome::Close;
        }
        if ui.button(t("Log out and delete")).clicked() {
            outcome = Outcome::Logout;
        }
    });
    outcome
}
