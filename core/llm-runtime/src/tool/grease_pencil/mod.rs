
mod definition;
mod dispatch;

#[cfg(test)]
mod tests;

pub const GREASE_PENCIL_GBNF: &str =
    include_str!("../../../../../grammar/aetheria_grease_pencil.gbnf");

pub use definition::grease_pencil_tool_definition;
pub use dispatch::execute_grease_pencil;
