use serde::Deserialize;

/// `settings.theme`: the initial value of the admin switch `ink_theme_enabled` (plan D1, D14;
/// ADR-057 decision 13).
///
/// The value is used only when the switch row is missing at boot; after that, admins flip it on
/// `/admin/settings` and the row wins. `GET /theme-init.js` bakes the switch into the pre-render
/// script. When it is off, every page renders Light and the theme controls are hidden on the next
/// full page load; the preference stored in the browser (`fcaj:theme`) is kept for when the
/// switch returns. Env `INK_THEME_ENABLED`.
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
