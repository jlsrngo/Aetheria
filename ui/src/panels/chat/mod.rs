pub mod attachments;
pub mod lightbox;
pub mod question_card;
pub mod queued_prompts;
pub mod subagent_bar;
pub mod types;
pub mod view;

pub use attachments::{AttachmentKind, ChatAttachment};
pub use lightbox::ImageLightboxState;
pub use question_card::QuestionPromptCardState;
pub use queued_prompts::{PromptQueue, QueuedPrompt};
pub use subagent_bar::{SubagentBarState, SubagentEntry, SubagentStatus};
pub use types::{ChatMessage, ChatPanelState, ChatRole};
pub use view::ChatPanel;
