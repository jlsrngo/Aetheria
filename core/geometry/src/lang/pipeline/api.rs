//! Public Sculta-Pipe evaluation entry points.
use super::prelude::*;
use super::*;

pub fn eval_pipe(scene: &mut Scene, src: &str) -> Result<(), String> {
    eval_pipe_typed(scene, src).map_err(|e| e.to_string())
}

pub fn eval_pipe_typed(scene: &mut Scene, src: &str) -> Result<(), crate::lang::LangError> {
    let toks = tokenize(src).map_err(crate::lang::LangError::Message)?;
    let mut vars = HashMap::new();
    for (k, &v) in scene.scalars() {
        vars.insert(k.clone(), Val::Num(v));
    }
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
        stmts: 0,
        comp_steps: 0,
        macro_depth: 0,
        macro_calls: 0,
        scene,
        vars,
        macros: HashMap::new(),
        last_stmt_bare_selector: None,
        pending_group: None,
        bool_read_depth: 0,
        consumed_reads: Vec::new(),
        refined_reads: Vec::new(),
        invariant_err: None,
    };
    p.run().map_err(|msg| {
        p.invariant_err
            .take()
            .unwrap_or(crate::lang::LangError::Message(msg))
    })
}
