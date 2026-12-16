//! Unofficial desktop client for WhatsApp. `--demo` shows sample data without any network.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod crypto;
mod demo;
mod desktop;
mod i18n;
mod media;
mod model;
mod paths;
mod settings;
mod store;
mod ui;
mod wa;

fn main() -> anyhow::Result<()> {
    // Errors only by default; library logs at higher levels can contain account ids.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("error")).init();
    let result = app::run(std::env::args().skip(1).collect());
    // Release builds have no console, so a startup failure needs a window.
    if !cfg!(debug_assertions)
        && let Err(error) = &result
    {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(i18n::t("The application could not start"))
            .set_description(format!("{error:#}"))
            .show();
    }
    result
}
