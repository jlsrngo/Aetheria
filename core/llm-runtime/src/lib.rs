//! Aetheria Agent / LLM Runtime (`llm-runtime`).
//!
//! Owns session orchestration, agent turn loops, LLM provider adapters, production & workspace
//! tools, MCP stdio/HTTP servers, local-CLI bridges, credential storage, and workspace isolation.

pub mod aetheria;
pub mod binary_locator;
pub mod bridge;
pub mod cred_store;
pub mod diff;
pub mod file_changes;
pub mod file_search;
pub mod file_text_extract;
pub mod files;
pub mod film;
pub mod knowledge;
pub mod mcp;
pub mod network;
pub mod paths;
pub mod provider;
pub mod question;
pub mod server_auth;
pub mod session;
pub mod tool;

/// Re-export `scene_core` as `engine` so LLM production tools address the 3D core cleanly.
pub use scene_core as engine;

pub const ENGINE_VERSION: &str = "1.3.0-rust";
