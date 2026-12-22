use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    En,
    Id,
}

pub fn t(locale: Locale, key: &str) -> &'static str {
    match (locale, key) {
        (Locale::Id, "open_folder") => "Buka Folder",
        (_, "open_folder") => "Open Folder",
        (Locale::Id, "settings") => "Pengaturan",
        (_, "settings") => "Settings",
        (Locale::Id, "save") => "Simpan",
        (_, "save") => "Save",
        _ => "",
    }
}
