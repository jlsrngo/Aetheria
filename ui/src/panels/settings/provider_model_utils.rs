pub fn normalize_model_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

pub fn format_provider_model(provider: &str, model: &str) -> String {
    format!("{}/{}", provider.trim(), model.trim())
}
