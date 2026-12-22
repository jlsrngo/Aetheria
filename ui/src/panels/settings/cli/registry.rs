use super::types::CliProviderSpec;

pub fn default_cli_providers() -> Vec<CliProviderSpec> {
    vec![
        CliProviderSpec {
            id: "claude".to_string(),
            label: "Claude CLI".to_string(),
            binary: "claude".to_string(),
        },
        CliProviderSpec {
            id: "codex".to_string(),
            label: "Codex CLI".to_string(),
            binary: "codex".to_string(),
        },
    ]
}
