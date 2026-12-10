//! Non-Destructive Procedural Modifier Stack (`geometry::modifiers`).
//!
//! Mirrors Blender's modifier stack architecture on top of [`crate::core::PolyMesh`]:
//! - Stores an ordered list of toggleable modifier descriptors (`Mirror`, `Subsurf`, `Bevel`,
//!   `Solidify`, `DeformSimple`, `Repair`).
//! - Evaluates deterministically over a base rest mesh without losing topological lineage
//!   or mutating the original base mesh.

use crate::core::deform::{deform_curve, deform_lattice, deform_simple, solidify_mesh, symmetrize_mesh};
use crate::core::math::Vec3;
use crate::core::ops::{array_linear, bevel_edges, mirror_mesh, subsurf_catmull_clark_creased};
use crate::core::repair::repair_topology;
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
    Array {
        count: usize,
        step: [f64; 3],
        #[serde(default)]
        union_all: bool,
    },
    Lattice {
        corners: [[f64; 3]; 8],
    },
    Curve {
        path: Vec<[f64; 3]>,
        #[serde(default = "default_axis_char")]
        axis: char,
    },
    Symmetrize {
        axis: MirrorAxis,
        #[serde(default = "default_enabled")]
        positive_to_negative: bool,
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
                        repair_topology(&cur, *weld_eps, 0.02, true, op_id);
                    repaired
                }
                ModifierKind::Array {
                    count,
                    step,
                    union_all,
                } => array_linear(
                    &cur,
                    *count,
                    Vec3::new(step[0], step[1], step[2]),
                    *union_all,
                    op_id,
                )?,
                ModifierKind::Lattice { corners } => {
                    let pts: [Vec3; 8] = std::array::from_fn(|i| {
                        Vec3::new(corners[i][0], corners[i][1], corners[i][2])
                    });
                    deform_lattice(&cur, &pts, op_id)?
                }
                ModifierKind::Curve { path, axis } => {
                    let pts: Vec<Vec3> = path
                        .iter()
                        .map(|p| Vec3::new(p[0], p[1], p[2]))
                        .collect();
                    deform_curve(&cur, &pts, *axis, op_id)?
                }
                ModifierKind::Symmetrize {
                    axis,
                    positive_to_negative,
                } => symmetrize_mesh(&cur, axis.as_char(), *positive_to_negative, op_id)?,
            };
        }
        Ok(cur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;
    use crate::core::verify::mesh_deterministic_hash;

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

    #[test]
    fn array_curve_symmetrize_modifiers_garment_and_new_sculpt_brushes_work() {
        use crate::core::deform::{deform_sculpt, screw_profile, SculptMode};
        use crate::core::invariants::MeshInvariants;
        use crate::core::primitives::make_garment_panel;

        let base = make_box(0.3, 0.3, 0.6, 1);
        let mut stack = ModifierStack::new();
        stack.push(
            "arr",
            ModifierKind::Array {
                count: 2,
                step: [0.5, 0.0, 0.0],
                union_all: false,
            },
        );
        stack.push(
            "sym",
            ModifierKind::Symmetrize {
                axis: MirrorAxis::X,
                positive_to_negative: true,
            },
        );
        stack.push(
            "curve",
            ModifierKind::Curve {
                path: vec![[0.0, 0.0, 0.0], [0.0, 0.1, 0.5], [0.2, 0.15, 1.0]],
                axis: 'z',
            },
        );
        let out = stack.evaluate(&base, 200).expect("extended stack eval");
        assert!(out.faces.len() >= base.faces.len());

        let clay = deform_sculpt(&base, SculptMode::ClayStrips, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.04, Vec3::ZERO, 0, 10).unwrap();
        let layer = deform_sculpt(&base, SculptMode::Layer, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.03, Vec3::ZERO, 0, 11).unwrap();
        let fold = deform_sculpt(&base, SculptMode::ClothFold, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.02, Vec3::Z, 0, 12).unwrap();
        let scrape = deform_sculpt(&base, SculptMode::MultiplaneScrape, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.5, Vec3::X, 0, 13).unwrap();
        assert_eq!(clay.verts.len(), base.verts.len());
        assert_eq!(layer.verts.len(), base.verts.len());
        assert_eq!(fold.verts.len(), base.verts.len());
        assert_eq!(scrape.verts.len(), base.verts.len());

        let garment = make_garment_panel(0.8, 0.6, 0.015, 0.04, 4, 0.02, 50).expect("garment panel");
        let g_inv = MeshInvariants::compute(&garment);
        assert!(g_inv.watertight && g_inv.non_manifold_edges == 0, "garment panel must be watertight: {:?}", g_inv);

        let helix = screw_profile(&[(0.2, 0.0), (0.3, 0.0), (0.3, 0.08), (0.2, 0.08)], 16, 1.0, 0.3, 60).expect("screw profile");
        let h_inv = MeshInvariants::compute(&helix);
        assert!(h_inv.faces > 20 && h_inv.verts > 20);
    }
}
