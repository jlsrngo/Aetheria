use super::types::CliProviderSpec;

#[derive(Debug, Clone, Default)]
pub struct CliConnectionsHookState {
    pub providers: Vec<CliProviderSpec>,
    pub active_id: Option<String>,
}
