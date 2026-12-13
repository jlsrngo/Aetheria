//! Hierarchical library overrides (`scene_core::lib_override`, K-WF4).
//!
//! Blender `IDOverrideLibrary`: a linked datablock stays live while
//! local edits are recorded as property-path operations instead of
//! a shallow payload merge. Paths are dot-separated
//! (`rig.bones.spine.rotation`, array segments numeric or — with
//! `idpointer_item_use_id` — matched against element `"id"` fields),
//! which makes overrides naturally hierarchical (collection →
//! armature → mesh → rig pose → material) over the JSON payloads
//! used by `linked_datablocks`.
//!
//! Ops: Noop / Replace / Add / Subtract / Multiply / InsertAfter /
//! InsertBefore / Custom (function-routed). Flags: Mandatory
//! (missing path is `[CHECK]`), Locked (skipped by apply and
//! preserved across resync), IdpointerMatchReference and
//! IdpointerItemUseId (insert matching rules, documented v1).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Property override operation (K-WF4, 8 ops).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideOp {
    Noop,
    Replace,
    Add,
    Subtract,
    Multiply,
    InsertAfter,
    InsertBefore,
    Custom,
}

/// Override property flags (K-WF4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideFlags {
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub idpointer_match_reference: bool,
    #[serde(default)]
    pub idpointer_item_use_id: bool,
}

/// One property-path override (K-WF4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideProperty {
    pub path: String,
    pub op: OverrideOp,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub flags: OverrideFlags,
}

/// A library override attached to one linked datablock (K-WF4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOverride {
    pub target_id: String,
    #[serde(default)]
    pub properties: Vec<OverrideProperty>,
    #[serde(default = "default_true_ov")]
    pub auto_resync: bool,
}

fn default_true_ov() -> bool {
    true
}

impl LibraryOverride {
    pub fn new(target_id: impl Into<String>) -> Self {
        Self {
            target_id: target_id.into(),
            properties: Vec::new(),
            auto_resync: true,
        }
    }

    /// Reset / clear to reference (K-WF4): empty override again.
    pub fn reset(&mut self) {
        self.properties.clear();
    }
}

fn split_path(path: &str) -> Vec<String> {
    path.split('.').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn get_path<'a>(root: &'a Value, segs: &[String]) -> Option<&'a Value> {
    let mut cur = root;
    for seg in segs {
        cur = match cur {
            Value::Object(m) => m.get(seg)?,
            Value::Array(a) => {
                let idx: usize = seg.parse().ok()?;
                a.get(idx)?
            }
            _ => return None,
        };
    }
    Some(cur)
}

/// Sets a path, creating intermediate objects; array indexes must
/// exist (index == len appends).
fn set_path(root: &mut Value, segs: &[String], value: Value, mandatory: bool, path: &str) -> Result<(), String> {
    if segs.is_empty() {
        *root = value;
        return Ok(());
    }
    let mut cur = root;
    for seg in &segs[..segs.len() - 1] {
        cur = match cur {
            Value::Object(m) => m.entry(seg.clone()).or_insert_with(|| Value::Object(Default::default())),
            Value::Array(a) => {
                let idx: usize = match seg.parse() {
                    Ok(i) => i,
                    Err(_) => {
                        return Err(format!("[CHECK] override path '{path}' segment '{seg}' is not an array index"))
                    }
                };
                if idx >= a.len() {
                    return Err(format!("[CHECK] override path '{path}' index {idx} out of range"));
                }
                &mut a[idx]
            }
            _ => {
                return Err(format!(
                    "[CHECK] override path '{path}' traverses a non-container at '{seg}'"
                ))
            }
        };
    }
    let last = &segs[segs.len() - 1];
    match cur {
        Value::Object(m) => {
            m.insert(last.clone(), value);
            Ok(())
        }
        Value::Array(a) => {
            let idx: usize = last.parse().map_err(|_| {
                format!("[CHECK] override path '{path}' last segment '{last}' is not an array index")
            })?;
            if idx < a.len() {
                a[idx] = value;
                Ok(())
            } else if idx == a.len() {
                let _ = mandatory;
                a.push(value);
                Ok(())
            } else {
                Err(format!("[CHECK] override path '{path}' index {idx} out of range"))
            }
        }
        _ => Err(format!("[CHECK] override path '{path}' parent is not a container")),
    }
}

fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
}

fn apply_one(
    root: &mut Value,
    prop: &OverrideProperty,
    custom: Option<&dyn Fn(&str, &Value) -> Result<Value, String>>,
) -> Result<(), String> {
    if prop.flags.locked {
        return Ok(());
    }
    let segs = split_path(&prop.path);
    if segs.is_empty() {
        return Err(format!("[CHECK] override path must not be empty (target property)"));
    }
    let path = &prop.path;
    match prop.op {
        OverrideOp::Noop => Ok(()),
        OverrideOp::Replace => set_path(root, &segs, prop.value.clone(), prop.flags.mandatory, path),
        OverrideOp::Add | OverrideOp::Subtract | OverrideOp::Multiply => {
            match get_path(root, &segs).cloned() {
                Some(existing) => {
                    // Integer-preserving arithmetic when both sides are i64.
                    if let (Some(a), Some(b)) = (existing.as_i64(), prop.value.as_i64()) {
                        let r = match prop.op {
                            OverrideOp::Add => a.wrapping_add(b),
                            OverrideOp::Subtract => a.wrapping_sub(b),
                            _ => a.wrapping_mul(b),
                        };
                        return set_path(root, &segs, Value::from(r), prop.flags.mandatory, path);
                    }
                    let (a, b) = (
                        as_f64(&existing).ok_or_else(|| format!("[CHECK] override '{path}' existing value is not numeric"))?,
                        as_f64(&prop.value).ok_or_else(|| format!("[CHECK] override '{path}' value is not numeric"))?,
                    );
                    let r = match prop.op {
                        OverrideOp::Add => a + b,
                        OverrideOp::Subtract => a - b,
                        _ => a * b,
                    };
                    set_path(root, &segs, Value::from(r), prop.flags.mandatory, path)
                }
                None => {
                    if prop.flags.mandatory {
                        Err(format!("[CHECK] mandatory override path '{path}' missing in reference"))
                    } else {
                        set_path(root, &segs, prop.value.clone(), false, path)
                    }
                }
            }
        }
        OverrideOp::InsertAfter | OverrideOp::InsertBefore => {
            let parent_segs = &segs[..segs.len() - 1];
            let parent_seg = &segs[segs.len() - 1];
            let parent = get_path(root, parent_segs).cloned();
            let Some(Value::Array(mut arr)) = parent else {
                return if prop.flags.mandatory {
                    Err(format!("[CHECK] mandatory override insert path '{path}' parent is not an array"))
                } else {
                    Ok(())
                };
            };
            let idx = if prop.flags.idpointer_item_use_id {
                arr.iter()
                    .position(|el| el.get("id").and_then(|v| v.as_str()) == Some(parent_seg.as_str()))
                    .ok_or_else(|| format!("[CHECK] override insert id '{parent_seg}' not found in '{path}'"))?
            } else {
                parent_seg.parse::<usize>().map_err(|_| {
                    format!("[CHECK] override insert path '{path}' segment '{parent_seg}' is not an index")
                })?
            };
            let at = if prop.op == OverrideOp::InsertAfter { idx + 1 } else { idx };
            if at > arr.len() {
                return Err(format!("[CHECK] override insert index {at} out of range in '{path}'"));
            }
            arr.insert(at, prop.value.clone());
            set_path(root, parent_segs, Value::Array(arr), prop.flags.mandatory, path)
        }
        OverrideOp::Custom => match custom {
            Some(f) => {
                let v = f(path, &prop.value)?;
                set_path(root, &segs, v, prop.flags.mandatory, path)
            }
            None => Err(format!(
                "[CHECK] override '{path}' uses Custom op without a custom handler"
            )),
        },
    }
}

/// Applies an override to a reference payload (K-WF4). Locked
/// properties are skipped; `Custom` ops require the handler
/// overload.
pub fn apply_override(base: Value, ov: &LibraryOverride) -> Result<Value, String> {
    apply_override_with_custom(base, ov, None)
}

/// Applies an override, routing `Custom` ops through `custom`.
pub fn apply_override_with_custom(
    base: Value,
    ov: &LibraryOverride,
    custom: Option<&dyn Fn(&str, &Value) -> Result<Value, String>>,
) -> Result<Value, String> {
    let mut root = base;
    for prop in &ov.properties {
        apply_one(&mut root, prop, custom)?;
    }
    Ok(root)
}

/// Auto-resync (K-WF4): replays the override over a freshly loaded
/// reference. Locked properties keep their current local values
/// (taken from `current_local`) instead of being recomputed.
pub fn resync_override(
    current_local: &Value,
    ov: &LibraryOverride,
    new_reference: Value,
) -> Result<Value, String> {
    if !ov.auto_resync {
        return Ok(current_local.clone());
    }
    let mut root = new_reference;
    for prop in &ov.properties {
        if prop.flags.locked {
            let segs = split_path(&prop.path);
            if let Some(v) = get_path(current_local, &segs).cloned() {
                let _ = set_path(&mut root, &segs, v, false, &prop.path);
            }
        } else {
            apply_one(&mut root, prop, None)?;
        }
    }
    Ok(root)
}

fn diff_into(base: &Value, local: &Value, path: &str, out: &mut Vec<OverrideProperty>) {
    match (base, local) {
        (Value::Object(b), Value::Object(l)) => {
            let mut keys: Vec<&String> = b.keys().chain(l.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let child = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                match (b.get(k), l.get(k)) {
                    (Some(bv), Some(lv)) => diff_into(bv, lv, &child, out),
                    (None, Some(lv)) => out.push(OverrideProperty {
                        path: child,
                        op: OverrideOp::Replace,
                        value: lv.clone(),
                        flags: OverrideFlags::default(),
                    }),
                    _ => {}
                }
            }
        }
        (Value::Array(b), Value::Array(l)) if b.len() == l.len() => {
            for (i, (bv, lv)) in b.iter().zip(l.iter()).enumerate() {
                let child = if path.is_empty() { i.to_string() } else { format!("{path}.{i}") };
                diff_into(bv, lv, &child, out);
            }
        }
        _ => {
            if base != local {
                out.push(OverrideProperty {
                    path: path.to_string(),
                    op: OverrideOp::Replace,
                    value: local.clone(),
                    flags: OverrideFlags::default(),
                });
            }
        }
    }
}

/// Computes Replace overrides turning `base` into `local` (K-WF4
/// auto-resync detection over leaf differences).
pub fn diff_override(base: &Value, local: &Value, target_id: &str) -> LibraryOverride {
    let mut properties = Vec::new();
    diff_into(base, local, "", &mut properties);
    LibraryOverride {
        target_id: target_id.to_string(),
        properties,
        auto_resync: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base() -> Value {
        json!({
            "hp": 10,
            "name": "ref",
            "items": [1, 2, 3],
            "rig": {"bones": {"spine": {"rotation": 0.5}}}
        })
    }

    fn prop(path: &str, op: OverrideOp, value: Value) -> OverrideProperty {
        OverrideProperty {
            path: path.into(),
            op,
            value,
            flags: OverrideFlags::default(),
        }
    }

    #[test]
    fn all_eight_ops_apply() {
        let ov = LibraryOverride {
            target_id: "walk".into(),
            properties: vec![
                prop("rig.bones.spine.rotation", OverrideOp::Replace, json!(0.9)),
                prop("hp", OverrideOp::Add, json!(5)),
                prop("hp", OverrideOp::Subtract, json!(3)),
                prop("hp", OverrideOp::Multiply, json!(2)),
                prop("items.1", OverrideOp::InsertAfter, json!(99)),
                prop("items.0", OverrideOp::InsertBefore, json!(0)),
                prop("name", OverrideOp::Noop, json!("ignored")),
            ],
            auto_resync: true,
        };
        let out = apply_override(base(), &ov).unwrap();
        assert_eq!(out["rig"]["bones"]["spine"]["rotation"], 0.9);
        assert_eq!(out["hp"], 24, "((10+5)-3)*2");
        assert_eq!(out["items"], json!([0, 1, 2, 99, 3]));
        assert_eq!(out["name"], "ref");
        // Custom without handler is [CHECK]; with handler it routes.
        let custom_ov = LibraryOverride {
            target_id: "walk".into(),
            properties: vec![prop("hp", OverrideOp::Custom, json!(100))],
            auto_resync: true,
        };
        assert!(apply_override(base(), &custom_ov).unwrap_err().contains("Custom"));
        let out = apply_override_with_custom(base(), &custom_ov, Some(&|_p: &str, v: &Value| Ok(json!(v.as_i64().unwrap() + 1)))).unwrap();
        assert_eq!(out["hp"], 101);
    }

    #[test]
    fn mandatory_locked_and_idpointer_rules() {
        // Mandatory missing path errors; non-mandatory creates it.
        let ov = LibraryOverride {
            target_id: "t".into(),
            properties: vec![{
                let mut p = prop("new.deep", OverrideOp::Add, json!(1));
                p.flags.mandatory = true;
                p
            }],
            auto_resync: true,
        };
        assert!(apply_override(base(), &ov).unwrap_err().contains("mandatory"));
        let ov2 = LibraryOverride {
            target_id: "t".into(),
            properties: vec![prop("new.deep", OverrideOp::Replace, json!(7))],
            auto_resync: true,
        };
        assert_eq!(apply_override(base(), &ov2).unwrap()["new"]["deep"], 7);
        // Locked property skipped by apply.
        let ov3 = LibraryOverride {
            target_id: "t".into(),
            properties: vec![{
                let mut p = prop("hp", OverrideOp::Replace, json!(999));
                p.flags.locked = true;
                p
            }],
            auto_resync: true,
        };
        assert_eq!(apply_override(base(), &ov3).unwrap()["hp"], 10);
        // Idpointer insert by element id.
        let base2 = json!({"items": [{"id": "a"}, {"id": "b"}]});
        let ov4 = LibraryOverride {
            target_id: "t".into(),
            properties: vec![{
                let mut p = prop("items.b", OverrideOp::InsertAfter, json!({"id": "c"}));
                p.flags.idpointer_item_use_id = true;
                p
            }],
            auto_resync: true,
        };
        let out = apply_override(base2, &ov4).unwrap();
        assert_eq!(out["items"][2]["id"], "c");
    }

    #[test]
    fn resync_preserves_locked_and_diff_roundtrip() {
        let mut ov = LibraryOverride {
            target_id: "walk".into(),
            properties: vec![
                prop("hp", OverrideOp::Add, json!(5)),
                {
                    let mut p = prop("name", OverrideOp::Replace, json!("local"));
                    p.flags.locked = true;
                    p
                },
            ],
            auto_resync: true,
        };
        let local = apply_override(base(), &ov).unwrap();
        assert_eq!(local["hp"], 15);
        // Locked name was skipped on apply, so local name == ref;
        // emulate a manual local edit, then resync over a new ref.
        let mut local2 = local.clone();
        local2["name"] = json!("local");
        ov.properties[1].flags.locked = true;
        let new_ref = json!({"hp": 20, "name": "ref2", "items": [], "rig": {}});
        let synced = resync_override(&local2, &ov, new_ref).unwrap();
        assert_eq!(synced["hp"], 25, "non-locked Add replays on new reference");
        assert_eq!(synced["name"], "local", "locked preserved from local");

        // diff -> apply reproduces local leaf values.
        let local3 = json!({"hp": 42, "name": "ref", "items": [1, 9, 3], "rig": {"bones": {"spine": {"rotation": 0.5}}}});
        let diff = diff_override(&base(), &local3, "walk");
        let paths: Vec<&str> = diff.properties.iter().map(|p| p.path.as_str()).collect();
        assert!(paths.contains(&"hp") && paths.contains(&"items.1"), "{paths:?}");
        let rebuilt = apply_override(base(), &diff).unwrap();
        assert_eq!(rebuilt["hp"], 42);
        assert_eq!(rebuilt["items"][1], 9);

        // Reset clears properties.
        ov.reset();
        assert!(ov.properties.is_empty());
        // auto_resync=false returns current local untouched.
        let off = LibraryOverride { auto_resync: false, ..ov.clone() };
        let kept = resync_override(&local2, &off, json!({"hp": 1})).unwrap();
        assert_eq!(kept, local2);
    }
}
