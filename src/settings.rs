//! User preferences, stored as `key=value` lines.

use std::path::PathBuf;

use anyhow::Result;

use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    pub turkish: bool,
    /// Interface zoom factor.
    pub scale: f32,
    pub hide_previews: bool,
}

pub const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.8..=1.8;

impl Default for Settings {
    fn default() -> Self {
        // SAFETY: the call takes no arguments and cannot fail.
        let language = unsafe { GetUserDefaultUILanguage() };
        Self {
            theme: Theme::System,
            // The low ten bits are the primary language; 0x1f is Turkish.
            turkish: language & 0x3ff == 0x1f,
            scale: 1.0,
            hide_previews: false,
        }
    }
}

impl Settings {
    /// Unknown or damaged lines keep their defaults.
    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match (key.trim(), value.trim()) {
                ("theme", "system") => settings.theme = Theme::System,
                ("theme", "light") => settings.theme = Theme::Light,
                ("theme", "dark") => settings.theme = Theme::Dark,
                ("language", "tr") => settings.turkish = true,
                ("language", "en") => settings.turkish = false,
                ("scale", value) => {
                    if let Ok(scale) = value.parse::<f32>()
                        && SCALE_RANGE.contains(&scale)
                    {
                        settings.scale = scale;
                    }
                }
                ("hide_previews", value) => settings.hide_previews = value == "true",
                _ => {}
            }
        }
        settings
    }

    fn serialise(&self) -> String {
        let theme = match self.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        let language = if self.turkish { "tr" } else { "en" };
        format!(
            "theme={theme}\nlanguage={language}\nscale={}\nhide_previews={}\n",
            self.scale, self.hide_previews
        )
    }

    pub fn load(path: &PathBuf) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &PathBuf) -> Result<()> {
        std::fs::write(path, self.serialise())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_input() {
        let settings = Settings {
            theme: Theme::Light,
            turkish: true,
            scale: 1.25,
            hide_previews: true,
        };
        assert_eq!(Settings::parse(&settings.serialise()), settings);
        let damaged = Settings::parse("theme=pink\nscale=99\nnonsense");
        assert_eq!((damaged.theme, damaged.scale), (Theme::System, 1.0));
    }
}
