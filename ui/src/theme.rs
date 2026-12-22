use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const AETHERIA_THEME_JSON: &str = include_str!("../themes/aetheria.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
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
