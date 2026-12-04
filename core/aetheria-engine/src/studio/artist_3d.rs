//! LLM 3D Artist Intelligence Integration (`core/aetheria-engine/src/studio/artist_3d.rs`).
//!
//! Connects Aetheria's existing LLM & `rig_studio` tool to `aetheria_rig::parametric`:
//! - Capability discovery with honest limitations & `[PERIKSA]` unsupported-op rejection
//! - Complexity-aware resource budgets (`Simple`, `Medium`, `Complex`)
//! - Structured `Artist3dConstructionPlan` -> `ParametricGeneratorSpec` compiler
//! - Deterministic validation, headless preview, and single-component targeted repair

use aetheria_rig::parametric::cache::get_or_generate_mesh;
use aetheria_rig::parametric::generator::{
    ChildGeneratorRef, GeneratorRegistry, OperatorSpec, ParametricFamily, ParametricGeneratorSpec,
    MAX_GENERATED_TRIS, MAX_GENERATED_VERTICES, MAX_RECURSION_DEPTH,
};
use aetheria_rig::parametric::qa_loop::{lint_parametric_mesh, ParametricQaReport};
use aetheria_rig::schema::{CameraBeat, PropSpec, RigFilmSpec, StageSpec};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskComplexity {
    Simple,
    Medium,
    Complex,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistResourceBudget {
    pub complexity: TaskComplexity,
    pub max_plan_iterations: usize,
    pub max_repair_iterations: usize,
    pub max_tool_calls: usize,
    pub max_vertices: usize,
    pub max_triangles: usize,
}

impl ArtistResourceBudget {
    pub fn for_complexity(complexity: TaskComplexity) -> Self {
        match complexity {
            TaskComplexity::Simple => Self {
                complexity,
                max_plan_iterations: 1,
                max_repair_iterations: 0,
                max_tool_calls: 2,
                max_vertices: 8_192,
                max_triangles: 8_192,
            },
            TaskComplexity::Medium => Self {
                complexity,
                max_plan_iterations: 2,
                max_repair_iterations: 1,
                max_tool_calls: 5,
                max_vertices: 32_768,
                max_triangles: 32_768,
            },
            TaskComplexity::Complex => Self {
                complexity,
                max_plan_iterations: 3,
                max_repair_iterations: 3,
                max_tool_calls: 10,
                max_vertices: MAX_GENERATED_VERTICES,
                max_triangles: MAX_GENERATED_TRIS,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryCapabilityInfo {
    pub op: &'static str,
    pub category: &'static str,
    pub inputs: &'static str,
    pub output: &'static str,
    pub cost_estimate: &'static str,
    pub constraints: &'static str,
}

pub fn supported_geometry_capabilities() -> Vec<GeometryCapabilityInfo> {
    vec![
        GeometryCapabilityInfo { op: "prim_box", category: "primitive", inputs: "dimensions[3]", output: "MeshData", cost_estimate: "O(1)", constraints: "dims > 0" },
        GeometryCapabilityInfo { op: "prim_sphere", category: "primitive", inputs: "dimensions[0] (diameter)", output: "MeshData", cost_estimate: "O(rings*segs)", constraints: "dims > 0" },
        GeometryCapabilityInfo { op: "prim_cylinder", category: "primitive", inputs: "dimensions[0,1]", output: "MeshData", cost_estimate: "O(segs)", constraints: "dims > 0" },
        GeometryCapabilityInfo { op: "prim_cone", category: "primitive", inputs: "dimensions[0,1,2]", output: "MeshData", cost_estimate: "O(segs)", constraints: "dims > 0" },
        GeometryCapabilityInfo { op: "prim_torus", category: "primitive", inputs: "majorR, minorR", output: "MeshData", cost_estimate: "O(ms*ns)", constraints: "r > 0" },
        GeometryCapabilityInfo { op: "extrude_profile", category: "surface", inputs: "Profile2d, height", output: "MeshData", cost_estimate: "O(pts)", constraints: "pts >= 2" },
        GeometryCapabilityInfo { op: "revolve_profile", category: "surface", inputs: "profile[(r,y)], segs", output: "MeshData", cost_estimate: "O(pts*segs)", constraints: "segs 4..64" },
        GeometryCapabilityInfo { op: "sweep_along_path", category: "surface", inputs: "Profile2d, path[Vec3]", output: "MeshData", cost_estimate: "O(pts*path)", constraints: "path >= 2" },
        GeometryCapabilityInfo { op: "loft_profiles", category: "surface", inputs: "profiles[(Profile2d,Mat4)]", output: "MeshData", cost_estimate: "O(rings*pts)", constraints: "equal pts/ring" },
        GeometryCapabilityInfo { op: "subdivide_midpoint", category: "topology", inputs: "levels (1..3)", output: "MeshData", cost_estimate: "O(4^levels*tris)", constraints: "levels <= 3" },
        GeometryCapabilityInfo { op: "repeat_grid", category: "grammar", inputs: "nx,ny,nz,sx,sy,sz", output: "MeshData", cost_estimate: "O(n*tris)", constraints: "each <= 32" },
        GeometryCapabilityInfo { op: "mirror", category: "grammar", inputs: "x,y,z bool", output: "MeshData", cost_estimate: "O(2^axes*tris)", constraints: "non-zero mesh" },
        GeometryCapabilityInfo { op: "facade_division", category: "grammar", inputs: "w,floorH,cols,floors", output: "MeshData", cost_estimate: "O(cols+floors)", constraints: "cols<=24,floors<=32" },
        GeometryCapabilityInfo { op: "snap_to_floor", category: "grammar", inputs: "floorY", output: "MeshData", cost_estimate: "O(verts)", constraints: "finite floorY" },
        GeometryCapabilityInfo { op: "domain_building", category: "composable", inputs: "dimensions, floors, windowCols, doorHeight", output: "MeshData", cost_estimate: "low", constraints: "doorHeight 1.8..2.6" },
        GeometryCapabilityInfo { op: "domain_tree", category: "composable", inputs: "dimensions, trunkRadius, canopyClusters", output: "MeshData", cost_estimate: "low", constraints: "clusters 1..8" },
        GeometryCapabilityInfo { op: "domain_road", category: "composable", inputs: "dimensions", output: "MeshData", cost_estimate: "low", constraints: "width >= 1.5" },
        GeometryCapabilityInfo { op: "domain_vehicle", category: "composable", inputs: "dimensions, wheelRadius", output: "MeshData", cost_estimate: "low", constraints: "wheelRadius 0.15..0.7" },
        GeometryCapabilityInfo { op: "domain_furniture", category: "composable", inputs: "dimensions, legRadius, topThickness", output: "MeshData", cost_estimate: "low", constraints: "dims >= 0.3" },
        GeometryCapabilityInfo { op: "domain_machine", category: "composable", inputs: "dimensions, gearTeeth", output: "MeshData", cost_estimate: "low", constraints: "gearTeeth 4..24" },
    ]
}

pub fn validate_construction_op(op: &str) -> Result<(), String> {
    let norm = op.trim();
    if supported_geometry_capabilities().iter().any(|c| c.op == norm) {
        return Ok(());
    }
    let alt = match norm {
        "boolean_csg" | "boolean" => "compose parts via `Composite` children or `loft_profiles`",
        "sculpt_brush" | "sculpt" => "use `loft_profiles`, `sweep_along_path`, or `subdivide_midpoint`",
        "bevel" => "use `Profile2d::rounded_rect` or `subdivide_midpoint`",
        _ => "query `rig_studio` action=`describe` topic=`geometry_ops`",
    };
    Err(format!(
        "[PERIKSA] Unsupported geometry operation '{}'; alternative: {}",
        op, alt
    ))
}

pub fn describe_geometry_ops_compact() -> Value {
    let caps = supported_geometry_capabilities();
    json!({
        "ok": true,
        "topic": "geometry_ops",
        "limits": {
            "maxVertices": MAX_GENERATED_VERTICES,
            "maxTriangles": MAX_GENERATED_TRIS,
            "maxRecursionDepth": MAX_RECURSION_DEPTH
        },
        "unsupported": ["boolean_csg", "sculpt_brush"],
        "operations": caps
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDesignDesc {
    pub description: String,
    #[serde(default)]
    pub visual_attributes: Vec<String>,
    #[serde(default)]
    pub domain_hints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistComponentSpec {
    pub id: String,
    pub role: String,
    pub construction: String,
    #[serde(default)]
    pub dimensions: Option<[f32; 3]>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default = "default_one3")]
    pub scale: [f32; 3],
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub operators: Vec<OperatorSpec>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub color: Option<String>,
}

fn default_one3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRelationship {
    #[serde(rename = "type")]
    pub kind: String,
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist3dConstructionPlan {
    pub intent: String,
    pub design: ArtistDesignDesc,
    #[serde(default = "default_complexity")]
    pub complexity: TaskComplexity,
    #[serde(default = "default_seed")]
    pub seed: u64,
    pub components: Vec<ArtistComponentSpec>,
    #[serde(default)]
    pub relationships: Vec<ArtistRelationship>,
    #[serde(default)]
    pub allow_floating: bool,
}

fn default_complexity() -> TaskComplexity {
    TaskComplexity::Medium
}

fn default_seed() -> u64 {
    1
}

impl Artist3dConstructionPlan {
    pub fn validate(&self) -> Result<(), String> {
        if self.intent.trim().is_empty() {
            return Err("[PERIKSA] Artist3dConstructionPlan.intent cannot be empty".to_string());
        }
        if self.components.is_empty() {
            return Err("[PERIKSA] Artist3dConstructionPlan requires >= 1 component".to_string());
        }
        let mut ids = BTreeSet::new();
        for c in &self.components {
            if c.id.trim().is_empty() {
                return Err("[PERIKSA] component.id cannot be empty".to_string());
            }
            if !ids.insert(c.id.clone()) {
                return Err(format!("[PERIKSA] duplicate component.id '{}'", c.id));
            }
            validate_construction_op(&c.construction)?;
        }
        for c in &self.components {
            for dep in &c.depends_on {
                if dep == &c.id || !ids.contains(dep) {
                    return Err(format!(
                        "[PERIKSA] component '{}' has invalid dependsOn '{}'",
                        c.id, dep
                    ));
                }
            }
        }
        for r in &self.relationships {
            if !ids.contains(&r.source) || !ids.contains(&r.target) {
                return Err(format!(
                    "[PERIKSA] relationship '{}' references unknown component ('{}' -> '{}')",
                    r.kind, r.source, r.target
                ));
            }
        }
        Ok(())
    }

    pub fn compile_to_generator(&self) -> Result<ParametricGeneratorSpec, String> {
        self.validate()?;
        let mut children = Vec::with_capacity(self.components.len());
        for c in &self.components {
            let (family, mut params) = map_construction_to_family(&c.construction, &c.params);
            if c.construction == "prim_sphere" {
                params.insert("shapeKind".to_string(), 1.0);
            } else if c.construction == "prim_cylinder" {
                params.insert("shapeKind".to_string(), 2.0);
            } else if c.construction == "prim_cone" {
                params.insert("shapeKind".to_string(), 3.0);
            }
            let sub = ParametricGeneratorSpec {
                id: c.id.clone(),
                family,
                seed: self.seed,
                dimensions: c.dimensions,
                params,
                operators: c.operators.clone(),
                children: Vec::new(),
                material_slots: BTreeMap::new(),
            };
            children.push(ChildGeneratorRef {
                ref_id: None,
                inline: Some(Box::new(sub)),
                offset: c.offset,
                rot_deg: c.rot_deg,
                scale: c.scale,
            });
        }
        Ok(ParametricGeneratorSpec {
            id: self.intent.clone(),
            family: ParametricFamily::Composite,
            seed: self.seed,
            dimensions: None,
            params: BTreeMap::new(),
            operators: Vec::new(),
            children,
            material_slots: BTreeMap::new(),
        })
    }
}

fn map_construction_to_family(
    construction: &str,
    base_params: &BTreeMap<String, f32>,
) -> (ParametricFamily, BTreeMap<String, f32>) {
    let family = match construction {
        "domain_building" | "facade_division" => ParametricFamily::Building,
        "domain_tree" => ParametricFamily::Tree,
        "domain_road" => ParametricFamily::Road,
        "domain_vehicle" => ParametricFamily::Vehicle,
        "domain_furniture" => ParametricFamily::Furniture,
        "domain_machine" => ParametricFamily::Machine,
        _ => ParametricFamily::Primitive,
    };
    (family, base_params.clone())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistExecutionReport {
    pub ok: bool,
    pub intent: String,
    pub complexity: TaskComplexity,
    pub component_count: usize,
    pub cache_hits: usize,
    pub qa_report: ParametricQaReport,
    pub execution_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
}

pub fn execute_artist_plan(
    plan: &Artist3dConstructionPlan,
    preview_out: Option<&Path>,
) -> Result<ArtistExecutionReport, String> {
    let t0 = Instant::now();
    let budget = ArtistResourceBudget::for_complexity(plan.complexity);
    let gen = plan.compile_to_generator()?;
    let reg = GeneratorRegistry::new();

    // Evaluate each component individually first so cache hits & per-component budgets work
    let mut cache_hits = 0usize;
    for child in &gen.children {
        if let Some(ref inline) = child.inline {
            let (_k, _m, hit) = get_or_generate_mesh(inline, &reg)?;
            if hit {
                cache_hits += 1;
            }
        }
    }

    let (_key, mesh, root_hit) = get_or_generate_mesh(&gen, &reg)?;
    if root_hit {
        cache_hits += 1;
    }
    let qa_report = lint_parametric_mesh(&gen, &mesh, 0.0, plan.allow_floating);
    if qa_report.vertex_count > budget.max_vertices || qa_report.triangle_count > budget.max_triangles {
        return Err(format!(
            "[PERIKSA] plan '{}' exceeds {:?} budget ({}v/{}t > {}v/{}t)",
            plan.intent,
            budget.complexity,
            qa_report.vertex_count,
            qa_report.triangle_count,
            budget.max_vertices,
            budget.max_triangles
        ));
    }

    let mut preview_path = None;
    if let Some(out_png) = preview_out {
        if let Some(parent) = out_png.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut film = RigFilmSpec::default();
        film.fps = 24;
        film.width = 480;
        film.height = 360;
        film.stage = StageSpec {
            props: vec![PropSpec {
                id: plan.intent.clone(),
                kind: "parametric".to_string(),
                pos: [0.0, 0.0, 0.0],
                color: plan.components.first().and_then(|c| c.color.clone()),
                generator: Some(gen),
                ..Default::default()
            }],
            ..Default::default()
        };
        film.camera = vec![CameraBeat {
            t: [0.0, 1.0],
            eye_pos: Some([4.5, 2.8, 5.5]),
            target_pos: Some([0.0, 1.0, 0.0]),
            ..Default::default()
        }];
        let png_bytes =
            crate::studio::rig_bridge::render_rig_preview_png_sync(film, None, 0.0, 480, 360)?;
        std::fs::write(out_png, png_bytes).map_err(|e| e.to_string())?;
        preview_path = Some(out_png.display().to_string());
    }

    Ok(ArtistExecutionReport {
        ok: qa_report.ok,
        intent: plan.intent.clone(),
        complexity: plan.complexity,
        component_count: plan.components.len(),
        cache_hits,
        qa_report,
        execution_ms: t0.elapsed().as_secs_f64() * 1000.0,
        preview_path,
    })
}

/// Targeted repair: updates ONLY `component_id` in `plan` (preserving all other components & IDs),
/// re-validates dependencies, and re-executes without regenerating unaffected parts from scratch.
pub fn repair_artist_component(
    plan: &mut Artist3dConstructionPlan,
    component_id: &str,
    replacement: ArtistComponentSpec,
    preview_out: Option<&Path>,
) -> Result<ArtistExecutionReport, String> {
    if replacement.id != component_id {
        return Err(format!(
            "[PERIKSA] targeted repair must preserve component id '{}' (got '{}')",
            component_id, replacement.id
        ));
    }
    let Some(slot) = plan.components.iter_mut().find(|c| c.id == component_id) else {
        return Err(format!(
            "[PERIKSA] targeted repair cannot find component '{}'",
            component_id
        ));
    };
    *slot = replacement;
    execute_artist_plan(plan, preview_out)
}
