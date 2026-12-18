use serde::Deserialize;

/// `settings.theme`: the Ink theme kill switch (plan D1, D14).
///
/// `GET /theme-init.js` bakes the flag into the pre-render script. When it is off, every page
/// renders Light and the theme controls are hidden on the next full page load; the preference
/// stored in the browser (`fcaj:theme`) is kept for when the flag returns. Env `INK_THEME_ENABLED`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
    pub ink_theme_enabled: bool,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            ink_theme_enabled: true,
        }
    }
}
