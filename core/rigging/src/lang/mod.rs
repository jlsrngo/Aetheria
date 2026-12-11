//! Rig-Pipe Grammar (GBNF), Parser, and Transactional Evaluator (`rig-lang`).
//!
//! Exact compositional mirror of `forma-lang` (`forma_pipe.gbnf`) and `motion-lang`
//! (`aetheria_motion.gbnf`). Enables LLMs to author arbitrary rigs (humanoid, quadruped,
//! dragon, spider, vehicle, mech, prop) with transactional rollback on any error.

use geometry::core::PolyMesh;
use glam::{Quat, Vec3};
use crate::core::{
    bind_forma_mesh_auto, bind_forma_mesh_geodesic_voxel, bind_forma_mesh_rigid, DriverChannel,
    JointLimits, RigBone, RigConstraint, RigSystem,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Embedded formal GBNF grammar for Rig-Pipe constrained LLM decoding.
pub const SPEC_RIG_GBNF: &str = include_str!("../../../../grammar/aetheria_rig.gbnf");

/// Deterministic observation returned after evaluating a Rig-Pipe program.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigObservation {
    pub bone_count: usize,
    pub constraint_count: usize,
    pub control_count: usize,
    pub binding_count: usize,
    pub bone_names: Vec<String>,
    pub root_bones: Vec<String>,
}

#[derive(Debug, Clone)]
enum Val {
    Num(f32),
    Str(String),
    Ident(String),
    Vec3(Vec3),
    List(Vec<Val>),
}

impl Val {
    fn as_str(&self) -> Result<&str, String> {
        match self {
            Val::Str(s) | Val::Ident(s) => Ok(s.as_str()),
            _ => Err(format!("expected string/ident, got {self:?}")),
        }
    }

    fn as_opt_str(&self) -> Result<Option<String>, String> {
        match self {
            Val::Ident(s) if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("null") => {
                Ok(None)
            }
            Val::Str(s) if s.is_empty() => Ok(None),
            Val::Str(s) | Val::Ident(s) => Ok(Some(s.clone())),
            _ => Err(format!("expected optional string/none, got {self:?}")),
        }
    }

    fn as_num(&self) -> Result<f32, String> {
        match self {
            Val::Num(n) => Ok(*n),
            _ => Err(format!("expected number, got {self:?}")),
        }
    }

    fn as_vec3(&self) -> Result<Vec3, String> {
        match self {
            Val::Vec3(v) => Ok(*v),
            _ => Err(format!("expected vec3 (x,y,z), got {self:?}")),
        }
    }

    fn as_list(&self) -> Result<&[Val], String> {
        match self {
            Val::List(items) => Ok(items.as_slice()),
            _ => Err(format!("expected list [...], got {self:?}")),
        }
    }
}

#[derive(Debug, Clone)]
struct Arg {
    name: Option<String>,
    value: Val,
}

#[derive(Debug, Clone)]
struct Stmt {
    op: String,
    args: Vec<Arg>,
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() || b == b';' {
                self.pos += 1;
            } else if b == b'#' {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
            } else if b == b'/' && self.bytes.get(self.pos + 1) == Some(&b'/') {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            other => Err(format!(
                "parse error at byte {}: expected '{}', found {:?}",
                self.pos,
                expected as char,
                other.map(|c| c as char)
            )),
        }
    }

    fn parse_ident(&mut self) -> Result<String, String> {
        self.skip_ws();
        let start = self.pos;
        match self.peek() {
            Some(b) if b.is_ascii_alphabetic() || b == b'_' => self.pos += 1,
            _ => return Err(format!("expected identifier at byte {}", self.pos)),
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                self.pos += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .map(|s| s.to_string())
            .map_err(|e| e.to_string())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b == b'"' {
                let s = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|e| e.to_string())?
                    .to_string();
                self.pos += 1;
                return Ok(s);
            }
            if b == b'\\' {
                return Err(format!("unsupported escape in string at byte {}", self.pos));
            }
            self.pos += 1;
        }
        Err("unterminated string literal".into())
    }

    fn parse_number(&mut self) -> Result<f32, String> {
        self.skip_ws();
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut has_digit = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                has_digit = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    has_digit = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if !has_digit {
            return Err(format!("expected number at byte {}", start));
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|e| e.to_string())?;
        s.parse::<f32>()
            .map_err(|e| format!("invalid number '{s}': {e}"))
    }

    fn parse_vec3(&mut self) -> Result<Vec3, String> {
        self.expect_byte(b'(')?;
        let x = self.parse_number()?;
        self.expect_byte(b',')?;
        let y = self.parse_number()?;
        self.expect_byte(b',')?;
        let z = self.parse_number()?;
        self.expect_byte(b')')?;
        Ok(Vec3::new(x, y, z))
    }

    fn parse_list(&mut self) -> Result<Vec<Val>, String> {
        self.expect_byte(b'[')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(out);
        }
        loop {
            out.push(self.parse_value()?);
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    break;
                }
            } else if self.peek() == Some(b']') {
                self.pos += 1;
                break;
            } else {
                return Err(format!("expected ',' or ']' in list at byte {}", self.pos));
            }
        }
        Ok(out)
    }

    fn parse_value(&mut self) -> Result<Val, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => Ok(Val::Str(self.parse_string()?)),
            Some(b'(') => Ok(Val::Vec3(self.parse_vec3()?)),
            Some(b'[') => Ok(Val::List(self.parse_list()?)),
            Some(b) if b == b'-' || b.is_ascii_digit() => Ok(Val::Num(self.parse_number()?)),
            Some(b) if b.is_ascii_alphabetic() || b == b'_' => Ok(Val::Ident(self.parse_ident()?)),
            other => Err(format!(
                "unexpected token {:?} at byte {}",
                other.map(|c| c as char),
                self.pos
            )),
        }
    }

    fn parse_arg(&mut self) -> Result<Arg, String> {
        self.skip_ws();
        let saved = self.pos;
        if let Some(b) = self.peek() {
            if b.is_ascii_alphabetic() || b == b'_' {
                if let Ok(ident) = self.parse_ident() {
                    self.skip_ws();
                    if self.peek() == Some(b'=') {
                        self.pos += 1;
                        let value = self.parse_value()?;
                        return Ok(Arg {
                            name: Some(ident),
                            value,
                        });
                    }
                }
            }
        }
        self.pos = saved;
        let value = self.parse_value()?;
        Ok(Arg { name: None, value })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        let op = self.parse_ident()?;
        self.expect_byte(b'(')?;
        let mut args = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b')') {
            self.pos += 1;
            return Ok(Stmt { op, args });
        }
        loop {
            args.push(self.parse_arg()?);
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b')') {
                    self.pos += 1;
                    break;
                }
            } else if self.peek() == Some(b')') {
                self.pos += 1;
                break;
            } else {
                return Err(format!(
                    "expected ',' or ')' in call '{op}' at byte {}",
                    self.pos
                ));
            }
        }
        Ok(Stmt { op, args })
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        loop {
            self.skip_ws();
            if self.peek().is_none() {
                break;
            }
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }
}

fn get_arg<'a>(args: &'a [Arg], pos: usize, key: &str) -> Option<&'a Val> {
    if let Some(a) = args.iter().find(|a| a.name.as_deref() == Some(key)) {
        return Some(&a.value);
    }
    args.get(pos).filter(|a| a.name.is_none()).map(|a| &a.value)
}

fn require_arg<'a>(op: &str, args: &'a [Arg], pos: usize, key: &str) -> Result<&'a Val, String> {
    get_arg(args, pos, key)
        .ok_or_else(|| format!("{op}: missing required argument '{key}' (pos {pos})"))
}

fn execute_stmt(
    rig: &mut RigSystem,
    stmt: &Stmt,
    meshes: Option<&BTreeMap<String, PolyMesh>>,
) -> Result<(), String> {
    let op = stmt.op.as_str();
    let args = &stmt.args;
    match op {
        "bone" => {
            let id = require_arg(op, args, 0, "id")?.as_str()?.to_string();
            let parent = match get_arg(args, 1, "parent") {
                Some(v) => v.as_opt_str()?,
                None => None,
            };
            let head = require_arg(op, args, 2, "head")?.as_vec3()?;
            let tail = require_arg(op, args, 3, "tail")?.as_vec3()?;
            rig.skeleton
                .add_bone(RigBone::new(id, parent, head, tail))?;
        }
        "chain" => {
            let prefix = require_arg(op, args, 0, "prefix")?.as_str()?;
            let parent = match get_arg(args, 1, "parent") {
                Some(v) => v.as_opt_str()?,
                None => None,
            };
            let pts_val = require_arg(op, args, 2, "pts")?.as_list()?;
            let mut pts = Vec::with_capacity(pts_val.len());
            for item in pts_val {
                pts.push(item.as_vec3()?);
            }
            rig.skeleton.add_chain(prefix, parent, &pts)?;
        }
        "mirror" => {
            let from = require_arg(op, args, 0, "from")?.as_str()?;
            let to = require_arg(op, args, 1, "to")?.as_str()?;
            let axis_str = get_arg(args, 2, "axis")
                .map(|v| v.as_str())
                .transpose()?
                .unwrap_or("x");
            let axis = axis_str.chars().next().unwrap_or('x');
            rig.skeleton.mirror_bones(from, to, axis)?;
        }
        "limit" => {
            let bone_id = require_arg(op, args, 0, "bone")?.as_str()?;
            let min_deg = require_arg(op, args, 1, "min")?.as_vec3()?;
            let max_deg = require_arg(op, args, 2, "max")?.as_vec3()?;
            let bone = rig
                .skeleton
                .bones
                .get_mut(bone_id)
                .ok_or_else(|| format!("limit: bone '{bone_id}' not found"))?;
            bone.limits = Some(JointLimits::from_deg(min_deg, max_deg));
        }
        "ik" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let tip_bone = require_arg(op, args, 1, "tip")?.as_str()?.to_string();
            let chain_len = get_arg(args, 2, "chain")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(2.0)
                .max(1.0) as usize;
            let target = require_arg(op, args, 3, "target")?.as_vec3()?;
            let pole = get_arg(args, 4, "pole").map(|v| v.as_vec3()).transpose()?;
            let weight = get_arg(args, 5, "weight")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            if !rig.skeleton.bones.contains_key(&tip_bone) {
                return Err(format!("ik: tip bone '{tip_bone}' not found"));
            }
            let pole_angle_rad = get_arg(args, 6, "pole_angle")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0)
                .to_radians();
            let rot_weight = get_arg(args, 7, "rot_weight")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            let use_tail = get_arg(args, 8, "use_tail")
                .map(|v| v.as_num())
                .transpose()?
                .map(|n| n != 0.0)
                .unwrap_or(true);
            let solver = match get_arg(args, 9, "solver") {
                Some(v) => match v.as_opt_str()?.as_deref() {
                    Some("itasc") => crate::core::drivers::constraints::IkSolverKind::Itasc,
                    Some("fabrik") | None => {
                        crate::core::drivers::constraints::IkSolverKind::Fabrik
                    }
                    Some(other) => {
                        return Err(format!("ik: unknown solver '{other}' (fabrik|itasc)"))
                    }
                },
                None => crate::core::drivers::constraints::IkSolverKind::Fabrik,
            };
            rig.constraints.push(RigConstraint::IkChain {
                name,
                tip_bone,
                chain_len,
                target,
                pole,
                weight,
                pole_angle_rad,
                use_tail,
                rot_weight,
                solver,
                target_bone: get_arg(args, 10, "target_bone")
                    .map(|v| v.as_opt_str())
                    .transpose()?
                    .flatten(),
            });
        }
        "aim" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let target = require_arg(op, args, 2, "target")?.as_vec3()?;
            let weight = get_arg(args, 3, "weight")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            if !rig.skeleton.bones.contains_key(&bone) {
                return Err(format!("aim: bone '{bone}' not found"));
            }
            rig.constraints.push(RigConstraint::AimAt {
                name,
                bone,
                target,
                weight,
            });
        }
        "copy_rot" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let source = require_arg(op, args, 2, "source")?.as_str()?.to_string();
            let influence = get_arg(args, 3, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            if !rig.skeleton.bones.contains_key(&bone) {
                return Err(format!("copy_rot: bone '{bone}' not found"));
            }
            if !rig.skeleton.bones.contains_key(&source) {
                return Err(format!("copy_rot: source bone '{source}' not found"));
            }
            rig.constraints.push(RigConstraint::CopyRot {
                name,
                bone,
                source,
                influence,
            });
        }
        "ctrl" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let value = get_arg(args, 1, "value")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0);
            rig.set_control(name, value);
        }
        "driver" => {
            let bone = require_arg(op, args, 0, "bone")?.as_str()?.to_string();
            let ch_str = require_arg(op, args, 1, "channel")?.as_str()?;
            let channel = DriverChannel::parse(ch_str)
                .ok_or_else(|| format!("driver: invalid channel '{ch_str}'"))?;
            let source_ctrl = require_arg(op, args, 2, "ctrl")?.as_str()?.to_string();
            let multiplier = get_arg(args, 3, "mult")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            let offset = get_arg(args, 4, "offset")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0);
            if !rig.skeleton.bones.contains_key(&bone) {
                return Err(format!("driver: bone '{bone}' not found"));
            }
            rig.constraints.push(RigConstraint::Driver {
                bone,
                channel,
                source_ctrl,
                multiplier,
                offset,
            });
        }
        "pose" => {
            let bone_id = require_arg(op, args, 0, "bone")?.as_str()?;
            let rot_deg = get_arg(args, 1, "rot").map(|v| v.as_vec3()).transpose()?;
            let pos = get_arg(args, 2, "pos").map(|v| v.as_vec3()).transpose()?;
            let bone = rig
                .skeleton
                .bones
                .get_mut(bone_id)
                .ok_or_else(|| format!("pose: bone '{bone_id}' not found"))?;
            if let Some(r) = rot_deg {
                bone.local_rot = Quat::from_euler(
                    glam::EulerRot::XYZ,
                    r.x.to_radians(),
                    r.y.to_radians(),
                    r.z.to_radians(),
                );
            }
            if let Some(p) = pos {
                bone.local_pos = p;
            }
        }
        "bind_rigid" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?;
            let bone_id = require_arg(op, args, 1, "bone")?.as_str()?;
            if !rig.skeleton.bones.contains_key(bone_id) {
                return Err(format!("bind_rigid: bone '{bone_id}' not found"));
            }
            if let Some(mesh_map) = meshes {
                let mesh = mesh_map
                    .get(part)
                    .ok_or_else(|| format!("bind_rigid: mesh part '{part}' not provided"))?;
                let binding = bind_forma_mesh_rigid(part, mesh, &rig.skeleton, bone_id)?;
                rig.bindings.insert(part.to_string(), binding);
            }
        }
        "bind_auto" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?;
            let allowed: Option<Vec<String>> = match get_arg(args, 1, "bones") {
                Some(v) => {
                    let list = v.as_list()?;
                    let mut names = Vec::with_capacity(list.len());
                    for item in list {
                        let bn = item.as_str()?.to_string();
                        if !rig.skeleton.bones.contains_key(&bn) {
                            return Err(format!("bind_auto: bone '{bn}' not found"));
                        }
                        names.push(bn);
                    }
                    Some(names)
                }
                None => None,
            };
            let falloff = get_arg(args, 2, "falloff")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(2.0);
            if let Some(mesh_map) = meshes {
                let mesh = mesh_map
                    .get(part)
                    .ok_or_else(|| format!("bind_auto: mesh part '{part}' not provided"))?;
                let binding =
                    bind_forma_mesh_auto(part, mesh, &rig.skeleton, allowed.as_deref(), falloff)?;
                rig.bindings.insert(part.to_string(), binding);
            }
        }
        "bind_gvb" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?;
            let allowed: Option<Vec<String>> = match get_arg(args, 1, "bones") {
                Some(v) => {
                    let list = v.as_list()?;
                    let mut names = Vec::with_capacity(list.len());
                    for item in list {
                        let bn = item.as_str()?.to_string();
                        if !rig.skeleton.bones.contains_key(&bn) {
                            return Err(format!("bind_gvb: bone '{bn}' not found"));
                        }
                        names.push(bn);
                    }
                    Some(names)
                }
                None => None,
            };
            let grid_res = get_arg(args, 2, "res")
                .map(|v| v.as_num())
                .transpose()?
                .map(|n| (n.round() as usize).clamp(8, 64))
                .unwrap_or(24);
            let falloff = get_arg(args, 3, "falloff")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(2.0);
            if let Some(mesh_map) = meshes {
                let mesh = mesh_map
                    .get(part)
                    .ok_or_else(|| format!("bind_gvb: mesh part '{part}' not provided"))?;
                let binding = bind_forma_mesh_geodesic_voxel(
                    part,
                    mesh,
                    &rig.skeleton,
                    allowed.as_deref(),
                    grid_res,
                    falloff,
                )?;
                rig.bindings.insert(part.to_string(), binding);
            }
        }
        other => {
            return Err(format!("unknown Rig-Pipe op '{other}'"));
        }
    }
    Ok(())
}

/// Evaluates a Rig-Pipe script transactionally on `rig`.
/// If parsing, semantic validation, DAG validation, or evaluation fails, `rig` is rolled back untouched.
pub fn eval_rig_script(rig: &mut RigSystem, src: &str) -> Result<RigObservation, String> {
    eval_rig_script_inner(rig, src, None)
}

/// Evaluates a Rig-Pipe script transactionally with Forma `PolyMesh` parts available for `bind_rigid` / `bind_auto`.
pub fn eval_rig_script_with_meshes(
    rig: &mut RigSystem,
    src: &str,
    meshes: &BTreeMap<String, PolyMesh>,
) -> Result<RigObservation, String> {
    eval_rig_script_inner(rig, src, Some(meshes))
}

fn eval_rig_script_inner(
    rig: &mut RigSystem,
    src: &str,
    meshes: Option<&BTreeMap<String, PolyMesh>>,
) -> Result<RigObservation, String> {
    let mut parser = Parser::new(src);
    let stmts = parser.parse_program()?;
    if stmts.is_empty() {
        return Err("Rig-Pipe script is empty".into());
    }

    let mut working = rig.clone();
    for stmt in &stmts {
        execute_stmt(&mut working, stmt, meshes)?;
    }

    // Validate DAG & evaluate constraints/drivers before committing
    let _poses = working.evaluate()?;
    let bone_names = working.skeleton.topo_order()?;
    let root_bones: Vec<String> = working
        .skeleton
        .bones
        .values()
        .filter(|b| b.parent.is_none())
        .map(|b| b.id.clone())
        .collect();

    let obs = RigObservation {
        bone_count: working.skeleton.bones.len(),
        constraint_count: working.constraints.len(),
        control_count: working.controls.len(),
        binding_count: working.bindings.len(),
        bone_names,
        root_bones,
    };

    *rig = working;
    Ok(obs)
}
