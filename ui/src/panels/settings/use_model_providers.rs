use crate::panels::settings::ProviderEntry;

#[derive(Debug, Clone, Default)]
pub struct ModelProvidersHookState {
    pub items: Vec<ProviderEntry>,
    pub loading: bool,
    pub error: Option<String>,
}
