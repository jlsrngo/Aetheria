//! History conversion & formatting for OpenAI/OpenCode compatible LLM turns.

mod chat_messages;
mod failures;
mod image_budget;

#[cfg(test)]
mod tests;

pub use chat_messages::{build_chat_messages, build_chat_messages_with_options};
pub use image_budget::{
    bound_inline_images, bound_inline_images_with_count_and_bytes, bound_inline_images_with_limits,
    count_active_inline_images, IMAGE_BUDGET_MAX_COUNT, IMAGE_BUDGET_TARGET_BYTES,
    IMAGE_BUDGET_TARGET_COUNT, IMAGE_BUDGET_TRIGGER_BYTES,
};

pub(crate) use failures::{
    collect_turn_completion_blockers, collect_unresolved_mutating_or_verify_failures,
};
