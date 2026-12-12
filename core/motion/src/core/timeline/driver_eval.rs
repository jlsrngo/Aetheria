//! Driver evaluation (`aetheria-motion`, roadmap M02) — deterministic evaluation of
//! Blender-style drivers: `SUM` / `AVERAGE` / `MIN` / `MAX` aggregations over named
//! variables plus a small safe arithmetic expression evaluator for scripted drivers.
//!
//! No scripting host is involved: expressions are parsed and evaluated in-process with
//! fixed semantics, and every failure is a hard `[CHECK]` error (unknown variable,
//! division by zero, syntax error) rather than a silent fallback value.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// One named driver input variable (e.g. a bone channel value or another property).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverVariable {
    pub name: String,
    pub value: f64,
}

/// Blender driver kind: aggregation over variables or a scripted expression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DriverKind {
    Sum,
    Average,
    Min,
    Max,
    /// Arithmetic expression over variable names, e.g. `"sin(x) * 0.5 + y"`.
    /// JSON shape: `{"kind":"scripted","expression":"..."}`.
    Scripted { expression: String },
}

/// A complete driver specification: kind + variables + influence blending toward a rest value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverSpec {
    pub kind: DriverKind,
    pub variables: Vec<DriverVariable>,
    /// Value produced at influence 0 (Blender drivers blend toward the driven property's rest value).
    pub rest_value: f64,
    /// Blend factor `0..=1` between `rest_value` and the evaluated driver value.
    pub influence: f64,
}

impl DriverSpec {
    pub fn new(kind: DriverKind, variables: Vec<DriverVariable>) -> Self {
        Self {
            kind,
            variables,
            rest_value: 0.0,
            influence: 1.0,
        }
    }

    pub fn scripted(expression: impl Into<String>, variables: Vec<DriverVariable>) -> Self {
        Self::new(DriverKind::Scripted { expression: expression.into() }, variables)
    }
}

/// Evaluates a driver spec, applying influence blending toward `rest_value`.
pub fn evaluate_driver(spec: &DriverSpec) -> Result<f64, String> {
    if !spec.rest_value.is_finite() {
        return Err("[CHECK] Driver rest value is NaN/Inf".into());
    }
    if !spec.influence.is_finite() {
        return Err("[CHECK] Driver influence is NaN/Inf".into());
    }
    for v in &spec.variables {
        if !v.value.is_finite() {
            return Err(format!("[CHECK] Driver variable '{}' is NaN/Inf", v.name));
        }
    }
    let computed = match &spec.kind {
        DriverKind::Sum => spec.variables.iter().map(|v| v.value).sum(),
        DriverKind::Average => {
            if spec.variables.is_empty() {
                0.0
            } else {
                spec.variables.iter().map(|v| v.value).sum::<f64>()
                    / spec.variables.len() as f64
            }
        }
        DriverKind::Min => spec
            .variables
            .iter()
            .map(|v| v.value)
            .fold(f64::INFINITY, f64::min),
        DriverKind::Max => spec
            .variables
            .iter()
            .map(|v| v.value)
            .fold(f64::NEG_INFINITY, f64::max),
        DriverKind::Scripted { expression } => evaluate_driver_expression(expression, &spec.variables)?,
    };
    let computed = if computed.is_finite() {
        computed
    } else if matches!(spec.kind, DriverKind::Min) && spec.variables.is_empty() {
        spec.rest_value
    } else if matches!(spec.kind, DriverKind::Max) && spec.variables.is_empty() {
        spec.rest_value
    } else {
        return Err("[CHECK] Driver evaluation produced NaN/Inf".into());
    };
    let influence = spec.influence.clamp(0.0, 1.0);
    Ok(spec.rest_value + influence * (computed - spec.rest_value))
}

// ============================================================================
// Unified scene driver registry (kernel K-MOT9): variables bound to real
// scene sources, evaluated deterministically per frame and written to any
// target path (shapekey/material/light/camera/rig property). No Python.
// ============================================================================

/// Where a driver variable reads its value from in a [`SceneEvalContext`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "camelCase")]
pub enum DriverVarSource {
    /// Generic property path looked up in `values` (e.g. `"scene:time_s"`,
    /// `"mat:cloth/roughness"`, a pose channel name produced by AnimData).
    Property(String),
    /// Bone transform channel: `bone_channels["{bone}.{channel}"]`.
    BoneChannel { bone: String, channel: String },
    /// Entity transform channel: `entity_channels["{entity}.{channel}"]`.
    EntityChannel { entity: String, channel: String },
    /// Rotational difference (radians, unsigned angle) between two bones'
    /// rotations in `bone_rotations`.
    RotationalDifference { a: String, b: String },
    /// Euclidean distance between two points in `points`.
    Distance { a: String, b: String },
    /// Current evaluation time in seconds.
    Time,
}

/// One bound driver variable: expression name ← scene source path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverVarBinding {
    pub name: String,
    pub source: DriverVarSource,
}

/// A scene driver: evaluates to a value written at `target`.
/// Target conventions: `"mat:{entity}/{param}"`, `"shapekey:{name}"`,
/// `"rig:{bone}/{prop}"`, `"light:{id}/{prop}"`, `"camera:{id}/{prop}"`,
/// or any free-form property path the caller interprets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneDriverSpec {
    pub target: String,
    pub kind: DriverKind,
    #[serde(default)]
    pub variables: Vec<DriverVarBinding>,
    #[serde(default)]
    pub rest_value: f64,
    #[serde(default = "default_driver_influence")]
    pub influence: f64,
}

fn default_driver_influence() -> f64 {
    1.0
}

/// Everything a driver variable source may read during one frame evaluation.
#[derive(Debug, Clone, Default)]
pub struct SceneEvalContext {
    pub time_s: f64,
    pub values: HashMap<String, f64>,
    pub bone_channels: HashMap<String, f64>,
    pub entity_channels: HashMap<String, f64>,
    pub bone_rotations: HashMap<String, Quat>,
    pub points: HashMap<String, Vec3>,
}

impl SceneEvalContext {
    pub fn bone_channel_key(bone: &str, channel: &str) -> String {
        format!("{bone}.{channel}")
    }

    pub fn entity_channel_key(entity: &str, channel: &str) -> String {
        format!("{entity}.{channel}")
    }
}

/// Resolves bound variables to concrete [`DriverVariable`]s for this frame.
pub fn resolve_driver_variables(
    bindings: &[DriverVarBinding],
    ctx: &SceneEvalContext,
) -> Result<Vec<DriverVariable>, String> {
    let mut out = Vec::with_capacity(bindings.len());
    for b in bindings {
        let value = match &b.source {
            DriverVarSource::Property(path) => ctx
                .values
                .get(path)
                .copied()
                .ok_or_else(|| format!("[CHECK] Driver '{}' property '{}' not in scene context", b.name, path))?,
            DriverVarSource::BoneChannel { bone, channel } => {
                let key = SceneEvalContext::bone_channel_key(bone, channel);
                ctx.bone_channels
                    .get(&key)
                    .copied()
                    .ok_or_else(|| format!("[CHECK] Driver '{}' bone channel '{}' not in scene context", b.name, key))?
            }
            DriverVarSource::EntityChannel { entity, channel } => {
                let key = SceneEvalContext::entity_channel_key(entity, channel);
                ctx.entity_channels
                    .get(&key)
                    .copied()
                    .ok_or_else(|| format!("[CHECK] Driver '{}' entity channel '{}' not in scene context", b.name, key))?
            }
            DriverVarSource::RotationalDifference { a: pa_name, b: pb_name } => {
                let qa = ctx
                    .bone_rotations
                    .get(pa_name)
                    .ok_or_else(|| format!("[CHECK] Driver '{}' rotation '{}' not in scene context", b.name, pa_name))?;
                let qb = ctx
                    .bone_rotations
                    .get(pb_name)
                    .ok_or_else(|| format!("[CHECK] Driver '{}' rotation '{}' not in scene context", b.name, pb_name))?;
                qa.angle_between(*qb) as f64
            }
            DriverVarSource::Distance { a: pa_name, b: pb_name } => {
                let pa = ctx
                    .points
                    .get(pa_name)
                    .ok_or_else(|| format!("[CHECK] Driver '{}' point '{}' not in scene context", b.name, pa_name))?;
                let pb = ctx
                    .points
                    .get(pb_name)
                    .ok_or_else(|| format!("[CHECK] Driver '{}' point '{}' not in scene context", b.name, pb_name))?;
                pa.distance(*pb) as f64
            }
            DriverVarSource::Time => ctx.time_s,
        };
        out.push(DriverVariable { name: b.name.clone(), value });
    }
    Ok(out)
}

/// Evaluates one scene driver against this frame's context.
pub fn evaluate_scene_driver(spec: &SceneDriverSpec, ctx: &SceneEvalContext) -> Result<f64, String> {
    if spec.target.trim().is_empty() {
        return Err("[CHECK] SceneDriver target is empty".into());
    }
    let variables = resolve_driver_variables(&spec.variables, ctx)?;
    let driver = DriverSpec {
        kind: spec.kind.clone(),
        variables,
        rest_value: spec.rest_value,
        influence: spec.influence,
    };
    evaluate_driver(&driver)
}

/// Evaluates all drivers; duplicate targets are a `[CHECK]` error.
pub fn evaluate_all_drivers(
    specs: &[SceneDriverSpec],
    ctx: &SceneEvalContext,
) -> Result<BTreeMap<String, f64>, String> {
    let mut out = BTreeMap::new();
    for spec in specs {
        let v = evaluate_scene_driver(spec, ctx)?;
        if out.insert(spec.target.clone(), v).is_some() {
            return Err(format!("[CHECK] Duplicate scene driver target '{}'", spec.target));
        }
    }
    Ok(out)
}

// ============================================================================
// Safe arithmetic expression evaluator (tokenizer + shunting-yard + RPN eval)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

fn tokenize(expr: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = expr.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())) {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == 'e' || chars[i] == 'E'
                    || ((chars[i] == '-' || chars[i] == '+')
                        && (chars[i - 1] == 'e' || chars[i - 1] == 'E')))
            {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let value: f64 = text
                .parse()
                .map_err(|_| format!("[CHECK] Invalid number literal '{text}' in driver expression"))?;
            tokens.push(Token::Number(value));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            tokens.push(Token::Ident(chars[start..i].iter().collect()));
            continue;
        }
        match c {
            '+' => tokens.push(Token::Op("+")),
            '-' => tokens.push(Token::Op("-")),
            '*' => tokens.push(Token::Op("*")),
            '/' => tokens.push(Token::Op("/")),
            '%' => tokens.push(Token::Op("%")),
            '^' => tokens.push(Token::Op("^")),
            '(' => tokens.push(Token::LParen),
            ')' => tokens.push(Token::RParen),
            ',' => tokens.push(Token::Comma),
            _ => return Err(format!("[CHECK] Unexpected character '{c}' in driver expression")),
        }
        i += 1;
    }
    Ok(tokens)
}

fn fn_arity(name: &str) -> Option<(&'static str, usize)> {
    // (canonical name, arity)
    Some(match name {
        "sin" => ("sin", 1),
        "cos" => ("cos", 1),
        "tan" => ("tan", 1),
        "asin" => ("asin", 1),
        "acos" => ("acos", 1),
        "atan" => ("atan", 1),
        "atan2" => ("atan2", 2),
        "sqrt" => ("sqrt", 1),
        "abs" => ("abs", 1),
        "exp" => ("exp", 1),
        "ln" => ("ln", 1),
        "log10" => ("log10", 1),
        "pow" => ("pow", 2),
        "min" => ("min", 2),
        "max" => ("max", 2),
        "clamp" => ("clamp", 3),
        _ => return None,
    })
}

fn apply_fn(name: &str, args: &[f64]) -> Result<f64, String> {
    let v = match name {
        "sin" => args[0].sin(),
        "cos" => args[0].cos(),
        "tan" => args[0].tan(),
        "asin" => args[0].asin(),
        "acos" => args[0].acos(),
        "atan" => args[0].atan(),
        "atan2" => args[0].atan2(args[1]),
        "sqrt" => args[0].sqrt(),
        "abs" => args[0].abs(),
        "exp" => args[0].exp(),
        "ln" => args[0].ln(),
        "log10" => args[0].log10(),
        "pow" => args[0].powf(args[1]),
        "min" => args[0].min(args[1]),
        "max" => args[0].max(args[1]),
        "clamp" => args[0].clamp(args[1], args[2]),
        _ => return Err(format!("[CHECK] Unknown driver function '{name}'")),
    };
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("[CHECK] Driver function '{name}' produced NaN/Inf"))
    }
}

fn op_precedence(op: &str) -> u8 {
    match op {
        "u-" => 4,
        "^" => 3,
        "*" | "/" | "%" => 2,
        "+" | "-" => 1,
        _ => 0,
    }
}

/// Evaluates an arithmetic expression over named variables (deterministic, no I/O).
///
/// Supported: `+ - * / % ^`, unary minus, parentheses, functions
/// (`sin cos tan asin acos atan atan2 sqrt abs exp ln log10 pow min max clamp`),
/// constants `pi` and `e`. Division/modulo by zero and unknown names are `[CHECK]` errors.
pub fn evaluate_driver_expression(
    expr: &str,
    variables: &[DriverVariable],
) -> Result<f64, String> {
    if expr.trim().is_empty() {
        return Err("[CHECK] Empty driver expression".into());
    }
    let mut var_map: HashMap<&str, f64> = HashMap::new();
    for v in variables {
        if !v.value.is_finite() {
            return Err(format!("[CHECK] Driver variable '{}' is NaN/Inf", v.name));
        }
        var_map.insert(v.name.as_str(), v.value);
    }

    let tokens = tokenize(expr)?;
    // Shunting-yard to RPN. Function calls tracked with argument counts.
    #[derive(Debug, Clone)]
    enum Out {
        Num(f64),
        Var(String),
        Op(&'static str),
        Call(&'static str, usize),
    }
    let mut output: Vec<Out> = Vec::new();
    let mut ops: Vec<String> = Vec::new(); // "(", "+_", fn names, "u-"
    let mut arg_counts: Vec<usize> = Vec::new();
    let mut prev_was_value = false;

    for tok in &tokens {
        match tok {
            Token::Number(n) => {
                output.push(Out::Num(*n));
                prev_was_value = true;
            }
            Token::Ident(name) => {
                if name == "pi" {
                    output.push(Out::Num(std::f64::consts::PI));
                    prev_was_value = true;
                } else if name == "e" {
                    output.push(Out::Num(std::f64::consts::E));
                    prev_was_value = true;
                } else if let Some((canon, _)) = fn_arity(name) {
                    ops.push(format!("fn:{canon}"));
                    arg_counts.push(0);
                    prev_was_value = false;
                } else {
                    output.push(Out::Var(name.clone()));
                    prev_was_value = true;
                }
            }
            Token::Op(op) => {
                let is_unary = *op == "-" && !prev_was_value;
                let (opname, prec, right_assoc): (&str, u8, bool) = if is_unary {
                    ("u-", op_precedence("u-"), true)
                } else {
                    (*op, op_precedence(op), *op == "^")
                };
                while let Some(top) = ops.last() {
                    if top == "(" {
                        break;
                    }
                    if let Some(fname) = top.strip_prefix("fn:") {
                        let _ = fname;
                        break;
                    }
                    let top_prec = op_precedence(top.as_str());
                    if top_prec > prec || (top_prec == prec && !right_assoc) {
                        let popped = ops.pop().unwrap();
                        let static_op: &'static str = match popped.as_str() {
                            "+" => "+",
                            "-" => "-",
                            "*" => "*",
                            "/" => "/",
                            "%" => "%",
                            "^" => "^",
                            "u-" => "u-",
                            other => return Err(format!("[CHECK] Internal operator error '{other}'")),
                        };
                        output.push(Out::Op(static_op));
                    } else {
                        break;
                    }
                }
                ops.push(opname.to_string());
                prev_was_value = false;
            }
            Token::LParen => {
                ops.push("(".to_string());
                prev_was_value = false;
            }
            Token::Comma => {
                let mut found = false;
                while let Some(top) = ops.last() {
                    if top == "(" {
                        found = true;
                        break;
                    }
                    let popped = ops.pop().unwrap();
                    let static_op: &'static str = match popped.as_str() {
                        "+" => "+",
                        "-" => "-",
                        "*" => "*",
                        "/" => "/",
                        "%" => "%",
                        "^" => "^",
                        "u-" => "u-",
                        other => return Err(format!("[CHECK] Internal operator error '{other}'")),
                    };
                    output.push(Out::Op(static_op));
                }
                if !found {
                    return Err("[CHECK] Mismatched parentheses in driver expression".into());
                }
                if let Some(top) = ops.iter().rev().find(|o| o.starts_with("fn:")) {
                    let _ = top;
                    if let Some(last) = arg_counts.last_mut() {
                        *last += 1;
                    }
                }
                prev_was_value = false;
            }
            Token::RParen => {
                let mut found = false;
                while let Some(top) = ops.pop() {
                    if top == "(" {
                        found = true;
                        break;
                    }
                    let static_op: &'static str = match top.as_str() {
                        "+" => "+",
                        "-" => "-",
                        "*" => "*",
                        "/" => "/",
                        "%" => "%",
                        "^" => "^",
                        "u-" => "u-",
                        other => return Err(format!("[CHECK] Internal operator error '{other}'")),
                    };
                    output.push(Out::Op(static_op));
                }
                if !found {
                    return Err("[CHECK] Mismatched parentheses in driver expression".into());
                }
                if ops.last().is_some_and(|o| o.starts_with("fn:")) {
                    let fop = ops.pop().unwrap();
                    let fname: &'static str = match fop.as_str() {
                        "fn:sin" => "sin",
                        "fn:cos" => "cos",
                        "fn:tan" => "tan",
                        "fn:asin" => "asin",
                        "fn:acos" => "acos",
                        "fn:atan" => "atan",
                        "fn:atan2" => "atan2",
                        "fn:sqrt" => "sqrt",
                        "fn:abs" => "abs",
                        "fn:exp" => "exp",
                        "fn:ln" => "ln",
                        "fn:log10" => "log10",
                        "fn:pow" => "pow",
                        "fn:min" => "min",
                        "fn:max" => "max",
                        "fn:clamp" => "clamp",
                        other => return Err(format!("[CHECK] Unknown driver function '{other}'")),
                    };
                    let argc = arg_counts.pop().unwrap_or(0);
                    let expected = fn_arity(fname).map(|(_, a)| a).unwrap_or(0);
                    output.push(Out::Call(fname, argc + 1));
                    if argc + 1 != expected {
                        return Err(format!(
                            "[CHECK] Driver function '{fname}' expects {expected} argument(s), got {}",
                            argc + 1
                        ));
                    }
                }
                prev_was_value = true;
            }
        }
    }
    while let Some(top) = ops.pop() {
        if top == "(" {
            return Err("[CHECK] Mismatched parentheses in driver expression".into());
        }
        if top.starts_with("fn:") {
            return Err("[CHECK] Driver function call missing parentheses".into());
        }
        let static_op: &'static str = match top.as_str() {
            "+" => "+",
            "-" => "-",
            "*" => "*",
            "/" => "/",
            "%" => "%",
            "^" => "^",
            "u-" => "u-",
            other => return Err(format!("[CHECK] Internal operator error '{other}'")),
        };
        output.push(Out::Op(static_op));
    }

    let mut stack: Vec<f64> = Vec::new();
    for item in output {
        match item {
            Out::Num(n) => stack.push(n),
            Out::Var(name) => {
                let v = var_map
                    .get(name.as_str())
                    .copied()
                    .ok_or_else(|| format!("[CHECK] Unknown driver variable '{name}'"))?;
                stack.push(v);
            }
            Out::Op(op) => {
                if op == "u-" {
                    let a = stack.pop().ok_or("[CHECK] Malformed driver expression")?;
                    stack.push(-a);
                } else {
                    let b = stack.pop().ok_or("[CHECK] Malformed driver expression")?;
                    let a = stack.pop().ok_or("[CHECK] Malformed driver expression")?;
                    let r = match op {
                        "+" => a + b,
                        "-" => a - b,
                        "*" => a * b,
                        "/" => {
                            if b == 0.0 {
                                return Err("[CHECK] Driver division by zero".into());
                            }
                            a / b
                        }
                        "%" => {
                            if b == 0.0 {
                                return Err("[CHECK] Driver modulo by zero".into());
                            }
                            a % b
                        }
                        "^" => a.powf(b),
                        _ => return Err(format!("[CHECK] Unknown operator '{op}'")),
                    };
                    if !r.is_finite() {
                        return Err("[CHECK] Driver evaluation produced NaN/Inf".into());
                    }
                    stack.push(r);
                }
            }
            Out::Call(fname, argc) => {
                if stack.len() < argc {
                    return Err("[CHECK] Malformed driver expression".into());
                }
                let args: Vec<f64> = stack.split_off(stack.len() - argc);
                stack.push(apply_fn(fname, &args)?);
            }
        }
    }
    if stack.len() != 1 {
        return Err("[CHECK] Malformed driver expression".into());
    }
    Ok(stack[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, f64)]) -> Vec<DriverVariable> {
        pairs
            .iter()
            .map(|(n, v)| DriverVariable {
                name: (*n).to_string(),
                value: *v,
            })
            .collect()
    }

    #[test]
    fn scripted_expression_precedence_functions_and_variables() {
        let v = vars(&[("x", 2.0), ("y", 3.0)]);
        assert!((evaluate_driver_expression("x + y * 2", &v).unwrap() - 8.0).abs() < 1e-12);
        assert!((evaluate_driver_expression("(x + y) * 2", &v).unwrap() - 10.0).abs() < 1e-12);
        assert!((evaluate_driver_expression("-x + 5", &v).unwrap() - 3.0).abs() < 1e-12);
        assert!((evaluate_driver_expression("pow(x, y) + sqrt(16)", &v).unwrap() - 12.0).abs() < 1e-9);
        assert!((evaluate_driver_expression("sin(0) + cos(0) + abs(-2)", &v).unwrap() - 3.0).abs() < 1e-12);
        assert!((evaluate_driver_expression("clamp(x * 10, 0, 15)", &v).unwrap() - 15.0).abs() < 1e-12);
        assert!((evaluate_driver_expression("2 ^ 3 ^ 2", &v).unwrap() - 512.0).abs() < 1e-9);
        assert!((evaluate_driver_expression("pi * 0 + e * 0 + 1", &v).unwrap() - 1.0).abs() < 1e-12);
        // Determinism
        assert_eq!(
            evaluate_driver_expression("x*y + sin(x)", &v).unwrap(),
            evaluate_driver_expression("x*y + sin(x)", &v).unwrap()
        );
    }

    #[test]
    fn aggregation_kinds_and_influence_blending() {
        let v = vars(&[("a", 2.0), ("b", 4.0), ("c", 9.0)]);
        assert_eq!(evaluate_driver(&DriverSpec::new(DriverKind::Sum, v.clone())).unwrap(), 15.0);
        assert_eq!(evaluate_driver(&DriverSpec::new(DriverKind::Average, v.clone())).unwrap(), 5.0);
        assert_eq!(evaluate_driver(&DriverSpec::new(DriverKind::Min, v.clone())).unwrap(), 2.0);
        assert_eq!(evaluate_driver(&DriverSpec::new(DriverKind::Max, v.clone())).unwrap(), 9.0);

        let mut spec = DriverSpec::scripted("a + b", v);
        assert_eq!(evaluate_driver(&spec).unwrap(), 6.0);
        spec.rest_value = 2.0;
        spec.influence = 0.5;
        assert_eq!(evaluate_driver(&spec).unwrap(), 4.0);
        spec.influence = 0.0;
        assert_eq!(evaluate_driver(&spec).unwrap(), 2.0);
    }

    #[test]
    fn malformed_expressions_are_check_errors() {
        let v = vars(&[("x", 1.0)]);
        for expr in ["", "x +", "unknown_var * 2", "x / 0", "x % 0", "(x + 1", "x + )", "nosuchfn(x)", "sin()"] {
            let err = evaluate_driver_expression(expr, &v).unwrap_err();
            assert!(err.contains("[CHECK]"), "expr={expr:?} err={err}");
        }
        let nan_var = vars(&[("x", f64::NAN)]);
        assert!(evaluate_driver_expression("x", &nan_var).is_err());
    }

    #[test]
    fn kmot9_scene_drivers_resolve_sources_and_write_targets() {
        let mut ctx = SceneEvalContext {
            time_s: 2.0,
            ..Default::default()
        };
        ctx.points.insert("hand".into(), Vec3::new(0.0, 0.0, 0.0));
        ctx.points.insert("target".into(), Vec3::new(3.0, 4.0, 0.0));
        ctx.bone_rotations.insert("upper".into(), Quat::IDENTITY);
        ctx.bone_rotations.insert("fore".into(), Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
        ctx.bone_channels.insert("HandR.loc_x".into(), 2.5);
        ctx.values.insert("scene:time_s".into(), 2.0);

        // emissive = clamp(distance(hand,target),0,1)*5 -> distance is 5, clamped expression = 1*5 = 5.
        let emissive = SceneDriverSpec {
            target: "mat:blade/emissive".into(),
            kind: DriverKind::Scripted { expression: "clamp(d, 0, 1) * 5".into() },
            variables: vec![DriverVarBinding {
                name: "d".into(),
                source: DriverVarSource::Distance { a: "hand".into(), b: "target".into() },
            }],
            rest_value: 0.0,
            influence: 1.0,
        };
        assert!((evaluate_scene_driver(&emissive, &ctx).unwrap() - 5.0).abs() < 1e-9);

        // wheel rotation = chassis_x / wheel_radius via EntityChannel.
        ctx.entity_channels.insert("chassis.pos_x".into(), 10.0);
        let wheel = SceneDriverSpec {
            target: "rig:Wheel/rot_z".into(),
            kind: DriverKind::Scripted { expression: "x / 0.5".into() },
            variables: vec![DriverVarBinding {
                name: "x".into(),
                source: DriverVarSource::EntityChannel { entity: "chassis".into(), channel: "pos_x".into() },
            }],
            rest_value: 0.0,
            influence: 1.0,
        };
        assert!((evaluate_scene_driver(&wheel, &ctx).unwrap() - 20.0).abs() < 1e-9);

        // Rotational difference + bone channel + time + property sources.
        let combo = SceneDriverSpec {
            target: "shapekey:jawOpen".into(),
            kind: DriverKind::Scripted { expression: "rot_diff + bone_x + t + prop".into() },
            variables: vec![
                DriverVarBinding { name: "rot_diff".into(), source: DriverVarSource::RotationalDifference { a: "upper".into(), b: "fore".into() } },
                DriverVarBinding { name: "bone_x".into(), source: DriverVarSource::BoneChannel { bone: "HandR".into(), channel: "loc_x".into() } },
                DriverVarBinding { name: "t".into(), source: DriverVarSource::Time },
                DriverVarBinding { name: "prop".into(), source: DriverVarSource::Property("scene:time_s".into()) },
            ],
            rest_value: 0.0,
            influence: 1.0,
        };
        let expect = (std::f32::consts::FRAC_PI_2 as f64) + 2.5 + 2.0 + 2.0;
        assert!((evaluate_scene_driver(&combo, &ctx).unwrap() - expect).abs() < 1e-6);

        // All drivers map; duplicates and missing sources are [CHECK].
        let all = evaluate_all_drivers(&[emissive.clone(), wheel.clone(), combo.clone()], &ctx).unwrap();
        assert_eq!(all.len(), 3);
        let dup = evaluate_all_drivers(&[wheel.clone(), wheel], &ctx).unwrap_err();
        assert!(dup.contains("[CHECK]"), "{dup}");
        let missing = SceneDriverSpec {
            target: "x".into(),
            kind: DriverKind::Sum,
            variables: vec![DriverVarBinding { name: "m".into(), source: DriverVarSource::Property("nope".into()) }],
            rest_value: 0.0,
            influence: 1.0,
        };
        assert!(evaluate_scene_driver(&missing, &ctx).unwrap_err().contains("[CHECK]"));
        let _ = emissive;
    }
}
