use super::prelude::*;
use super::*;

#[derive(Clone)]
pub(crate) struct MacroParam {
    pub(crate) name: String,
    pub(crate) default_range: Option<(usize, usize)>,
}

#[derive(Clone)]
pub(crate) struct MacroDef {
    pub(crate) params: Vec<MacroParam>,
    pub(crate) body_start: usize,
    pub(crate) body_end: usize,
}

pub(crate) struct Parser<'a> {
    pub(crate) toks: Vec<(Tok, usize)>,
    pub(crate) pos: usize,
    pub(crate) depth: usize,
    pub(crate) stmts: usize,
    pub(crate) comp_steps: usize,
    pub(crate) macro_depth: usize,
    pub(crate) macro_calls: usize,
    pub(crate) scene: &'a mut Scene,
    pub(crate) vars: HashMap<String, Val>,
    pub(crate) macros: HashMap<String, MacroDef>,
    pub(crate) last_stmt_bare_selector: Option<(usize, String, String)>,
    pub(crate) pending_group: Option<String>,
    pub(crate) bool_read_depth: usize,
    pub(crate) consumed_reads: Vec<String>,
    pub(crate) refined_reads: Vec<String>,
    pub(crate) invariant_err: Option<crate::lang::LangError>,
}

#[inline]
pub(crate) fn is_boolean_op(name: &str) -> bool {
    matches!(name, "add" | "union" | "cut" | "sub" | "diff" | "intersect")
}

#[inline]
pub(crate) fn is_inplace_refinement_op(name: &str) -> bool {
    matches!(
        name,
        "bevel"
            | "shell"
            | "extrude"
            | "inset"
            | "subsurf"
            | "subdiv"
            | "mat"
            | "material"
            | "color"
            | "decimate"
            | "lod"
            | "smooth"
            | "flat"
            | "solidify"
            | "wrap_shell"
            | "ffd"
            | "ellipsoid_recess"
            | "halfspace_profile"
            | "dyntopo"
            | "shrinkwrap"
            | "deform"
            | "unwrap"
            | "uv"
            | "remesh"
            | "bisect"
    )
}

impl<'a> Parser<'a> {
    pub(crate) fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(format!(
                "line {}: expression nesting exceeds limit ({MAX_PARSE_DEPTH})",
                self.line()
            ));
        }
        Ok(())
    }
    pub(crate) fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
    pub(crate) fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }
    pub(crate) fn line(&self) -> usize {
        self.toks[self.pos].1
    }
    pub(crate) fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].0.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    pub(crate) fn expect(&mut self, expected: &Tok) -> Result<(), String> {
        if self.peek() == expected {
            self.bump();
            Ok(())
        } else {
            Err(format!(
                "line {}: expected {}, got {}",
                self.line(),
                expected.describe(),
                self.peek().describe()
            ))
        }
    }

    pub(crate) fn run(&mut self) -> Result<(), String> {
        while !matches!(self.peek(), Tok::Eof) {
            while matches!(self.peek(), Tok::Newline) {
                self.bump();
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            self.stmts += 1;
            let max_stmts = self.scene.max_statements;
            if max_stmts > 0 && self.stmts > max_stmts {
                return Err(format!(
                    "script exceeds maximum statement limit ({max_stmts})"
                ));
            }
            self.parse_stmt()?;
            if !matches!(self.peek(), Tok::Newline | Tok::Eof) {
                return Err(format!(
                    "line {}: unexpected {} after end of statement (one statement per line, or separate with ';')",
                    self.line(),
                    self.peek().describe()
                ));
            }
            while matches!(self.peek(), Tok::Newline) {
                self.bump();
            }
        }
        if let Some((line, name, sel)) = self.last_stmt_bare_selector.take() {
            let fallback = self.scene.last_part_name().unwrap_or("none").to_string();
            if self.scene.strict_manifold {
                return Err(format!(
                    "line {line}: '{name} = {sel}' evaluates to selector keyword '{sel}', not a part (no part '{name}' was created; export would fall back to '{fallback}')"
                ));
            }
            self.scene.push_warning(format!(
                "line {line}: '{name} = {sel}' evaluates to selector keyword '{sel}', not a part; exporting '{fallback}'"
            ));
        }
        Ok(())
    }

    pub(crate) fn map_scene_err(&mut self, ctx: &str, err: crate::core::SceneError) -> String {
        let typed = crate::lang::LangError::from_scene(ctx, err);
        let msg = typed.to_string();
        if typed.is_invariant_violation() {
            self.invariant_err = Some(typed);
        }
        msg
    }

    pub(crate) fn parse_stmt(&mut self) -> Result<(), String> {
        let stmt_line = self.line();
        self.last_stmt_bare_selector = None;
        self.pending_group = None;
        self.consumed_reads.clear();
        self.refined_reads.clear();
        if matches!(self.peek(), Tok::Ident(s) if s == "def")
            && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Eq))
        {
            return self.parse_def_stmt();
        }
        if let Tok::Ident(name) = self.peek().clone() {
            if self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Eq) {
                if is_reserved_constant(&name) {
                    return Err(format!(
                        "line {stmt_line}: cannot assign to built-in constant '{name}'"
                    ));
                }
                self.bump();
                self.bump();
                let rhs_start = self.pos;
                let val = self.parse_pipe()?;
                let rhs_end = self.pos;
                if rhs_end == rhs_start + 1 {
                    if let Tok::Ident(ref rhs_id) = self.toks[rhs_start].0 {
                        if is_bare_selector_kw(rhs_id) && matches!(&val, Val::Str(s) if s == rhs_id)
                        {
                            self.last_stmt_bare_selector =
                                Some((stmt_line, name.clone(), rhs_id.clone()));
                        }
                    }
                }
                let stored_val = match val {
                    Val::Mesh(m) => {
                        if !name.starts_with('_') {
                            let ctx = format!("line {stmt_line}");
                            self.scene
                                .set_part(name.clone(), m)
                                .map_err(|e| self.map_scene_err(&ctx, e))?;
                            if let Some(grp) = self.pending_group.take() {
                                self.scene
                                    .set_part_group(&name, grp)
                                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                            }
                            for consumed in std::mem::take(&mut self.consumed_reads) {
                                if consumed != name {
                                    self.scene.mark_consumed_operand(&consumed);
                                }
                            }
                            let dst_bb = self.scene.get_part(&name).ok().map(|p| p.aabb());
                            for refined in std::mem::take(&mut self.refined_reads) {
                                if refined != name {
                                    if let (Some(dbb), Ok(src)) =
                                        (dst_bb, self.scene.get_part(&refined))
                                    {
                                        if dbb.is_valid() && src.aabb().overlaps(&dbb, 0.0) {
                                            self.scene.mark_consumed_operand(&refined);
                                        }
                                    }
                                }
                            }
                            Val::Mesh(
                                (**self
                                    .scene
                                    .get_part(&name)
                                    .map_err(|e| format!("line {stmt_line}: {e}"))?)
                                .clone(),
                            )
                        } else {
                            Val::Mesh(m)
                        }
                    }
                    Val::Num(n) => {
                        if !name.starts_with('_') && n.is_finite() {
                            self.scene.set_scalar(name.clone(), n);
                        }
                        Val::Num(n)
                    }
                    other => other,
                };
                self.vars.insert(name, stored_val);
                return Ok(());
            }
        }
        let val = self.parse_pipe()?;
        let pending_consumed = std::mem::take(&mut self.consumed_reads);
        let pending_refined = std::mem::take(&mut self.refined_reads);
        if let Val::Mesh(m) = val {
            if self.scene.part_names().is_empty() {
                let ctx = format!("line {stmt_line}");
                self.scene
                    .set_part("result", m)
                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                for consumed in pending_consumed {
                    if consumed != "result" {
                        self.scene.mark_consumed_operand(&consumed);
                    }
                }
                let dst_bb = self.scene.get_part("result").ok().map(|p| p.aabb());
                for refined in pending_refined {
                    if refined != "result" {
                        if let (Some(dbb), Ok(src)) = (dst_bb, self.scene.get_part(&refined)) {
                            if dbb.is_valid() && src.aabb().overlaps(&dbb, 0.0) {
                                self.scene.mark_consumed_operand(&refined);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn parse_def_stmt(&mut self) -> Result<(), String> {
        let def_line = self.line();
        self.bump();
        let macro_name = match self.bump() {
            Tok::Ident(s) => s,
            other => {
                return Err(format!(
                    "line {def_line}: expected macro name after 'def', got {}",
                    other.describe()
                ))
            }
        };
        if is_builtin_name(&macro_name) {
            return Err(format!(
                "line {def_line}: cannot redefine built-in '{macro_name}'"
            ));
        }
        self.expect(&Tok::LParen)?;
        let mut params: Vec<MacroParam> = Vec::new();
        let mut seen_default = false;
        while !matches!(self.peek(), Tok::RParen | Tok::Eof) {
            let p_line = self.line();
            let pname = match self.bump() {
                Tok::Ident(s) => s,
                other => {
                    return Err(format!(
                        "line {p_line}: expected parameter name in macro '{macro_name}', got {}",
                        other.describe()
                    ))
                }
            };
            if params.iter().any(|p| p.name == pname) {
                return Err(format!(
                    "line {p_line}: duplicate parameter '{pname}' in macro '{macro_name}'"
                ));
            }
            let default_range = if matches!(self.peek(), Tok::Eq) {
                self.bump();
                let d_start = self.pos;
                let mut p_depth = 0usize;
                let mut b_depth = 0usize;
                while !matches!(self.peek(), Tok::Eof) {
                    if p_depth == 0
                        && b_depth == 0
                        && matches!(self.peek(), Tok::Comma | Tok::RParen)
                    {
                        break;
                    }
                    match self.peek() {
                        Tok::LParen => p_depth += 1,
                        Tok::RParen => p_depth = p_depth.saturating_sub(1),
                        Tok::LBracket => b_depth += 1,
                        Tok::RBracket => b_depth = b_depth.saturating_sub(1),
                        _ => {}
                    }
                    self.bump();
                }
                let d_end = self.pos;
                if d_start == d_end {
                    return Err(format!(
                        "line {p_line}: missing default expression for parameter '{pname}' in macro '{macro_name}'"
                    ));
                }
                seen_default = true;
                Some((d_start, d_end))
            } else {
                if seen_default {
                    return Err(format!(
                        "line {p_line}: non-default parameter '{pname}' follows default parameter in macro '{macro_name}'"
                    ));
                }
                None
            };
            params.push(MacroParam {
                name: pname,
                default_range,
            });
            if matches!(self.peek(), Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        self.expect(&Tok::Eq)?;
        let body_start = self.pos;
        let mut p_depth = 0usize;
        let mut b_depth = 0usize;
        while !matches!(self.peek(), Tok::Newline | Tok::Eof) {
            match self.peek() {
                Tok::LParen => p_depth += 1,
                Tok::RParen => {
                    if p_depth == 0 {
                        return Err(format!(
                            "line {}: unmatched ')' in macro '{macro_name}'",
                            self.line()
                        ));
                    }
                    p_depth -= 1;
                }
                Tok::LBracket => b_depth += 1,
                Tok::RBracket => {
                    if b_depth == 0 {
                        return Err(format!(
                            "line {}: unmatched ']' in macro '{macro_name}'",
                            self.line()
                        ));
                    }
                    b_depth -= 1;
                }
                _ => {}
            }
            self.bump();
        }
        if p_depth != 0 || b_depth != 0 {
            return Err(format!(
                "line {def_line}: unclosed delimiter in macro '{macro_name}'"
            ));
        }
        let body_end = self.pos;
        if body_start == body_end {
            return Err(format!(
                "line {def_line}: macro '{macro_name}' requires a body expression after '='"
            ));
        }
        self.macros.insert(
            macro_name,
            MacroDef {
                params,
                body_start,
                body_end,
            },
        );
        Ok(())
    }

    pub(crate) fn parse_pipe(&mut self) -> Result<Val, String> {
        self.enter()?;
        let res = (|| {
            let head_start = self.pos;
            let mut cur = self.parse_add()?;
            let head_ident = if self.pos == head_start + 1 {
                if let Tok::Ident(ref id) = self.toks[head_start].0 {
                    Some(id.clone())
                } else {
                    None
                }
            } else {
                None
            };
            let mut used_bool_op = false;
            let mut used_refine_op = false;
            while matches!(self.peek(), Tok::Pipe) {
                self.bump();
                let line = self.line();
                let op_name = match self.bump() {
                    Tok::Ident(s) => s,
                    other => {
                        return Err(format!(
                            "line {line}: expected op name after '|', got {}",
                            other.describe()
                        ))
                    }
                };
                let is_bool = is_boolean_op(&op_name);
                if is_inplace_refinement_op(&op_name) {
                    used_refine_op = true;
                }
                if is_bool {
                    self.bool_read_depth += 1;
                }
                let args_res = self.parse_call_args();
                if is_bool {
                    self.bool_read_depth = self.bool_read_depth.saturating_sub(1);
                    used_bool_op = true;
                }
                let (pos_args, kw_args) = args_res?;
                let base =
                    self.mesh_or_union(cur, &format!("line {line}: pipe into '{op_name}'"))?;
                let next_mesh = self.apply_pipe_op(base, &op_name, pos_args, kw_args, line)?;
                cur = Val::Mesh(next_mesh);
            }
            if let Some(id) = head_ident {
                if self.scene.get_part(&id).is_ok() {
                    if used_bool_op {
                        self.consumed_reads.push(id);
                    } else if used_refine_op {
                        self.refined_reads.push(id);
                    }
                }
            }
            Ok(cur)
        })();
        self.leave();
        res
    }

    pub(crate) fn parse_add(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_mul()?;
        while matches!(self.peek(), Tok::Plus | Tok::Minus) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_mul()?;
            let ctx = format!("line {line}: arithmetic");
            let a = lhs.as_num(&ctx)?;
            let b = rhs.as_num(&ctx)?;
            let r = if op == Tok::Plus { a + b } else { a - b };
            lhs = Val::Num(check_finite(r, &ctx)?);
        }
        Ok(lhs)
    }

    pub(crate) fn parse_mul(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_unary()?;
        while matches!(self.peek(), Tok::Star | Tok::Slash | Tok::Percent) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_unary()?;
            let ctx = format!("line {line}: arithmetic");
            let a = lhs.as_num(&ctx)?;
            let b = rhs.as_num(&ctx)?;
            let r = match op {
                Tok::Star => a * b,
                Tok::Slash => a / b,
                _ => floored_rem(a, b).ok_or_else(|| format!("{ctx}: '%' by zero"))?,
            };
            lhs = Val::Num(check_finite(r, &ctx)?);
        }
        Ok(lhs)
    }

    pub(crate) fn parse_unary(&mut self) -> Result<Val, String> {
        self.enter()?;
        let res = if matches!(self.peek(), Tok::Minus) {
            let line = self.line();
            self.bump();
            let v = self.parse_unary()?;
            Ok(Val::Num(-v.as_num(&format!("line {line}: unary '-'"))?))
        } else if matches!(self.peek(), Tok::Plus) {
            self.bump();
            self.parse_unary()
        } else {
            self.parse_postfix()
        };
        self.leave();
        res
    }

    pub(crate) fn parse_postfix(&mut self) -> Result<Val, String> {
        let is_var_ident = matches!(self.peek(), Tok::Ident(_))
            && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::LParen));
        let mut val = self.parse_atom()?;
        if is_var_ident && matches!(val, Val::List(_)) {
            while matches!(self.peek(), Tok::LBracket) {
                let line = self.line();
                self.bump();
                let idx_val = self.parse_pipe()?;
                self.expect(&Tok::RBracket)?;
                let ctx = format!("line {line}: index");
                let idx_f = idx_val.as_num(&ctx)?;
                if !idx_f.is_finite() || idx_f.fract().abs() > 1e-9 {
                    return Err(format!("{ctx}: index must be an integer (got {idx_f})"));
                }
                let raw = idx_f.round() as isize;
                val = match val {
                    Val::List(items) => {
                        let len = items.len() as isize;
                        let resolved = if raw < 0 { len + raw } else { raw };
                        if resolved < 0 || resolved >= len {
                            return Err(format!("{ctx}: index {raw} out of bounds for length {len}"));
                        }
                        items[resolved as usize].clone()
                    }
                    _ => return Err(format!("{ctx}: cannot index non-list value")),
                };
            }
        }
        Ok(val)
    }

    pub(crate) fn parse_atom(&mut self) -> Result<Val, String> {
        let line = self.line();
        match self.bump() {
            Tok::Num(n) => Ok(Val::Num(n)),
            Tok::Str(s) => Ok(Val::Str(s)),
            Tok::LParen => {
                if matches!(self.peek(), Tok::RParen) {
                    self.bump();
                    return Ok(Val::List(Vec::new()));
                }
                let first = self.parse_pipe()?;
                if matches!(self.peek(), Tok::Comma) {
                    let mut items = vec![first];
                    while matches!(self.peek(), Tok::Comma) {
                        self.bump();
                        if matches!(self.peek(), Tok::RParen) {
                            break;
                        }
                        items.push(self.parse_pipe()?);
                    }
                    self.expect(&Tok::RParen)?;
                    Ok(Val::List(items))
                } else {
                    self.expect(&Tok::RParen)?;
                    Ok(first)
                }
            }
            Tok::LBracket => {
                if let Some(for_pos) = self.find_list_comp_for() {
                    return self.parse_list_comp(self.pos, for_pos, line);
                }
                let mut items = Vec::new();
                while !matches!(self.peek(), Tok::RBracket | Tok::Eof) {
                    items.push(self.parse_pipe()?);
                    if matches!(self.peek(), Tok::Comma) {
                        self.bump();
                    } else {
                        break;
                    }
                }
                self.expect(&Tok::RBracket)?;
                Ok(Val::List(items))
            }
            Tok::Ident(id) => {
                if matches!(self.peek(), Tok::LParen) {
                    let is_bool = is_boolean_op(&id);
                    if is_bool {
                        self.bool_read_depth += 1;
                    }
                    let args_res = self.parse_call_args_named();
                    if is_bool {
                        self.bool_read_depth = self.bool_read_depth.saturating_sub(1);
                    }
                    let (pos_args, kw_args, arg_names) = args_res?;
                    if is_inplace_refinement_op(&id) {
                        if let Some(Some(src_name)) = arg_names.pos.first() {
                            if self.scene.get_part(src_name).is_ok() {
                                self.refined_reads.push(src_name.clone());
                            }
                        }
                    }
                    return self.eval_call(&id, pos_args, kw_args, &arg_names, line);
                }
                match id.as_str() {
                    "true" | "True" => Ok(Val::Bool(true)),
                    "false" | "False" => Ok(Val::Bool(false)),
                    "pi" | "PI" => Ok(Val::Num(PI)),
                    _ => {
                        if let Some(v) = self.vars.get(&id) {
                            if self.bool_read_depth > 0 && self.scene.get_part(&id).is_ok() {
                                self.consumed_reads.push(id.clone());
                            }
                            Ok(v.clone())
                        } else if let Ok(m) = self.scene.get_part(&id) {
                            if self.bool_read_depth > 0 {
                                self.consumed_reads.push(id.clone());
                            }
                            Ok(Val::Mesh((**m).clone()))
                        } else if is_bare_selector_kw(id.as_str()) {
                            Ok(Val::Str(id))
                        } else {
                            let mut candidates: Vec<String> = self.vars.keys().cloned().collect();
                            for p in self.scene.part_names() {
                                if !self.vars.contains_key(&p) {
                                    candidates.push(p);
                                }
                            }
                            let lower = id.to_lowercase();
                            let best = candidates
                                .iter()
                                .map(|k| (edit_distance(&lower, &k.to_lowercase()), k.as_str()))
                                .min();
                            let hint = match best {
                                Some((d, k)) if d <= 2.max(id.len() / 3) => {
                                    format!(" (did you mean '{k}'?)")
                                }
                                _ => String::new(),
                            };
                            Err(format!("line {line}: unknown identifier '{id}'{hint}"))
                        }
                    }
                }
            }
            other => Err(format!("line {line}: unexpected {}", other.describe())),
        }
    }

    pub(crate) fn find_list_comp_for(&self) -> Option<usize> {
        let mut k = self.pos;
        let mut p_depth = 0usize;
        let mut b_depth = 0usize;
        while k < self.toks.len() {
            match &self.toks[k].0 {
                Tok::Eof => return None,
                Tok::LParen => p_depth += 1,
                Tok::RParen => p_depth = p_depth.saturating_sub(1),
                Tok::LBracket => b_depth += 1,
                Tok::RBracket => {
                    if b_depth == 0 && p_depth == 0 {
                        return None;
                    }
                    b_depth = b_depth.saturating_sub(1);
                }
                Tok::Comma if p_depth == 0 && b_depth == 0 => return None,
                Tok::Ident(s) if p_depth == 0 && b_depth == 0 && s == "for" => return Some(k),
                _ => {}
            }
            k += 1;
        }
        None
    }

    pub(crate) fn parse_list_comp(
        &mut self,
        body_start: usize,
        for_pos: usize,
        line: usize,
    ) -> Result<Val, String> {
        let ctx = format!("line {line}: list comprehension");
        if body_start == for_pos {
            return Err(format!("{ctx}: missing expression before 'for'"));
        }
        self.pos = for_pos + 1;
        let var_name = match self.bump() {
            Tok::Ident(s) if !matches!(s.as_str(), "for" | "in" | "def") => s,
            other => {
                return Err(format!(
                    "{ctx}: expected loop variable name after 'for', got {}",
                    other.describe()
                ))
            }
        };
        match self.bump() {
            Tok::Ident(ref s) if s == "in" => {}
            other => {
                return Err(format!(
                    "{ctx}: expected 'in' after '{var_name}', got {}",
                    other.describe()
                ))
            }
        }
        match self.bump() {
            Tok::Ident(ref s) if s == "range" => {}
            other => {
                return Err(format!(
                    "{ctx}: expected 'range(...)' after 'in', got {}",
                    other.describe()
                ))
            }
        }
        let (r_pos, r_kw) = self.parse_call_args()?;
        if !r_kw.is_empty() {
            return Err(format!("{ctx}: range() accepts positional arguments only"));
        }
        let (start, stop, step) = match r_pos.len() {
            1 => (0i64, whole_int(r_pos[0].as_num(&ctx)?, &ctx)?, 1i64),
            2 => (
                whole_int(r_pos[0].as_num(&ctx)?, &ctx)?,
                whole_int(r_pos[1].as_num(&ctx)?, &ctx)?,
                1i64,
            ),
            3 => (
                whole_int(r_pos[0].as_num(&ctx)?, &ctx)?,
                whole_int(r_pos[1].as_num(&ctx)?, &ctx)?,
                whole_int(r_pos[2].as_num(&ctx)?, &ctx)?,
            ),
            n => return Err(format!("{ctx}: range() takes 1 to 3 arguments, got {n}")),
        };
        if step == 0 {
            return Err(format!("{ctx}: range() step must not be 0"));
        }
        self.expect(&Tok::RBracket)?;
        let after_bracket = self.pos;

        let count_i64: i64 = if step > 0 {
            if stop <= start {
                0
            } else {
                (stop - start + step - 1) / step
            }
        } else if stop >= start {
            0
        } else {
            (start - stop + (-step) - 1) / (-step)
        };
        if count_i64 as usize > MAX_COMP_ITERS {
            return Err(format!(
                "{ctx}: range count ({count_i64}) exceeds limit ({MAX_COMP_ITERS})"
            ));
        }
        let count = count_i64 as usize;

        let prev_var = self.vars.get(&var_name).cloned();
        let eval_res: Result<Vec<Val>, String> = (|| {
            let mut out = Vec::with_capacity(count);
            for idx in 0..count {
                self.comp_steps += 1;
                if self.comp_steps > MAX_TOTAL_COMP_STEPS {
                    return Err(format!(
                        "{ctx}: total list comprehension iterations exceed limit ({MAX_TOTAL_COMP_STEPS})"
                    ));
                }
                let cur_val = start + (idx as i64) * step;
                self.vars.insert(var_name.clone(), Val::Num(cur_val as f64));
                self.pos = body_start;
                let item = self.parse_pipe()?;
                if self.pos != for_pos {
                    return Err(format!(
                        "line {}: unexpected {} before 'for' in list comprehension",
                        self.line(),
                        self.peek().describe()
                    ));
                }
                out.push(item);
            }
            Ok(out)
        })();

        match prev_var {
            Some(v) => {
                self.vars.insert(var_name, v);
            }
            None => {
                self.vars.remove(&var_name);
            }
        }
        self.pos = after_bracket;
        Ok(Val::List(eval_res?))
    }

    pub(crate) fn eval_macro_call(
        &mut self,
        name: &str,
        mdef: MacroDef,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<Val, String> {
        let ctx = format!("line {line}: {name}()");
        if self.macro_depth >= MAX_MACRO_DEPTH {
            return Err(format!(
                "{ctx}: macro call depth exceeds limit ({MAX_MACRO_DEPTH})"
            ));
        }
        self.macro_calls += 1;
        if self.macro_calls > MAX_MACRO_CALLS {
            return Err(format!(
                "{ctx}: total macro calls exceed limit ({MAX_MACRO_CALLS})"
            ));
        }
        if pos.len() > mdef.params.len() {
            return Err(format!(
                "{ctx}: takes at most {} positional argument(s), got {}",
                mdef.params.len(),
                pos.len()
            ));
        }
        let param_names: Vec<&str> = mdef.params.iter().map(|p| p.name.as_str()).collect();
        check_allowed_kwargs(&kw, &param_names, &ctx)?;
        for (i, p) in mdef.params.iter().enumerate() {
            if i < pos.len() && kw.contains_key(&p.name) {
                return Err(format!(
                    "{ctx}: parameter '{}' passed both positionally and by keyword",
                    p.name
                ));
            }
        }

        let saved_pos = self.pos;
        self.macro_depth += 1;
        let mut shadowed: Vec<(String, Option<Val>)> = Vec::with_capacity(mdef.params.len());

        let result: Result<Val, String> = (|| {
            for (i, param) in mdef.params.iter().enumerate() {
                let val = if i < pos.len() {
                    pos[i].clone()
                } else if let Some(v) = kw.get(&param.name) {
                    v.clone()
                } else if let Some((d_start, d_end)) = param.default_range {
                    self.pos = d_start;
                    let v = self.parse_pipe()?;
                    if self.pos != d_end {
                        return Err(format!(
                            "line {}: unexpected {} in default value for parameter '{}'",
                            self.line(),
                            self.peek().describe(),
                            param.name
                        ));
                    }
                    v
                } else {
                    return Err(format!("{ctx}: missing required argument '{}'", param.name));
                };
                let old = self.vars.insert(param.name.clone(), val);
                shadowed.push((param.name.clone(), old));
            }
            self.pos = mdef.body_start;
            let val = self.parse_pipe()?;
            if self.pos != mdef.body_end {
                return Err(format!(
                    "line {}: unexpected {} in body of macro '{name}'",
                    self.line(),
                    self.peek().describe()
                ));
            }
            Ok(val)
        })();

        for (pname, old) in shadowed.into_iter().rev() {
            match old {
                Some(v) => {
                    self.vars.insert(pname, v);
                }
                None => {
                    self.vars.remove(&pname);
                }
            }
        }
        self.pos = saved_pos;
        self.macro_depth = self.macro_depth.saturating_sub(1);
        result
    }

    pub(crate) fn parse_call_args(&mut self) -> Result<(Vec<Val>, HashMap<String, Val>), String> {
        let (pos, kw, _) = self.parse_call_args_named()?;
        Ok((pos, kw))
    }

    pub(crate) fn parse_call_args_named(&mut self) -> Result<ParsedCallArgs, String> {
        self.expect(&Tok::LParen)?;
        let mut pos_args = Vec::new();
        let mut kw_args = HashMap::new();
        let mut names = ArgNames::default();
        while !matches!(self.peek(), Tok::RParen | Tok::Eof) {
            if let Tok::Ident(k) = self.peek().clone() {
                if self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Eq) {
                    if kw_args.contains_key(&k) {
                        return Err(format!(
                            "line {}: duplicate keyword argument '{k}'",
                            self.line()
                        ));
                    }
                    self.bump();
                    self.bump();
                    let arg_start = self.pos;
                    let v = self.parse_pipe()?;
                    if self.pos == arg_start + 1 {
                        if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                            names.kw.insert(k.clone(), id.clone());
                        }
                    }
                    kw_args.insert(k, v);
                } else {
                    let arg_start = self.pos;
                    let v = self.parse_pipe()?;
                    let arg_name = if self.pos == arg_start + 1 {
                        if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                            Some(id.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    pos_args.push(v);
                    names.pos.push(arg_name);
                }
            } else {
                let arg_start = self.pos;
                let v = self.parse_pipe()?;
                let arg_name = if self.pos == arg_start + 1 {
                    if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                        Some(id.clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                pos_args.push(v);
                names.pos.push(arg_name);
            }
            if matches!(self.peek(), Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        Ok((pos_args, kw_args, names))
    }
}
