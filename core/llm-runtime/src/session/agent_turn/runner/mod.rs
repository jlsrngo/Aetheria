//! Autonomous Agent Turn Execution Loop (Orchestrator).
//! Delegates HTTP recovery (`step_http`), XML recovery (`xml_tool_parser`),
//! parallel tool execution (`tool_batch`), and persistence/synthesis (`turn_finalize`).

mod budget;
mod compaction;
mod connection;
mod events;
mod model_config;
mod no_tool_calls;
mod prompt;
mod response;
mod run;
mod state;
mod steering;
mod user_message;

#[cfg(test)]
mod tests;

pub use run::run_agent_turn;

pub(crate) use model_config::{
    find_model_config, local_bridge_supports_reasoning_effort,
    model_supports_reasoning_from_config, model_supports_vision_from_config,
    resolve_session_reasoning_effort,
};

/// Returns general coordinator tools (`General` profile â€” full catalog minus subagent-only audio).
#[cfg(test)]
fn build_main_coordinator_tools() -> Vec<serde_json::Value> {
    crate::tool::profiles::filter_tools_for_profile(
        crate::tool::profiles::ToolProfile::General,
        crate::tool::build_tool_definitions(),
    )
}
