//! Non-Destructive Procedural Modifier Stack (`geometry::modifiers`).
//!
//! Mirrors Blender's modifier stack architecture on top of [`crate::core::PolyMesh`]:
//! - Stores an ordered list of toggleable modifier descriptors (`Mirror`, `Subsurf`, `Bevel`,
//!   `Solidify`, `DeformSimple`, `Repair`).
//! - Evaluates deterministically over a base rest mesh without losing topological lineage
//!   or mutating the original base mesh.

use crate::core::deform::{deform_simple, solidify_mesh};
use crate::core::enhanced::repair::repair_topology_enhanced;
use crate::core::ops::{bevel_edges, mirror_mesh, subsurf_catmull_clark_creased};
use crate::core::selector::EdgeSelector;
use crate::core::PolyMesh;
use serde::{Deserialize, Serialize};

/// Mirror axis selector matching `geometry::core::ops::mirror_mesh`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorAxis {
    X,
    Y,
    Z,
}

impl MirrorAxis {
    pub fn as_char(self) -> char {
        match self {
            Self::X => 'x',
            Self::Y => 'y',
            Self::Z => 'z',
        }
    }
}

/// Non-linear bend/twist/taper modifier variants delegating to `deform_simple`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimpleDeformKind {
    Bend,
    Twist,
    Taper,
}

/// Single non-destructive modifier descriptor evaluated procedurally against a base [`PolyMesh`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModifierKind {
    Mirror {
        axis: MirrorAxis,
    },
    Subsurf {
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
    },
    Bevel {
        width: f64,
        #[serde(default = "default_bevel_segs")]
        segments: usize,
        #[serde(default = "default_bevel_selector")]
        selector: String,
    },
    Solidify {
        thickness: f64,
        #[serde(default = "default_solidify_offset")]
        offset: f64,
        #[serde(default)]
        open_top: bool,
    },
    DeformSimple {
        kind: SimpleDeformKind,
        amount: f64,
        #[serde(default = "default_axis_char")]
        axis: char,
    },
    Repair {
        #[serde(default = "default_weld_eps")]
        weld_eps: f64,
    },
}

fn default_bevel_segs() -> usize {
    1
}
fn default_bevel_selector() -> String {
    "all".to_string()
}
fn default_solidify_offset() -> f64 {
    -1.0
}
fn default_axis_char() -> char {
    'z'
}
fn default_weld_eps() -> f64 {
    1e-4
}

/// Named, toggleable modifier entry in a [`ModifierStack`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifierEntry {
    pub id: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    pub kind: ModifierKind,
}

fn default_enabled() -> bool {
    true
}

/// Ordered non-destructive modifier stack evaluated cleanly against any base [`PolyMesh`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifierStack {
    pub modifiers: Vec<ModifierEntry>,
}

impl ModifierStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, id: impl Into<String>, kind: ModifierKind) {
        self.modifiers.push(ModifierEntry {
            id: id.into(),
            enabled: true,
            kind,
        });
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(m) = self.modifiers.iter_mut().find(|m| m.id == id) {
            m.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Evaluates every enabled modifier sequentially without mutating `base`.
    pub fn evaluate(&self, base: &PolyMesh, base_op_id: u32) -> Result<PolyMesh, String> {
        let mut cur = base.clone();
        for (idx, entry) in self.modifiers.iter().enumerate() {
            if !entry.enabled {
                continue;
            }
            let op_id = base_op_id.saturating_add((idx as u32) + 1);
            cur = match &entry.kind {
                ModifierKind::Mirror { axis } => mirror_mesh(&cur, axis.as_char(), true, op_id)?,
                ModifierKind::Subsurf {
                    levels,
                    crease_sharp,
                } => subsurf_catmull_clark_creased(
                    &cur,
                    (*levels).clamp(1, 3) as usize,
                    crease_sharp.then_some(55.0),
                    op_id,
                ),
                ModifierKind::Bevel {
                    width,
                    segments,
                    selector,
                } => {
                    let sel = match selector.trim().to_ascii_lowercase().as_str() {
                        "top_rim" => EdgeSelector::TopRim,
                        "bottom_rim" => EdgeSelector::BottomRim,
                        "outer_rim" => EdgeSelector::OuterRim,
                        "vertical" => EdgeSelector::Vertical,
                        "sharp" => EdgeSelector::Sharp { min_deg: 35.0 },
                        _ => EdgeSelector::All,
                    };
                    bevel_edges(&cur, &sel, *width, (*segments).clamp(1, 8), op_id)?
                }
                ModifierKind::Solidify {
                    thickness,
                    offset,
                    open_top,
                } => solidify_mesh(&cur, *thickness, *offset, *open_top, op_id)?,
                ModifierKind::DeformSimple { kind, amount, axis } => {
                    let (mode_str, angle_deg, factor) = match kind {
                        SimpleDeformKind::Bend => ("bend", *amount, 0.0),
                        SimpleDeformKind::Twist => ("twist", *amount, 0.0),
                        SimpleDeformKind::Taper => ("taper", 0.0, *amount),
                    };
                    deform_simple(&cur, mode_str, *axis, angle_deg, factor, 6, op_id)?
                }
                ModifierKind::Repair { weld_eps } => {
                    let (repaired, _rep) =
                        repair_topology_enhanced(&cur, *weld_eps, 0.02, true, op_id);
                    repaired
                }
            };
        }
        Ok(cur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::enhanced::mesh_deterministic_hash;
    use crate::core::primitives::make_box;

    #[test]
    fn modifier_stack_evaluates_non_destructively_and_preserves_base_mesh() {
        let base = make_box(0.4, 0.4, 0.8, 1);
        let base_hash = mesh_deterministic_hash(&base);
        let mut stack = ModifierStack::new();
        stack.push(
            "bevel1",
            ModifierKind::Bevel {
                width: 0.02,
                segments: 1,
                selector: "all".into(),
            },
        );
        stack.push("subsurf1", ModifierKind::Subsurf { levels: 1, crease_sharp: false });

        let out = stack.evaluate(&base, 100).expect("modifier stack eval");
        assert!(out.faces.len() > base.faces.len());
        assert_eq!(mesh_deterministic_hash(&base), base_hash);

        // Toggling off subsurf evaluates cleanly back down to bevel-only topology.
        assert!(stack.set_enabled("subsurf1", false));
        let bevel_only = stack.evaluate(&base, 100).expect("bevel only eval");
        assert!(bevel_only.faces.len() < out.faces.len());
        assert!(bevel_only.faces.len() > base.faces.len());
    }
}
