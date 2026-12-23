pub mod aetheria_logo;
pub mod app_footer;
pub mod app_header;
pub mod app_layout;
pub mod badge;
pub mod button;
pub mod card;
pub mod dialog;
pub mod error_boundary;
pub mod input;
pub mod notice_modal;
pub mod primitives;
pub mod textarea;

pub use aetheria_logo::{aetheria_emblem, render_aetheria_logo};
pub use app_footer::render_app_footer;
pub use app_header::render_app_header;
pub use app_layout::render_app_layout;
pub use badge::{BadgeSpec, BadgeVariant};
pub use button::{ButtonSize, ButtonSpec, ButtonVariant};
pub use card::CardSpec;
pub use dialog::DialogSpec;
pub use error_boundary::ErrorBoundaryState;
pub use input::InputSpec;
pub use notice_modal::NoticeModalSpec;
pub use primitives::{
    card_box, centered_page_shell, dropdown_pill_button, empty_state, icon_pill_button, kv_row,
    modal_backdrop, panel_header, pill_badge, pill_button, pill_group, popup_card, popup_header,
    primary_pill_button, rounded_input_box, search_input_box, secondary_pill_button, section_card,
    status_badge,
};
pub use textarea::TextareaSpec;
