//! Scoped Streamable HTTP `/mcp` & Zero-Restart `--mcp` Stdio Bridge (Pilar 7B).

pub mod http;
pub mod protocol;
pub mod scope;
pub mod stdio;

pub use crate::tool::profiles::McpScope;
pub use http::router;
pub use stdio::run_mcp_stdio_bridge;

#[cfg(test)]
mod tests {
    use super::scope::{enforce_mcp_tool_allowed, scoped_mcp_tools};
    use crate::tool::profiles::McpScope;

    #[test]
    fn mcp_scopes_block_high_risk_execution_tools_and_respect_tiers() {
        for scope in [
            McpScope::ReadOnly,
            McpScope::StudioAuthor,
            McpScope::StudioRender,
        ] {
            let names: Vec<String> = scoped_mcp_tools(scope)
                .into_iter()
                .filter_map(|t| t.get("name").and_then(|v| v.as_str()).map(str::to_string))
                .collect();
            for blocked in ["bash", "codemode", "task", "webfetch"] {
                assert!(
                    !names.iter().any(|n| n == blocked),
                    "Scope {:?} must NOT expose '{}'",
                    scope,
                    blocked
                );
                assert!(
                    enforce_mcp_tool_allowed(scope, blocked).is_err(),
                    "Scope {:?} must reject tool '{}'",
                    scope,
                    blocked
                );
            }
            assert!(
                enforce_mcp_tool_allowed(scope, "shell").is_err(),
                "Alias 'shell' must be blocked under {:?}",
                scope
            );
            assert!(names.iter().any(|n| n == "get_project_context"));
        }

        assert!(enforce_mcp_tool_allowed(McpScope::ReadOnly, "write").is_err());
        assert!(enforce_mcp_tool_allowed(McpScope::ReadOnly, "read").is_ok());
        assert!(enforce_mcp_tool_allowed(McpScope::StudioAuthor, "write").is_ok());
        assert!(enforce_mcp_tool_allowed(McpScope::StudioAuthor, "render_video").is_err());
        assert!(enforce_mcp_tool_allowed(McpScope::StudioRender, "render_video").is_ok());
    }
}
