use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeMode as KitThemeMode, ThemeRegistry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const AETHERIA_THEME_JSON: &str = include_str!("../themes/aetheria.json");
pub const AETHERIA_LIGHT_THEME_NAME: &str = "Aetheria Light";
pub const AETHERIA_DARK_THEME_NAME: &str = "Aetheria Dark";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        }
    }

    pub fn to_kit(self) -> KitThemeMode {
        match self {
            ThemeMode::Light => KitThemeMode::Light,
            ThemeMode::Dark => KitThemeMode::Dark,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeConfig {
    pub name: String,
    pub mode: ThemeMode,
    pub shadow: bool,
    pub radius: u32,
    #[serde(rename = "radius.lg")]
    pub radius_lg: u32,
    #[serde(rename = "font.size")]
    pub font_size: u32,
    #[serde(rename = "font.family")]
    pub font_family: String,
    pub colors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeSet {
    pub name: String,
    pub author: String,
    pub themes: Vec<ThemeConfig>,
}

impl ThemeSet {
    pub fn load_embedded() -> Result<Self, serde_json::Error> {
        serde_json::from_str(AETHERIA_THEME_JSON)
    }

    pub fn by_mode(&self, mode: ThemeMode) -> Option<&ThemeConfig> {
        self.themes.iter().find(|t| t.mode == mode)
    }
}

pub fn apply_aetheria_theme(mode: ThemeMode, cx: &mut App) {
    let _ = ThemeRegistry::global_mut(cx).load_themes_from_str(AETHERIA_THEME_JSON);
    let light = ThemeRegistry::global(cx)
        .themes()
        .get(AETHERIA_LIGHT_THEME_NAME)
        .cloned();
    let dark = ThemeRegistry::global(cx)
        .themes()
        .get(AETHERIA_DARK_THEME_NAME)
        .cloned();
    {
        let theme = Theme::global_mut(cx);
        if let Some(cfg) = light {
            theme.light_theme = cfg;
        }
        if let Some(cfg) = dark {
            theme.dark_theme = cfg;
        }
    }
    Theme::change(mode.to_kit(), None, cx);
}
