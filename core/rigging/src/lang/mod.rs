//! Rig-Pipe Grammar (GBNF), Parser, and Transactional Evaluator (`rig-lang`).
//!
//! Exact compositional mirror of `forma-lang` (`forma_pipe.gbnf`) and `motion-lang`
//! (`aetheria_motion.gbnf`). Enables LLMs to author arbitrary rigs (humanoid, quadruped,
//! dragon, spider, vehicle, mech, prop) with transactional rollback on any error.

use geometry::core::PolyMesh;
use glam::{Quat, Vec3};
use crate::core::{
    bind_forma_mesh_auto, bind_forma_mesh_bbw, bind_forma_mesh_bone_heat,
    bind_forma_mesh_geodesic_voxel, bind_forma_mesh_rigid, DriverChannel, JointLimits, RigBone,
    RigConstraint, RigSystem,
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
        "bind_heat" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?;
            let allowed: Option<Vec<String>> = match get_arg(args, 1, "bones") {
                Some(v) => {
                    let list = v.as_list()?;
                    let mut names = Vec::with_capacity(list.len());
                    for item in list {
                        let bn = item.as_str()?.to_string();
                        if !rig.skeleton.bones.contains_key(&bn) {
                            return Err(format!("bind_heat: bone '{bn}' not found"));
                        }
                        names.push(bn);
                    }
                    Some(names)
                }
                None => None,
            };
            if let Some(mesh_map) = meshes {
                let mesh = mesh_map
                    .get(part)
                    .ok_or_else(|| format!("bind_heat: mesh part '{part}' not provided"))?;
                let binding =
                    bind_forma_mesh_bone_heat(part, mesh, &rig.skeleton, allowed.as_deref())?;
                rig.bindings.insert(part.to_string(), binding);
            }
        }
        "bind_bbw" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?;
            let allowed: Option<Vec<String>> = match get_arg(args, 1, "bones") {
                Some(v) => {
                    let list = v.as_list()?;
                    let mut names = Vec::with_capacity(list.len());
                    for item in list {
                        let bn = item.as_str()?.to_string();
                        if !rig.skeleton.bones.contains_key(&bn) {
                            return Err(format!("bind_bbw: bone '{bn}' not found"));
                        }
                        names.push(bn);
                    }
                    Some(names)
                }
                None => None,
            };
            let handle_radius = get_arg(args, 2, "handle_radius")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.25);
            if let Some(mesh_map) = meshes {
                let mesh = mesh_map
                    .get(part)
                    .ok_or_else(|| format!("bind_bbw: mesh part '{part}' not provided"))?;
                let params = crate::core::BbwParams {
                    handle_radius_scale: handle_radius,
                    ..Default::default()
                };
                let binding =
                    bind_forma_mesh_bbw(part, mesh, &rig.skeleton, allowed.as_deref(), &params)?;
                rig.bindings.insert(part.to_string(), binding);
            }
        }
        "track" => {
            use crate::core::drivers::constraints_stack::{TrackAxis, TrackUp};
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let target_bone = require_arg(op, args, 2, "target_bone")?.as_str()?.to_string();
            let mode = get_arg(args, 3, "mode")
                .map(|v| v.as_opt_str())
                .transpose()?
                .flatten()
                .unwrap_or_else(|| "damped".to_string());
            let axis_str = get_arg(args, 4, "axis")
                .map(|v| v.as_opt_str())
                .transpose()?
                .flatten()
                .unwrap_or_else(|| "y".to_string());
            let track_axis = match axis_str.trim().to_ascii_lowercase().as_str() {
                "x" => TrackAxis::PosX,
                "-x" => TrackAxis::NegX,
                "y" => TrackAxis::PosY,
                "-y" => TrackAxis::NegY,
                "z" => TrackAxis::PosZ,
                "-z" => TrackAxis::NegZ,
                other => return Err(format!("track: invalid axis '{other}'")),
            };
            let influence = get_arg(args, 6, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            for b in [&bone, &target_bone] {
                if !rig.skeleton.bones.contains_key(b) {
                    return Err(format!("track: bone '{b}' not found"));
                }
            }
            let kind = match mode.trim().to_ascii_lowercase().as_str() {
                "damped" => RigConstraint::DampedTrack {
                    name: name.clone(),
                    bone,
                    target_bone,
                    track_axis,
                    influence,
                },
                "locked" => {
                    let lock_str = get_arg(args, 5, "lock_axis")
                        .map(|v| v.as_opt_str())
                        .transpose()?
                        .flatten()
                        .unwrap_or_else(|| "z".to_string());
                    let lock_axis = match lock_str.trim().to_ascii_lowercase().as_str() {
                        "x" => TrackAxis::PosX,
                        "-x" => TrackAxis::NegX,
                        "y" => TrackAxis::PosY,
                        "-y" => TrackAxis::NegY,
                        "z" => TrackAxis::PosZ,
                        "-z" => TrackAxis::NegZ,
                        other => return Err(format!("track: invalid lock_axis '{other}'")),
                    };
                    RigConstraint::LockedTrack {
                        name: name.clone(),
                        bone,
                        target_bone,
                        track_axis,
                        lock_axis,
                        influence,
                    }
                }
                "trackto" => {
                    let up_str = get_arg(args, 5, "up")
                        .map(|v| v.as_opt_str())
                        .transpose()?
                        .flatten()
                        .unwrap_or_else(|| "y".to_string());
                    let up_axis = match up_str.trim().to_ascii_lowercase().as_str() {
                        "x" => TrackUp::X,
                        "z" => TrackUp::Z,
                        _ => TrackUp::Y,
                    };
                    RigConstraint::TrackTo {
                        name: name.clone(),
                        bone,
                        target_bone,
                        track_axis,
                        up_axis,
                        use_target_z_up: false,
                        influence,
                    }
                }
                other => return Err(format!("track: unknown mode '{other}' (damped|locked|trackto)")),
            };
            let _ = name;
            rig.constraints.push(kind);
        }
        "copy_loc" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let source = require_arg(op, args, 2, "source")?.as_str()?.to_string();
            let influence = get_arg(args, 3, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            rig.constraints.push(RigConstraint::CopyLocation {
                name,
                bone,
                source,
                use_x: true,
                use_y: true,
                use_z: true,
                invert_x: false,
                invert_y: false,
                invert_z: false,
                offset: Vec3::ZERO,
                influence,
            });
        }
        "copy_scale" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let source = require_arg(op, args, 2, "source")?.as_str()?.to_string();
            let influence = get_arg(args, 3, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            rig.constraints.push(RigConstraint::CopyScale {
                name,
                bone,
                source,
                use_x: true,
                use_y: true,
                use_z: true,
                power: Vec3::ONE,
                offset: Vec3::ZERO,
                influence,
            });
        }
        "limit_scale" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let min_scale = require_arg(op, args, 2, "min")?.as_vec3()?;
            let max_scale = require_arg(op, args, 3, "max")?.as_vec3()?;
            let influence = get_arg(args, 4, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            rig.constraints.push(RigConstraint::LimitScale {
                name,
                bone,
                min_scale,
                max_scale,
                influence,
            });
        }
        "floor" => {
            use crate::core::drivers::constraints_stack::MinMaxAxis;
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let target_bone = get_arg(args, 2, "target_bone")
                .map(|v| v.as_opt_str())
                .transpose()?
                .flatten();
            let axis_str = get_arg(args, 3, "axis")
                .map(|v| v.as_opt_str())
                .transpose()?
                .flatten()
                .unwrap_or_else(|| "z+".to_string());
            let axis = match axis_str.trim().to_ascii_lowercase().as_str() {
                "x+" => MinMaxAxis::PosX,
                "x-" => MinMaxAxis::NegX,
                "y+" => MinMaxAxis::PosY,
                "y-" => MinMaxAxis::NegY,
                "z-" => MinMaxAxis::NegZ,
                _ => MinMaxAxis::PosZ,
            };
            let offset = get_arg(args, 4, "offset")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0);
            let influence = get_arg(args, 5, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            rig.constraints.push(RigConstraint::Floor {
                name,
                bone,
                target_bone,
                axis,
                offset,
                use_rotation: false,
                influence,
            });
        }
        "stretch_to" => {
            use crate::core::drivers::constraints_stack::StretchVolumeMode;
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let target_bone = require_arg(op, args, 2, "target_bone")?.as_str()?.to_string();
            let rest_length = get_arg(args, 3, "rest_length")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or_else(|| {
                    rig.skeleton
                        .bones
                        .get(&bone)
                        .map(|b| b.length())
                        .unwrap_or(0.0)
                });
            let influence = get_arg(args, 4, "influence")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            rig.constraints.push(RigConstraint::StretchTo {
                name,
                bone,
                target_bone,
                rest_length,
                bulge: 1.0,
                volume_mode: StretchVolumeMode::Xz,
                influence,
            });
        }
        "shapekey" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?.to_string();
            let key = require_arg(op, args, 1, "key")?.as_str()?.to_string();
            let value = require_arg(op, args, 2, "value")?.as_num()?;
            let bank = rig.shape_keys.entry(part).or_default();
            if !bank.targets.contains_key(&key) {
                bank.insert_target(key.clone(), Vec::new());
            }
            if !bank.set_weight(&key, value) {
                return Err(format!("shapekey: key '{key}' is locked"));
            }
        }
        "driver2" => {
            use crate::core::drivers::driver_system::{
                DriverCombination, DriverInstance, DriverTarget, DriverVariable, DrvChannel,
            };
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let bone = require_arg(op, args, 1, "bone")?.as_str()?.to_string();
            let ch_str = require_arg(op, args, 2, "channel")?.as_str()?;
            let channel = DrvChannel::parse(ch_str)
                .ok_or_else(|| format!("driver2: invalid channel '{ch_str}'"))?;
            let ctrl = require_arg(op, args, 3, "ctrl")?.as_str()?.to_string();
            let scale = get_arg(args, 4, "scale")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            let offset = get_arg(args, 5, "offset")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0);
            let expression = get_arg(args, 6, "expression")
                .map(|v| v.as_str().map(str::to_string))
                .transpose()?;
            rig.drivers.push(DriverInstance {
                name,
                variables: vec![DriverVariable::SingleProp { control: ctrl }],
                combination: DriverCombination::Single,
                scale,
                offset,
                expression,
                target: DriverTarget::BoneChannel { bone, channel },
            });
        }
        "rbf" => {
            use crate::core::drivers::driver_system::RbfSystem;
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let sigma = get_arg(args, 1, "sigma")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(1.0);
            if !rig.rbf_systems.iter().any(|s| s.name == name) {
                rig.rbf_systems.push(RbfSystem {
                    name,
                    centers: Vec::new(),
                    sigma,
                    normalize: true,
                });
            }
        }
        "rbf_center" => {
            use crate::core::drivers::driver_system::RbfCenter;
            let system_name = require_arg(op, args, 0, "system")?.as_str()?.to_string();
            let center_name = require_arg(op, args, 1, "center")?.as_str()?.to_string();
            let input_vals = require_arg(op, args, 2, "input")?.as_list()?;
            let mut input = Vec::with_capacity(input_vals.len());
            for v in input_vals {
                input.push(v.as_num()?);
            }
            let key = require_arg(op, args, 3, "key")?.as_str()?.to_string();
            let value = require_arg(op, args, 4, "value")?.as_num()?;
            let system = rig
                .rbf_systems
                .iter_mut()
                .find(|s| s.name == system_name)
                .ok_or_else(|| format!("rbf_center: system '{system_name}' not declared (rbf op first)"))?;
            let center = match system.centers.iter_mut().find(|c| c.name == center_name) {
                Some(c) => {
                    if c.input.len() != input.len() {
                        return Err(format!(
                            "rbf_center: center '{center_name}' input dimension mismatch"
                        ));
                    }
                    c
                }
                None => {
                    system.centers.push(RbfCenter {
                        name: center_name.clone(),
                        input,
                        shape_weights: Default::default(),
                    });
                    system.centers.last_mut().unwrap()
                }
            };
            center.shape_weights.insert(key, value);
        }
        "generate" => {
            if !rig.skeleton.bones.is_empty() {
                return Err("generate: skeleton already has bones".into());
            }
            let metarig = require_arg(op, args, 0, "metarig")?.as_str()?;
            let meta = crate::core::generate::catalog::build_metarig(metarig)?;
            let out = crate::core::generate::rigify::generate_rigify(&meta)?;
            rig.skeleton = out.skeleton;
            for entry in out.constraints {
                rig.constraint_entries.push(entry);
            }
        }
        "twist" => {
            let bone = require_arg(op, args, 0, "bone")?.as_str()?.to_string();
            let count = get_arg(args, 1, "count")
                .map(|v| v.as_num())
                .transpose()?
                .map(|n| (n.round() as usize).clamp(1, 6))
                .unwrap_or(2);
            let part = require_arg(op, args, 2, "part")?.as_str()?.to_string();
            if let Some(mesh_map) = meshes {
                let mesh = mesh_map
                    .get(&part)
                    .ok_or_else(|| format!("twist: mesh part '{part}' not provided"))?;
                rig.bake_twist_bones(&bone, count, &part, mesh)?;
            }
        }
        "widget" => {
            let bone_id = require_arg(op, args, 0, "bone")?.as_str()?;
            let kind_str = require_arg(op, args, 1, "kind")?.as_str()?;
            let kind = match kind_str.trim().to_ascii_lowercase().as_str() {
                "oct" | "octahedron" => crate::core::graph::widgets::BoneWidgetKind::Octahedron,
                "box" => crate::core::graph::widgets::BoneWidgetKind::Box,
                "sphere" => crate::core::graph::widgets::BoneWidgetKind::Sphere,
                "cone" => crate::core::graph::widgets::BoneWidgetKind::Cone,
                "cylinder" => crate::core::graph::widgets::BoneWidgetKind::Cylinder,
                "diamond" => crate::core::graph::widgets::BoneWidgetKind::Diamond,
                "arrow" => crate::core::graph::widgets::BoneWidgetKind::Arrow,
                other => return Err(format!("widget: unknown kind '{other}'")),
            };
            let bone = rig
                .skeleton
                .bones
                .get_mut(bone_id)
                .ok_or_else(|| format!("widget: bone '{bone_id}' not found"))?;
            bone.custom_shape = Some(kind.canonical_name().to_string());
        }
        "collect" => {
            let name = require_arg(op, args, 0, "name")?.as_str()?.to_string();
            let list = require_arg(op, args, 1, "bones")?.as_list()?;
            let mut ids = Vec::new();
            for item in list {
                let bn = item.as_str()?.to_string();
                if !rig.skeleton.bones.contains_key(&bn) {
                    return Err(format!("collect: bone '{bn}' not found"));
                }
                ids.push(bn);
            }
            let idx = rig.skeleton.add_collection(name)?;
            for id in &ids {
                rig.skeleton.assign_bone_to_collection(id, idx)?;
            }
        }
        "inherit_scale" => {
            use crate::core::graph::skeleton::InheritScaleMode;
            let bone_id = require_arg(op, args, 0, "bone")?.as_str()?;
            let mode_str = require_arg(op, args, 1, "mode")?.as_str()?;
            let mode = match mode_str.trim().to_ascii_lowercase().as_str() {
                "full" => InheritScaleMode::Full,
                "fix_shear" => InheritScaleMode::FixShear,
                "average" => InheritScaleMode::Average,
                "none" => InheritScaleMode::None,
                "aligned" => InheritScaleMode::Aligned,
                "none_legacy" => InheritScaleMode::NoneLegacy,
                other => return Err(format!("inherit_scale: unknown mode '{other}'")),
            };
            let bone = rig
                .skeleton
                .bones
                .get_mut(bone_id)
                .ok_or_else(|| format!("inherit_scale: bone '{bone_id}' not found"))?;
            bone.inherit_scale = mode;
        }
        "bbone" => {
            let bone_id = require_arg(op, args, 0, "bone")?.as_str()?;
            let segments = get_arg(args, 1, "segments")
                .map(|v| v.as_num())
                .transpose()?
                .map(|n| n.round() as i64)
                .unwrap_or(1);
            let curve_in_x = get_arg(args, 2, "curve_in_x")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0);
            let curve_out_x = get_arg(args, 3, "curve_out_x")
                .map(|v| v.as_num())
                .transpose()?
                .unwrap_or(0.0);
            let bone = rig
                .skeleton
                .bones
                .get_mut(bone_id)
                .ok_or_else(|| format!("bbone: bone '{bone_id}' not found"))?;
            let mut settings = bone.bbone.take().unwrap_or_default();
            settings.segments = segments;
            settings.curve_in_x = curve_in_x;
            settings.curve_out_x = curve_out_x;
            bone.bbone = Some(settings);
        }
        "deform_mode" => {
            use crate::core::deform::skinning::DeformStackKind;
            let part = require_arg(op, args, 0, "part")?.as_str()?.to_string();
            let mode_str = require_arg(op, args, 1, "mode")?.as_str()?;
            let kind = match mode_str.trim().to_ascii_lowercase().as_str() {
                "lbs" => DeformStackKind::Lbs,
                "dqs" => DeformStackKind::Dqs,
                "dqs_scaled" | "dqsscaled" => DeformStackKind::DqsScaled,
                "cor" => DeformStackKind::Cor,
                "bbone" | "b_bone" => DeformStackKind::BBone,
                "envelope" => DeformStackKind::Envelope,
                other => return Err(format!("deform_mode: unknown mode '{other}'")),
            };
            rig.part_deform_modes.insert(part, kind);
        }
        "vertex_mask" => {
            let part = require_arg(op, args, 0, "part")?.as_str()?.to_string();
            let group = require_arg(op, args, 1, "group")?.as_str()?.to_string();
            let list = require_arg(op, args, 2, "weights")?.as_list()?;
            let weights: Vec<f32> = list
                .iter()
                .map(|v| v.as_num().map(|n| (n as f32).clamp(0.0, 1.0)))
                .collect::<Result<Vec<_>, _>>()?;
            rig.part_vertex_masks
                .entry(part)
                .or_default()
                .insert(group, weights);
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
        constraint_count: working.constraints.len() + working.constraint_entries.len(),
        control_count: working.controls.len(),
        binding_count: working.bindings.len(),
        bone_names,
        root_bones,
    };

    *rig = working;
    Ok(obs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_lang_expanded_ops_execute() {
        let mut rig = RigSystem::new();
        let script = r#"
            bone("root", head=(0,0,0), tail=(0,0,1))
            bone("tip", parent="root", head=(0,0,1), tail=(0,0,2))
            bone("goal", head=(1,0,1), tail=(1,0,2))
            track("aim", "tip", "goal", mode="damped", axis="y")
            copy_loc("cl", "tip", "root")
            limit_scale("ls", "tip", min=(0.5,0.5,0.5), max=(2,2,2))
            stretch_to("st", "tip", "goal")
            shapekey("face", "jawOpen", 0.7)
            ctrl("amt", 25.0)
            driver2("drv", "tip", "rot_z", "amt")
            rbf("expr", sigma=10.0)
            rbf_center("expr", "open", input=[30.0], key="jawOpen", value=1.0)
            widget("tip", kind="oct")
            collect("grp", bones=["tip"])
            inherit_scale("tip", mode="aligned")
            bbone("tip", segments=4, curve_in_x=0.2)
        "#;
        let obs = eval_rig_script(&mut rig, script).unwrap();
        assert_eq!(obs.bone_count, 3);
        assert!(rig.constraints.iter().any(|c| matches!(c, RigConstraint::DampedTrack { .. })));
        assert!(rig.constraints.iter().any(|c| matches!(c, RigConstraint::CopyLocation { .. })));
        assert!(rig.constraints.iter().any(|c| matches!(c, RigConstraint::LimitScale { .. })));
        assert!(rig.constraints.iter().any(|c| matches!(c, RigConstraint::StretchTo { .. })));
        assert_eq!(rig.shape_keys["face"].targets["jawOpen"].weight, 0.7);
        assert_eq!(rig.drivers.len(), 1);
        assert_eq!(rig.rbf_systems.len(), 1);
        assert_eq!(rig.rbf_systems[0].centers.len(), 1);
        assert_eq!(rig.skeleton.bones["tip"].custom_shape.as_deref(), Some("WGT-oct"));
        assert!(rig.skeleton.collections.iter().any(|c| c.name == "grp"));
        assert_eq!(
            rig.skeleton.bones["tip"].inherit_scale,
            crate::core::graph::skeleton::InheritScaleMode::Aligned
        );
        let bb = rig.skeleton.bones["tip"].bbone.as_ref().unwrap();
        assert_eq!(bb.segments, 4);
        assert!((bb.curve_in_x - 0.2).abs() < 1e-6);
        // Unknown op still errors transactionally.
        let before = rig.skeleton.bones.len();
        assert!(eval_rig_script(&mut rig, "frobnicate()").is_err());
        assert_eq!(rig.skeleton.bones.len(), before);
    }

    #[test]
    fn rig_lang_generate_and_track_evaluates() {
        // generate op builds a full rig from the catalog.
        let mut rig = RigSystem::new();
        eval_rig_script(&mut rig, "generate(metarig=\"human\")").unwrap();
        assert!(rig.skeleton.bones.contains_key("DEF-spine"));
        assert!(rig.skeleton.bones.contains_key("super_face"));
        assert!(!rig.constraint_entries.is_empty());

        // Track constraint created via script affects evaluate() poses
        // (stack-evaluated kind wired through RigSystem::evaluate).
        let mut rig2 = RigSystem::new();
        eval_rig_script(
            &mut rig2,
            r#"
            bone("root", head=(0,0,0), tail=(1,0,0))
            bone("tip", parent="root", head=(1,0,0), tail=(2,0,0))
            bone("goal", head=(1,3,0), tail=(1,4,0))
            track("aim", "tip", "goal", mode="damped", axis="y")
            "#,
        )
        .unwrap();
        let poses = rig2.evaluate().unwrap();
        let aimed = (poses["tip"].world_rot * Vec3::Y).normalize_or_zero();
        let want = (Vec3::new(1.0, 3.0, 0.0) - Vec3::new(1.0, 0.0, 0.0)).normalize();
        assert!((aimed - want).length() < 0.15, "damped track aims Y at goal: {aimed:?} vs {want:?}");
    }

    #[test]
    fn rig_lang_deform_mode_and_vertex_mask() {
        let mut rig = RigSystem::new();
        eval_rig_script(
            &mut rig,
            r#"
            bone("root", head=(0,0,0), tail=(0,1,0))
            deform_mode("body", "bbone")
            vertex_mask("body", "jaw", [0.0, 0.5, 1.0])
            "#,
        )
        .unwrap();
        assert_eq!(
            rig.part_deform_modes.get("body"),
            Some(&crate::core::deform::skinning::DeformStackKind::BBone)
        );
        assert_eq!(
            rig.part_vertex_masks["body"]["jaw"],
            vec![0.0, 0.5, 1.0]
        );
    }
}
