//! Drawing only: views read state and push `UiAction`s.

pub mod chat_list;
pub mod composer;
pub mod conversation;
pub mod group_panel;
pub mod login;
pub mod settings_window;
pub mod textures;

use chrono::{DateTime, Local};
use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

/// Uses the Windows UI fonts for wider script and symbol coverage.
pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (index, file) in ["segoeui.ttf", "seguisym.ttf", "seguiemj.ttf"]
        .into_iter()
        .enumerate()
    {
        let Ok(bytes) = std::fs::read(format!("C:\\Windows\\Fonts\\{file}")) else {
            continue;
        };
        fonts
            .font_data
            .insert(file.to_owned(), FontData::from_owned(bytes).into());
        let family = fonts.families.entry(FontFamily::Proportional).or_default();
        if index == 0 {
            family.insert(0, file.to_owned());
        } else {
            family.push(file.to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

fn local(timestamp: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(timestamp, 0).map(|time| time.with_timezone(&Local))
}

/// Time for today, date otherwise.
pub fn short_time(timestamp: i64) -> String {
    let Some(time) = local(timestamp) else {
        return String::new();
    };
    if time.date_naive() == Local::now().date_naive() {
        time.format("%H:%M").to_string()
    } else {
        time.format("%d.%m.%Y").to_string()
    }
}
