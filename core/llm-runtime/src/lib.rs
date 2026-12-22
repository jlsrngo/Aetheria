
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

pub use scene_core as engine;

pub const ENGINE_VERSION: &str = "1.3.0-rust";
