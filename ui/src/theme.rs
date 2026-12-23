use gpui_kit::component::{Theme, ThemeMode as KitThemeMode, ThemeRegistry};
use gpui_kit::{App, FontFeatures, Window};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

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
    let registry = ThemeRegistry::global_mut(cx);
    let _ = registry.load_themes_from_str(AETHERIA_THEME_JSON);
    let light = registry
        .themes()
        .get(AETHERIA_LIGHT_THEME_NAME)
        .cloned();
    let dark = registry
        .themes()
        .get(AETHERIA_DARK_THEME_NAME)
        .cloned();
    Theme::update(cx, |theme| {
        if let Some(cfg) = light {
            theme.light_theme = cfg;
        }
        if let Some(cfg) = dark.clone() {
            theme.dark_theme = cfg;
        }
        let target = match mode {
            ThemeMode::Dark => theme.dark_theme.clone(),
            ThemeMode::Light => theme.light_theme.clone(),
        };
        theme.apply_config(&target);
    });
    Theme::change(mode.to_kit(), None, cx);
}

pub fn set_theme_mode(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    Theme::change(mode.to_kit(), Some(window), cx);
}

pub fn toggle_theme_mode(window: &mut Window, cx: &mut App) {
    let next = if Theme::global(cx).mode.is_dark() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    set_theme_mode(next, window, cx);
}

pub fn tabular_nums() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}
