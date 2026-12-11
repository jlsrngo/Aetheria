//! Sculta-Pipe: Declarative pipeline modeling dialect (`name = prim(...) | op(...)`).
//!
//! Grammar overview:
//!   stmt  := ID '=' expr | expr
//!   expr  := pipe_item ('|' pipe_item)*
//!   item  := call | ID | scalar_expr | tuple | list
//!   call  := ID '(' [arg (',' arg)*] ')'
//!   arg   := [ID '='] expr

mod api;
mod eval;
mod lexer;
mod parser;
mod pipe;
mod prelude;
mod signatures;
mod util;
mod value;

pub use api::{eval_pipe, eval_pipe_typed};

pub(crate) use lexer::*;
pub(crate) use parser::*;
pub(crate) use signatures::*;
pub(crate) use util::*;
pub(crate) use value::*;
