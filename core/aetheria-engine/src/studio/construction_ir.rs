//! Universal Construction IR (`core/aetheria-engine/src/studio/construction_ir.rs`).
//!
//! Single source of truth for ALL AI 3D construction workflows
//! (`image_to_character`, `image_to_asset`, `image_to_3d`, `artist_plan`).
//!
//! Data-driven components (no hardcoded `component_id` switching) validate cleanly
//! in topological order, enforce resource budgets, compile to ONE canonical Forma-Pipe
//! representation executed directly through `FormaSceneSession` (`forma-lang` + `forma-core`),
//! and cache per-component Forma `PolyMesh` solids deterministically.

use crate::studio::artist_3d::{ArtistRelationship, TaskComplexity};
use crate::studio::visual_understanding::{
    AssetCategory, GeometryVisibility, UnderstoodMaterial, VisualUnderstandingReport,
};
use aetheria_rig::mesh::MeshData;
use aetheria_rig::parametric::forma_bridge::{
    forma_check_invariants, forma_check_sliceability, forma_clearance, forma_contact,
    forma_extract_features, Dialect, FormaSceneSession, PolyMesh, SliceabilityReport, Unit,
};
use aetheria_rig::parametric::generator::{OperatorSpec, MAX_GENERATED_TRIS, MAX_GENERATED_VERTICES};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

pub const CONSTRUCTION_IR_SCHEMA: &str = "aetheria.construction-ir/v1";
const IR_CACHE_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrAssetIdentity {
    pub id: String,
    pub name: String,
    pub category: AssetCategory,
    pub workflow: String,
    #[serde(default)]
    pub source_views: Vec<String>,
    #[serde(default)]
    pub uncertainty_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrGeometryOp {
    pub op: String,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub operators: Vec<OperatorSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boolean_op: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_part: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrRigBinding {
    pub bone: String,
    #[serde(default)]
    pub skin_mode: String,
    #[serde(default)]
    pub weight_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloth_layer: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrComponent {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub role: String,
    pub semantic_identity: String,
    pub geometry_op: IrGeometryOp,
    pub dimensions_m: [f32; 3],
    #[serde(default)]
    pub offset_m: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default = "default_one3")]
    pub scale: [f32; 3],
    pub material: UnderstoodMaterial,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub visibility: GeometryVisibility,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_binding: Option<IrRigBinding>,
}

fn default_one3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrConstraints {
    pub require_watertight: bool,
    pub require_manifold: bool,
    pub min_clearance_m: f32,
    pub max_bbox_err_m: f32,
    pub check_sliceability: bool,
    #[serde(default)]
    pub symmetry_axes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_to_body_range: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrRepairInstruction {
    pub component_id: String,
    pub issue_code: String,
    pub target_op: String,
    pub guidance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalConstructionIR {
    pub schema: String,
    pub asset_identity: IrAssetIdentity,
    pub complexity: TaskComplexity,
    pub seed: u64,
    pub allow_floating: bool,
    pub components: Vec<IrComponent>,
    #[serde(default)]
    pub spatial_relationships: Vec<ArtistRelationship>,
    pub constraints: IrConstraints,
    #[serde(default)]
    pub validation_requirements: Vec<String>,
    #[serde(default)]
    pub repair_instructions: Vec<IrRepairInstruction>,
}

#[derive(Debug, Clone)]
pub struct ComponentMeshPart {
    pub id: String,
    pub safe_id: String,
    pub material: UnderstoodMaterial,
    pub rig_binding: Option<IrRigBinding>,
    pub mesh: MeshData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrExecutionMetrics {
    pub ok: bool,
    pub intent: String,
    pub complexity: TaskComplexity,
    pub component_count: usize,
    pub cache_hits: usize,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub watertight: bool,
    pub non_manifold_edges: usize,
    pub degenerate_faces: usize,
    pub nan_verts: usize,
    pub volume: f64,
    pub min_bounds: [f32; 3],
    pub max_bounds: [f32; 3],
    pub sliceability: SliceabilityReport,
    pub execution_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spatial_diagnostics: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
}

pub struct IrExecutionResult {
    pub metrics: IrExecutionMetrics,
    pub forma_pipe_script: String,
    pub merged_mesh: MeshData,
    pub parts: Vec<ComponentMeshPart>,
    pub scene_glb_bytes: Vec<u8>,
}

#[derive(Default)]
struct BoundedIrPartCache {
    entries: BTreeMap<u64, Arc<PolyMesh>>,
    order: VecDeque<u64>,
}

fn ir_part_cache() -> &'static Mutex<BoundedIrPartCache> {
    static CACHE: OnceLock<Mutex<BoundedIrPartCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedIrPartCache::default()))
}

fn fnv1a_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn parse_hex_rgb01(hex: &str) -> [f32; 3] {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
        }
    }
    [0.72, 0.76, 0.82]
}

pub fn sanitize_forma_ident(id: &str) -> String {
    let mut s: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty()
        || !s
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
    {
        s.insert_str(0, "p_");
    }
    s
}

fn normalize_op_name(shape_hint: &str) -> String {
    match shape_hint.trim().to_ascii_lowercase().as_str() {
        "sphere" | "prim_sphere" => "prim_sphere".to_string(),
        "cylinder" | "cyl" | "prim_cylinder" => "prim_cylinder".to_string(),
        "cone" | "frustum" | "prim_cone" => "prim_cone".to_string(),
        "torus" | "prim_torus" => "prim_torus".to_string(),
        "organic_loft" | "loft" => "organic_loft".to_string(),
        "revolve_profile" | "revolve" => "revolve_profile".to_string(),
        "bevel" | "bevel_box" | "bevel_edges" => "bevel_edges".to_string(),
        "shell" | "shell_solid" => "shell_solid".to_string(),
        "solidify" | "solidify_mesh" => "solidify_mesh".to_string(),
        "subsurf" | "subdiv" | "subdivide_midpoint" => "subdivide_midpoint".to_string(),
        "boolean_union" => "boolean_union".to_string(),
        "boolean_difference" => "boolean_difference".to_string(),
        "boolean_intersect" => "boolean_intersect".to_string(),
        _ => "prim_box".to_string(),
    }
}

fn make_bevel_operator(dims: [f32; 3], frac: f32) -> OperatorSpec {
    let mut args = BTreeMap::new();
    args.insert("selector".to_string(), serde_json::json!("top_rim"));
    args.insert(
        "width".to_string(),
        serde_json::json!((dims[0].min(dims[2]) * frac).clamp(0.004, 0.06)),
    );
    args.insert("segments".to_string(), serde_json::json!(1));
    OperatorSpec {
        kind: "bevel_edges".into(),
        args,
    }
}

/// Optional emissive RGB declared through `emissiveR/G/B` geometry params.
pub fn component_emissive_rgb(c: &IrComponent) -> Option<[f32; 3]> {
    let p = &c.geometry_op.params;
    let rgb = [
        p.get("emissiveR").copied()?,
        p.get("emissiveG").copied().unwrap_or(0.0),
        p.get("emissiveB").copied().unwrap_or(0.0),
    ];
    rgb.iter()
        .any(|v| *v > 1e-3)
        .then(|| rgb.map(|v| v.clamp(0.0, 4.0)))
}

fn fmt_ring(pts: &[[f32; 2]]) -> String {
    let body: Vec<String> = pts.iter().map(|p| format!("({:.4}, {:.4})", p[0], p[1])).collect();
    format!("[{}]", body.join(", "))
}

fn ccw(mut pts: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let mut a2 = 0.0f32;
    for i in 0..pts.len() {
        let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
        a2 += p[0] * q[1] - q[0] * p[1];
    }
    if a2 < 0.0 {
        pts.reverse();
    }
    pts
}

/// Loft ring in Forma XY (`x` = width, `y` = -Aetheria depth). `kind` 0 = rounded superellipse,
/// 1 = back crescent (open towards the front) for capes/cloaks.
fn organic_ring(kind: u8, rx: f32, ry: f32, oy: f32, pow: f32, span_deg: f32, thick: f32) -> Vec<[f32; 2]> {
    let rx = rx.max(0.003);
    let ry = ry.max(0.003);
    if kind == 1 {
        let n = 12usize;
        let span = span_deg.clamp(90.0, 330.0).to_radians();
        let t = thick.clamp(0.03, 0.6);
        let mut pts = Vec::with_capacity(n * 2);
        let ang = |i: usize| std::f32::consts::FRAC_PI_2 - span * 0.5 + span * (i as f32) / ((n - 1) as f32);
        for i in 0..n {
            let a = ang(i);
            pts.push([rx * a.cos(), oy + ry * a.sin()]);
        }
        for i in (0..n).rev() {
            let a = ang(i);
            pts.push([rx * (1.0 - t) * a.cos(), oy + ry * (1.0 - t) * a.sin()]);
        }
        return ccw(pts);
    }
    let n = 20usize;
    let p = pow.clamp(0.4, 2.0);
    let pts = (0..n)
        .map(|i| {
            let a = std::f32::consts::TAU * (i as f32) / (n as f32);
            let (c, s) = (a.cos(), a.sin());
            [rx * c.signum() * c.abs().powf(p), oy + ry * s.signum() * s.abs().powf(p)]
        })
        .collect();
    ccw(pts)
}

/// `organic_loft`: multi-ring cross-section loft (`ringCount`, `r{i}y/w/d/oz`, `ringKind`, `ringPow`).
fn compile_organic_loft(params: &BTreeMap<String, f32>, fx: f32, fy: f32, fz: f32) -> String {
    let g = |k: &str, d: f32| params.get(k).copied().unwrap_or(d);
    let count = (g("ringCount", 0.0).round() as usize).min(12);
    let kind = g("ringKind", 0.0).round().clamp(0.0, 1.0) as u8;
    let pow = g("ringPow", 1.0);
    let span = g("arcSpanDeg", 250.0);
    let thick = g("arcThick", 0.12);
    let mut rings: Vec<(f32, f32, f32, f32)> = (0..count)
        .map(|i| {
            (
                g(&format!("r{i}y"), 0.0).clamp(-0.5, 0.5),
                g(&format!("r{i}w"), 0.5).clamp(0.01, 0.5),
                g(&format!("r{i}d"), 0.5).clamp(0.01, 0.5),
                g(&format!("r{i}oz"), 0.0).clamp(-0.5, 0.5),
            )
        })
        .collect();
    if rings.len() < 2 {
        rings = vec![(-0.5, 0.5, 0.5, 0.0), (0.5, 0.5, 0.5, 0.0)];
    }
    rings.sort_by(|a, b| a.0.total_cmp(&b.0));
    rings.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-3);
    let mut sections = Vec::with_capacity(rings.len());
    let mut npts = 0usize;
    for (y, w, d, oz) in &rings {
        // Aetheria +Z (front) == Forma -Y
        let ring = organic_ring(kind, w * fx, d * fy, -oz * fy, pow, span, thick);
        npts = ring.len();
        sections.push(format!("({:.4}, {})", y * fz, fmt_ring(&ring)));
    }
    format!("loft([{}], segs={}) | smooth(angle=60)", sections.join(", "), npts.max(8))
}

/// `revolve_profile`: radial profile (`profileCount`, `p{i}` radius fractions of width) revolved
/// around the vertical axis and closed at both poles, then squashed to the requested depth.
fn compile_revolve_profile(params: &BTreeMap<String, f32>, fx: f32, fy: f32, fz: f32) -> String {
    let n = (params.get("profileCount").copied().unwrap_or(0.0).round() as usize).clamp(0, 16);
    let radii: Vec<f32> = if n >= 2 {
        (0..n).map(|i| params.get(&format!("p{i}")).copied().unwrap_or(0.5).clamp(0.02, 0.5)).collect()
    } else {
        vec![0.25, 0.42, 0.5, 0.5, 0.42, 0.25]
    };
    let mut pts = vec![[0.0f32, -fz * 0.5]];
    for (i, r) in radii.iter().enumerate() {
        let z = -fz * 0.5 + fz * ((i + 1) as f32) / ((radii.len() + 1) as f32);
        pts.push([r * fx, z]);
    }
    pts.push([0.0, fz * 0.5]);
    let sy = (fy / fx.max(1e-4)).clamp(0.2, 5.0);
    format!("revolve({}, segs=24) | scale(1.0, {:.4}, 1.0) | smooth(angle=60)", fmt_ring(&pts), sy)
}

fn component_half_height(c: &IrComponent) -> f32 {
    if c.rot_deg[0].abs() > 45.0 || c.rot_deg[2].abs() > 45.0 {
        // Horizontal cylinder/wheels rotated ~90 deg around X/Z span [-max(dx,dz)/2..+max(dx,dz)/2] along Y.
        (c.dimensions_m[0].max(c.dimensions_m[2]) * 0.5).max(0.01) * c.scale[1].abs().max(0.01)
    } else {
        (c.dimensions_m[1] * 0.5).max(0.01) * c.scale[1].abs().max(0.01)
    }
}

impl UniversalConstructionIR {
    /// Data-driven compilation from shared VisualUnderstandingReport into Universal Construction IR.
    /// Zero branching on hardcoded `component_id` values: uses component metadata, shape_hint,
    /// spatial center, orientation, material, visibility, and rig_semantics directly.
    pub fn from_visual_understanding(
        report: &VisualUnderstandingReport,
        asset_name: &str,
        workflow: &str,
    ) -> Self {
        let mut ir_components = Vec::with_capacity(report.components.len());
        let mut rels = Vec::new();

        for comp in &report.components {
            let op = normalize_op_name(&comp.shape_hint);
            let mut params = comp.shape_params.clone();
            let mut operators = Vec::new();
            if op == "bevel_edges" {
                let frac = params.get("bevelFrac").copied().unwrap_or(0.07);
                operators.push(make_bevel_operator(comp.dimensions_m, frac));
            }
            if op == "prim_cone" {
                params.entry("topRatio".into()).or_insert(
                    if report.asset_category == AssetCategory::Character {
                        0.65
                    } else {
                        0.25
                    },
                );
            }

            let depends_on = comp.parent_id.iter().cloned().collect::<Vec<_>>();
            if let Some(ref pid) = comp.parent_id {
                rels.push(ArtistRelationship {
                    kind: "attached_to".into(),
                    source: comp.id.clone(),
                    target: pid.clone(),
                });
            }

            let rig_binding = comp.rig_semantics.as_ref().map(|rs| IrRigBinding {
                bone: rs.bone.clone(),
                skin_mode: "dqs_auto_weight".into(),
                weight_mode: "heat_dqs".into(),
                cloth_layer: rs.clothing_layer,
            });

            ir_components.push(IrComponent {
                id: comp.id.clone(),
                parent_id: comp.parent_id.clone(),
                role: comp.role.clone(),
                semantic_identity: comp.semantic_identity.clone(),
                geometry_op: IrGeometryOp {
                    op,
                    params,
                    operators,
                    boolean_op: None,
                    target_part: None,
                },
                dimensions_m: comp.dimensions_m,
                offset_m: comp.center_m,
                rot_deg: comp.rot_deg,
                scale: [1.0, 1.0, 1.0],
                material: comp.material.clone(),
                depends_on,
                visibility: comp.visibility,
                confidence: comp.confidence,
                rig_binding,
            });
        }

        let source_views = report.views.iter().map(|v| v.view_label.clone()).collect();
        let head_to_body_range = report.anatomical_proportions.as_ref().map(|_| [4.5, 8.5]);

        Self {
            schema: CONSTRUCTION_IR_SCHEMA.into(),
            asset_identity: IrAssetIdentity {
                id: format!("ir_{}", asset_name.replace(' ', "_").to_ascii_lowercase()),
                name: asset_name.to_string(),
                category: report.asset_category,
                workflow: workflow.to_string(),
                source_views,
                uncertainty_notes: report.uncertainty_notes.clone(),
            },
            complexity: if ir_components.len() >= 10 {
                TaskComplexity::Complex
            } else {
                TaskComplexity::Medium
            },
            seed: 42,
            allow_floating: false,
            components: ir_components,
            spatial_relationships: rels,
            constraints: IrConstraints {
                require_watertight: true,
                require_manifold: true,
                min_clearance_m: 0.0,
                max_bbox_err_m: 0.12,
                check_sliceability: true,
                symmetry_axes: vec!["x".into()],
                head_to_body_range,
            },
            validation_requirements: vec![
                "forma_mesh_invariants_watertight".into(),
                "non_manifold_edges == 0".into(),
                "multi_layer_sliceability".into(),
                "rig_skeleton_dqs_compatibility".into(),
            ],
            repair_instructions: Vec::new(),
        }
    }

    /// Validates IR invariants, reference integrity, finite transforms, and returns
    /// deterministic topological execution order (rejecting cycles cleanly with `[PERIKSA]`).
    pub fn validate_and_order(&self) -> Result<Vec<usize>, String> {
        if self.schema.trim() != CONSTRUCTION_IR_SCHEMA {
            return Err(format!(
                "[PERIKSA] INVALID_IR_SCHEMA: expected '{}' got '{}'",
                CONSTRUCTION_IR_SCHEMA, self.schema
            ));
        }
        if self.components.is_empty() {
            return Err("[PERIKSA] EMPTY_IR: UniversalConstructionIR has no components".into());
        }
        let max_comps = match self.complexity {
            TaskComplexity::Simple => 12,
            TaskComplexity::Medium => 28,
            TaskComplexity::Complex => 48,
        };
        if self.components.len() > max_comps {
            return Err(format!(
                "[PERIKSA] BUDGET_EXCEEDED: component count {} > {:?} max ({})",
                self.components.len(),
                self.complexity,
                max_comps
            ));
        }

        let mut id_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, c) in self.components.iter().enumerate() {
            if c.id.trim().is_empty() {
                return Err("[PERIKSA] INVALID_COMPONENT_ID: empty component id".into());
            }
            if id_to_idx.insert(c.id.as_str(), i).is_some() {
                return Err(format!("[PERIKSA] DUPLICATE_ID: duplicate component id '{}'", c.id));
            }
            for &d in &c.dimensions_m {
                if !d.is_finite() || d <= 0.002 || d > 250.0 {
                    return Err(format!(
                        "[PERIKSA] INVALID_DIMENSION: component '{}' has non-finite or out-of-range dimension {}",
                        c.id, d
                    ));
                }
            }
            for &v in c.offset_m.iter().chain(c.rot_deg.iter()) {
                if !v.is_finite() {
                    return Err(format!("[PERIKSA] NON_FINITE_TRANSFORM: component '{}'", c.id));
                }
            }
            for &s in &c.scale {
                if !s.is_finite() || s.abs() < 1e-4 || s.abs() > 100.0 {
                    return Err(format!("[PERIKSA] INVALID_SCALE: component '{}' scale {}", c.id, s));
                }
            }
        }

        let n = self.components.len();
        let mut adj = vec![BTreeSet::<usize>::new(); n];
        let mut indeg = vec![0usize; n];
        let mut add_edge = |from: usize, to: usize| {
            if from != to && adj[from].insert(to) {
                indeg[to] += 1;
            }
        };

        for (i, c) in self.components.iter().enumerate() {
            if let Some(ref pid) = c.parent_id {
                let Some(&p) = id_to_idx.get(pid.as_str()) else {
                    return Err(format!(
                        "[PERIKSA] INVALID_REFERENCE: component '{}' has unknown parentId '{}'",
                        c.id, pid
                    ));
                };
                if p == i {
                    return Err(format!("[PERIKSA] DEPENDENCY_CYCLE: component '{}' self-parent", c.id));
                }
                add_edge(p, i);
            }
            for dep in &c.depends_on {
                let Some(&d) = id_to_idx.get(dep.as_str()) else {
                    return Err(format!(
                        "[PERIKSA] INVALID_REFERENCE: component '{}' has unknown dependency '{}'",
                        c.id, dep
                    ));
                };
                if d == i {
                    return Err(format!("[PERIKSA] DEPENDENCY_CYCLE: component '{}' self-dependency", c.id));
                }
                add_edge(d, i);
            }
        }

        let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(u) = q.pop_front() {
            order.push(u);
            for &v in &adj[u] {
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    q.push_back(v);
                }
            }
        }
        if order.len() != n {
            return Err(format!(
                "[PERIKSA] DEPENDENCY_CYCLE: cyclic component dependencies in '{}'",
                self.asset_identity.id
            ));
        }
        Ok(order)
    }

    fn compute_ground_dy(&self) -> f32 {
        let mut min_y = f32::INFINITY;
        for c in &self.components {
            min_y = min_y.min(c.offset_m[1] - component_half_height(c));
        }
        if min_y.is_finite() {
            -min_y
        } else {
            0.0
        }
    }

    fn compile_component_pipe_line(&self, c: &IrComponent, ground_dy: f32) -> Result<String, String> {
        let safe_id = sanitize_forma_ident(&c.id);
        let [dx, dy, dz] = c.dimensions_m;
        // Convert Aetheria Y-up (x, y, z) -> Forma Z-up (x, -z, y)
        let (fx, fy, fz) = (dx.max(0.02), dz.max(0.02), dy.max(0.02));
        let op = c.geometry_op.op.trim();

        let base_expr = match op {
            "prim_sphere" => format!(
                "sphere(r=0.5, segs=16) | scale({:.4}, {:.4}, {:.4})",
                fx, fy, fz
            ),
            "prim_cylinder" => {
                let r = (fx.max(fy) * 0.5).max(0.015);
                let sx = (fx / (2.0 * r)).clamp(0.25, 4.0);
                let sy = (fy / (2.0 * r)).clamp(0.25, 4.0);
                if (sx - 1.0).abs() > 0.03 || (sy - 1.0).abs() > 0.03 {
                    format!("cyl(r={:.4}, h={:.4}, segs=20) | scale({:.4}, {:.4}, 1.0)", r, fz, sx, sy)
                } else {
                    format!("cyl(r={:.4}, h={:.4}, segs=20)", r, fz)
                }
            }
            "prim_cone" => {
                let r_bot = (fx.max(fy) * 0.5).max(0.015);
                let ratio = c.geometry_op.params.get("topRatio").copied().unwrap_or(0.5);
                let sx = (fx / (2.0 * r_bot)).clamp(0.25, 4.0);
                let sy = (fy / (2.0 * r_bot)).clamp(0.25, 4.0);
                let base = format!(
                    "cone(r_bot={:.4}, r_top={:.4}, h={:.4}, segs=20)",
                    r_bot,
                    (r_bot * ratio).max(0.005),
                    fz
                );
                if (sx - 1.0).abs() > 0.03 || (sy - 1.0).abs() > 0.03 {
                    format!("{base} | scale({:.4}, {:.4}, 1.0)", sx, sy)
                } else {
                    base
                }
            }
            "prim_torus" => {
                let major = c
                    .geometry_op
                    .params
                    .get("majorR")
                    .copied()
                    .unwrap_or((fx.max(fy) * 0.38).max(0.04));
                let minor = c
                    .geometry_op
                    .params
                    .get("minorR")
                    .copied()
                    .unwrap_or((fz * 0.28).max(0.01));
                format!("torus(R={:.4}, r={:.4}, segs=24)", major, minor)
            }
            "organic_loft" => compile_organic_loft(&c.geometry_op.params, fx, fy, fz),
            "revolve_profile" => compile_revolve_profile(&c.geometry_op.params, fx, fy, fz),
            "bevel_edges" | "prim_box" => format!("box({:.4}, {:.4}, {:.4})", fx, fy, fz),
            "shell_solid" => {
                let t = c
                    .geometry_op
                    .params
                    .get("thickness")
                    .copied()
                    .unwrap_or((fx.min(fy).min(fz) * 0.1).clamp(0.005, 0.06));
                format!("box({:.4}, {:.4}, {:.4}) | shell(t={:.4}, open_top=true)", fx, fy, fz, t)
            }
            "solidify_mesh" => {
                let t = c
                    .geometry_op
                    .params
                    .get("thickness")
                    .copied()
                    .unwrap_or((fx.min(fy).min(fz) * 0.08).clamp(0.004, 0.04));
                format!("box({:.4}, {:.4}, {:.4}) | solidify(t={:.4})", fx, fy, fz, t)
            }
            "subdivide_midpoint" => {
                let lv = c
                    .geometry_op
                    .params
                    .get("levels")
                    .copied()
                    .unwrap_or(1.0)
                    .round()
                    .clamp(1.0, 2.0) as u32;
                format!("box({:.4}, {:.4}, {:.4}) | subsurf(levels={lv})", fx, fy, fz)
            }
            "boolean_union" | "boolean_difference" | "boolean_intersect" => {
                format!("box({:.4}, {:.4}, {:.4})", fx, fy, fz)
            }
            other => {
                return Err(format!(
                    "[PERIKSA] UNSUPPORTED_CAPABILITY: construction '{}' on IR component '{}'",
                    other, c.id
                ));
            }
        };

        let mut chain = vec![base_expr];
        if op == "bevel_edges" {
            let bw = (fx.min(fy).min(fz) * 0.07).clamp(0.004, 0.04);
            chain.push(format!("bevel(\"all\", w={:.4}, segs=1)", bw));
        } else {
            for cop in &c.geometry_op.operators {
                match cop.kind.trim() {
                    "bevel_edges" => {
                        let w = cop
                            .args
                            .get("width")
                            .and_then(|v| v.as_f64())
                            .unwrap_or((fx.min(fy).min(fz) * 0.07) as f64)
                            .clamp(0.003, 0.06);
                        let sel = cop
                            .args
                            .get("selector")
                            .and_then(|v| v.as_str())
                            .unwrap_or("all");
                        chain.push(format!("bevel(\"{sel}\", w={:.4}, segs=1)", w));
                    }
                    "shell_solid" => {
                        let t = cop.args.get("thickness").and_then(|v| v.as_f64()).unwrap_or(0.02);
                        chain.push(format!("shell(t={:.4}, open_top=true)", t));
                    }
                    "solidify_mesh" => {
                        let t = cop.args.get("thickness").and_then(|v| v.as_f64()).unwrap_or(0.02);
                        chain.push(format!("solidify(t={:.4})", t));
                    }
                    "subdivide" | "subsurf" => {
                        let lv = cop.args.get("levels").and_then(|v| v.as_u64()).unwrap_or(1).clamp(1, 2);
                        chain.push(format!("subsurf(levels={lv})"));
                    }
                    _ => {}
                }
            }
        }

        if (c.scale[0] - 1.0).abs() > 1e-4
            || (c.scale[1] - 1.0).abs() > 1e-4
            || (c.scale[2] - 1.0).abs() > 1e-4
        {
            chain.push(format!(
                "scale({:.4}, {:.4}, {:.4})",
                c.scale[0], c.scale[2], c.scale[1]
            ));
        }

        if c.rot_deg[0].abs() > 1e-3 || c.rot_deg[1].abs() > 1e-3 || c.rot_deg[2].abs() > 1e-3 {
            chain.push(format!(
                "rot({:.2}, {:.2}, {:.2})",
                c.rot_deg[0], -c.rot_deg[2], c.rot_deg[1]
            ));
        }

        let mx = c.offset_m[0];
        let my = -c.offset_m[2];
        let mz = c.offset_m[1] + ground_dy;
        chain.push(format!("move({:.4}, {:.4}, {:.4})", mx, my, mz));

        let slot = sanitize_forma_ident(&c.material.slot);
        let [cr, cg, cb] = parse_hex_rgb01(&c.material.color_hex);
        let emissive = component_emissive_rgb(c)
            .map(|[er, eg, eb]| format!(", emissive=({er:.3}, {eg:.3}, {eb:.3})"))
            .unwrap_or_default();
        chain.push(format!(
            "mat(name=\"{}\", color=({:.3}, {:.3}, {:.3}), metallic={:.2}, roughness={:.2}{})",
            slot,
            cr,
            cg,
            cb,
            c.material.metallic.clamp(0.0, 1.0),
            c.material.roughness.clamp(0.02, 1.0),
            emissive
        ));

        Ok(format!("{safe_id} = {}", chain.join(" | ")))
    }

    /// Compiles this Universal Construction IR into ONE canonical Forma-Pipe script
    /// executable identically by Native Rust (`FormaSceneSession`) AND Browser WebWorker `forma-wasm`.
    pub fn to_forma_pipe(&self) -> Result<String, String> {
        let order = self.validate_and_order()?;
        let ground_dy = self.compute_ground_dy();
        let mut lines = Vec::with_capacity(order.len());
        for idx in order {
            lines.push(self.compile_component_pipe_line(&self.components[idx], ground_dy)?);
        }
        Ok(lines.join("\n"))
    }
}

/// Executes a `UniversalConstructionIR` directly on Forma's single geometry engine (`FormaSceneSession`)
/// with deterministic per-component Forma `PolyMesh` caching, resource budget enforcement,
/// Forma invariants/features/sliceability verification, spatial clearance diagnostics, and optional preview PNG.
pub fn execute_ir_in_forma(
    ir: &UniversalConstructionIR,
    preview_out: Option<&Path>,
    plan_iteration: usize,
    tool_calls: usize,
) -> Result<IrExecutionResult, String> {
    let t0 = Instant::now();
    let (max_plan_iter, max_calls, max_verts, max_tris) = match ir.complexity {
        TaskComplexity::Simple => (1usize, 2usize, 8_192usize, 16_384usize),
        TaskComplexity::Medium => (2usize, 6usize, 24_576usize, 49_152usize),
        TaskComplexity::Complex => (3usize, 12usize, MAX_GENERATED_VERTICES, MAX_GENERATED_TRIS),
    };
    if plan_iteration > max_plan_iter {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: IR '{}' planIteration {} > {:?} max ({})",
            ir.asset_identity.id, plan_iteration, ir.complexity, max_plan_iter
        ));
    }
    if tool_calls > max_calls {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: IR '{}' toolCallCount {} > {:?} max ({})",
            ir.asset_identity.id, tool_calls, ir.complexity, max_calls
        ));
    }

    let order = ir.validate_and_order()?;
    let ground_dy = ir.compute_ground_dy();
    let mut pipe_lines = Vec::with_capacity(order.len());
    let mut sess = FormaSceneSession::new();
    let mut cache_hits = 0usize;
    let mut ordered_safe_ids = Vec::with_capacity(order.len());

    for &idx in &order {
        let c = &ir.components[idx];
        let safe_id = sanitize_forma_ident(&c.id);
        let line = ir.compile_component_pipe_line(c, ground_dy)?;
        let line_key = fnv1a_str(&line);
        pipe_lines.push(line.clone());
        ordered_safe_ids.push((idx, safe_id.clone()));

        let cached_poly = ir_part_cache()
            .lock()
            .ok()
            .and_then(|g| g.entries.get(&line_key).cloned());
        if let Some(poly) = cached_poly {
            sess.set_poly_part(&safe_id, (*poly).clone())?;
            cache_hits += 1;
        } else {
            sess.eval_script(Dialect::Pipe, &line, ir.constraints.require_watertight)?;
            let built = sess.get_poly_part(&safe_id)?;
            if let Ok(mut g) = ir_part_cache().lock() {
                if !g.entries.contains_key(&line_key) {
                    if g.order.len() >= IR_CACHE_CAPACITY {
                        if let Some(ev) = g.order.pop_front() {
                            g.entries.remove(&ev);
                        }
                    }
                    g.order.push_back(line_key);
                    g.entries.insert(line_key, built);
                }
            }
        }
    }

    let forma_pipe_script = pipe_lines.join("\n");
    let merged_mesh = sess.export_merged_scene_mesh()?;
    if merged_mesh.vertices.len() > max_verts || (merged_mesh.indices.len() / 3) > max_tris {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: IR '{}' ({}v/{}t > {:?} budget {}v/{}t)",
            ir.asset_identity.id,
            merged_mesh.vertices.len(),
            merged_mesh.indices.len() / 3,
            ir.complexity,
            max_verts,
            max_tris
        ));
    }

    let mut parts = Vec::with_capacity(ordered_safe_ids.len());
    let mut id_to_mesh: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, safe_id) in ordered_safe_ids {
        let c = &ir.components[idx];
        let pm = sess.export_mesh(&safe_id)?;
        id_to_mesh.insert(c.id.clone(), parts.len());
        parts.push(ComponentMeshPart {
            id: c.id.clone(),
            safe_id,
            material: c.material.clone(),
            rig_binding: c.rig_binding.clone(),
            mesh: pm,
        });
    }

    let mut spatial_diagnostics = Vec::new();
    for rel in &ir.spatial_relationships {
        if let (Some(&ai), Some(&bi)) = (id_to_mesh.get(&rel.source), id_to_mesh.get(&rel.target)) {
            let (kind, gap) = forma_contact(&parts[ai].mesh, &parts[bi].mesh);
            let cl = forma_clearance(&parts[ai].mesh, &parts[bi].mesh);
            spatial_diagnostics.push(format!(
                "{}({})->{}: {:?} gap={:.4}m min_dist={:.4}m",
                rel.kind, rel.source, rel.target, kind, gap, cl.min_distance
            ));
        }
    }

    let inv = forma_check_invariants(&merged_mesh);
    let feats = forma_extract_features(&merged_mesh);
    let sliceability = forma_check_sliceability(&merged_mesh, 16);
    let features_summary = Some(feats.summary(&ir.asset_identity.id, Unit::Meter));
    let scene_glb_bytes = sess.export_scene_glb_bytes()?;

    let mut preview_path = None;
    if let Some(out_png) = preview_out {
        if let Some(parent) = out_png.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let png_bytes = sess.export_scene_preview_png_bytes(384)?;
        std::fs::write(out_png, png_bytes).map_err(|e| e.to_string())?;
        preview_path = Some(out_png.display().to_string());
    }

    let ok = inv.watertight
        && inv.non_manifold_edges == 0
        && inv.nan_verts == 0
        && (!ir.constraints.check_sliceability || sliceability.passed);

    let metrics = IrExecutionMetrics {
        ok,
        intent: format!("{}:{}", ir.asset_identity.workflow, ir.asset_identity.category.as_str()),
        complexity: ir.complexity,
        component_count: ir.components.len(),
        cache_hits,
        vertex_count: merged_mesh.vertices.len(),
        triangle_count: merged_mesh.indices.len() / 3,
        watertight: inv.watertight,
        non_manifold_edges: inv.non_manifold_edges,
        degenerate_faces: inv.degenerate_faces,
        nan_verts: inv.nan_verts,
        volume: inv.volume,
        min_bounds: [inv.bbox_min[0] as f32, inv.bbox_min[2] as f32, (-inv.bbox_max[1]) as f32],
        max_bounds: [inv.bbox_max[0] as f32, inv.bbox_max[2] as f32, (-inv.bbox_min[1]) as f32],
        sliceability,
        execution_ms: t0.elapsed().as_secs_f64() * 1000.0,
        features_summary,
        spatial_diagnostics,
        preview_path,
    };

    Ok(IrExecutionResult {
        metrics,
        forma_pipe_script,
        merged_mesh,
        parts,
        scene_glb_bytes,
    })
}

/// Targeted repair on ONE `IrComponent`, preserving all sibling components & hitting cache for unchanged parts.
pub fn repair_ir_component(
    ir: &mut UniversalConstructionIR,
    component_id: &str,
    replacement: IrComponent,
    issue_code: String,
    guidance: String,
    preview_out: Option<&Path>,
    repair_iteration: usize,
    tool_calls: usize,
) -> Result<IrExecutionResult, String> {
    let max_repair = match ir.complexity {
        TaskComplexity::Simple => 1usize,
        TaskComplexity::Medium => 2usize,
        TaskComplexity::Complex => 4usize,
    };
    if repair_iteration > max_repair {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: IR '{}' repairIteration {} > {:?} max ({})",
            ir.asset_identity.id, repair_iteration, ir.complexity, max_repair
        ));
    }
    if replacement.id != component_id {
        return Err(format!(
            "[PERIKSA] targeted repair must preserve component id '{}' (got '{}')",
            component_id, replacement.id
        ));
    }
    let Some(slot) = ir.components.iter_mut().find(|c| c.id == component_id) else {
        return Err(format!(
            "[PERIKSA] INVALID_REFERENCE: targeted repair cannot find IR component '{}'",
            component_id
        ));
    };
    let target_op = replacement.geometry_op.op.clone();
    *slot = replacement;
    ir.repair_instructions.push(IrRepairInstruction {
        component_id: component_id.to_string(),
        issue_code,
        target_op,
        guidance,
    });
    execute_ir_in_forma(ir, preview_out, 1, tool_calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::visual_understanding::analyze_image_for_3d;

    #[test]
    fn single_ir_executes_directly_in_forma_and_supports_arbitrary_novel_component_ids() {
        let (w, h) = (128u32, 256u32);
        let mut buf = vec![248u8; (w * h * 4) as usize];
        for y in 20..=240 {
            for x in 42..=86 {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&[80, 120, 210, 255]);
            }
        }
        let png = aetheria_rig::encode_rgba_png(w, h, buf).expect("png");
        let vu = analyze_image_for_3d(
            &png,
            Some("character"),
            Some("image_to_character"),
            Some("character with cape and halo"),
        )
        .expect("vu");
        let mut ir = UniversalConstructionIR::from_visual_understanding(&vu, "hero_test", "image_to_character");
        assert_eq!(ir.schema, CONSTRUCTION_IR_SCHEMA);
        // Add a brand-new arbitrary component ID never seen in any hardcoded lookup table!
        ir.components.push(IrComponent {
            id: "arcane_orbital_ring_77".into(),
            parent_id: Some("torso".into()),
            role: "accessory".into(),
            semantic_identity: "floating_back_emblem".into(),
            geometry_op: IrGeometryOp {
                op: "prim_torus".into(),
                params: BTreeMap::from([("majorR".into(), 0.22), ("minorR".into(), 0.03)]),
                operators: Vec::new(),
                boolean_op: None,
                target_part: None,
            },
            dimensions_m: [0.44, 0.44, 0.06],
            offset_m: [0.0, 1.25, -0.18],
            rot_deg: [90.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            material: UnderstoodMaterial {
                slot: "accent".into(),
                color_hex: "#ffd24d".into(),
                coverage: 0.1,
                metallic: 0.9,
                roughness: 0.25,
            },
            depends_on: vec!["torso".into()],
            visibility: GeometryVisibility::Visible,
            confidence: 0.9,
            rig_binding: None,
        });

        let exec = execute_ir_in_forma(&ir, None, 1, 1).expect("Forma execution of IR");
        assert!(exec.metrics.ok);
        assert!(exec.metrics.watertight);
        assert_eq!(exec.metrics.non_manifold_edges, 0);
        assert!(exec.parts.iter().any(|p| p.id == "arcane_orbital_ring_77"));
        assert!(exec.parts.iter().any(|p| p.id == "outer_cape_drape"));
        assert!(exec.parts.iter().any(|p| p.id == "headgear_halo"));
        assert!(exec.scene_glb_bytes.starts_with(b"glTF"));

        // Verify cache hit on targeted single-component repair
        let mut head = ir.components.iter().find(|c| c.id == "head").unwrap().clone();
        head.dimensions_m = [0.24, 0.26, 0.24];
        let rep = repair_ir_component(
            &mut ir,
            "head",
            head,
            "TEST_REPAIR".into(),
            "Resize head slightly".into(),
            None,
            1,
            2,
        )
        .expect("repair");
        assert!(rep.metrics.ok);
        assert!(
            rep.metrics.cache_hits >= ir.components.len() - 1,
            "expected unchanged parts to reuse cache (got {} hits out of {})",
            rep.metrics.cache_hits,
            ir.components.len()
        );
    }

    #[test]
    fn ir_rejects_dependency_cycles_and_out_of_budget_iterations() {
        let mut ir = UniversalConstructionIR {
            schema: CONSTRUCTION_IR_SCHEMA.into(),
            asset_identity: IrAssetIdentity {
                id: "cyc".into(),
                name: "cyc".into(),
                category: AssetCategory::Generic,
                workflow: "test".into(),
                source_views: vec![],
                uncertainty_notes: vec![],
            },
            complexity: TaskComplexity::Simple,
            seed: 1,
            allow_floating: false,
            components: vec![
                IrComponent {
                    id: "a".into(),
                    parent_id: Some("b".into()),
                    role: "part".into(),
                    semantic_identity: "a".into(),
                    geometry_op: IrGeometryOp {
                        op: "prim_box".into(),
                        params: BTreeMap::new(),
                        operators: Vec::new(),
                        boolean_op: None,
                        target_part: None,
                    },
                    dimensions_m: [1.0, 1.0, 1.0],
                    offset_m: [0.0, 0.5, 0.0],
                    rot_deg: [0.0; 3],
                    scale: [1.0; 3],
                    material: UnderstoodMaterial {
                        slot: "primary".into(),
                        color_hex: "#aaaaaa".into(),
                        coverage: 1.0,
                        metallic: 0.0,
                        roughness: 0.5,
                    },
                    depends_on: vec![],
                    visibility: GeometryVisibility::Visible,
                    confidence: 1.0,
                    rig_binding: None,
                },
                IrComponent {
                    id: "b".into(),
                    parent_id: Some("a".into()),
                    role: "part".into(),
                    semantic_identity: "b".into(),
                    geometry_op: IrGeometryOp {
                        op: "prim_box".into(),
                        params: BTreeMap::new(),
                        operators: Vec::new(),
                        boolean_op: None,
                        target_part: None,
                    },
                    dimensions_m: [1.0, 1.0, 1.0],
                    offset_m: [0.0, 1.5, 0.0],
                    rot_deg: [0.0; 3],
                    scale: [1.0; 3],
                    material: UnderstoodMaterial {
                        slot: "primary".into(),
                        color_hex: "#aaaaaa".into(),
                        coverage: 1.0,
                        metallic: 0.0,
                        roughness: 0.5,
                    },
                    depends_on: vec![],
                    visibility: GeometryVisibility::Visible,
                    confidence: 1.0,
                    rig_binding: None,
                },
            ],
            spatial_relationships: vec![],
            constraints: IrConstraints {
                require_watertight: true,
                require_manifold: true,
                min_clearance_m: 0.0,
                max_bbox_err_m: 0.1,
                check_sliceability: true,
                symmetry_axes: vec![],
                head_to_body_range: None,
            },
            validation_requirements: vec![],
            repair_instructions: vec![],
        };
        assert!(ir.validate_and_order().unwrap_err().contains("DEPENDENCY_CYCLE"));
        ir.components[0].parent_id = None;
        let err = execute_ir_in_forma(&ir, None, 99, 1)
            .err()
            .expect("budget exceeded");
        assert!(err.contains("BUDGET_EXCEEDED"));
    }
}
