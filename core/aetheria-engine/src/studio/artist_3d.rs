//! LLM 3D Artist Intelligence Integration (`core/aetheria-engine/src/studio/artist_3d.rs`).
//!
//! Connects Aetheria's existing LLM & `rig_studio` tool to `aetheria_rig::parametric`:
//! - Single-source capability discovery delegated to `aetheria_rig::parametric::generator`
//! - Complexity-aware resource budgets (`Simple`, `Medium`, `Complex`) enforced at execution boundaries
//! - Real component graph (topological ordering, cycle rejection, `parent_id` hierarchy, spatial relationships)
//! - Deterministic validation, headless preview, and single-component targeted repair

use aetheria_rig::parametric::cache::get_or_generate_mesh;
use aetheria_rig::parametric::forma_bridge::{
    forma_check_invariants, forma_clearance, forma_contact, forma_extract_features,
    forma_transform_mesh, Unit,
};
use aetheria_rig::parametric::generator::{
    supported_parametric_capabilities, validate_parametric_op, ChildGeneratorRef,
    GeneratorRegistry, OperatorSpec, ParametricCapabilityInfo, ParametricFamily,
    ParametricGeneratorSpec, MAX_GENERATED_TRIS, MAX_GENERATED_VERTICES, MAX_RECURSION_DEPTH,
    PARAMETRIC_ENGINE_VERSION,
};
use aetheria_rig::parametric::qa_loop::{lint_parametric_mesh_with_forma, ParametricQaReport};
use aetheria_rig::schema::{CameraBeat, PropSpec, RigFilmSpec, StageSpec};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::time::Instant;

pub type GeometryCapabilityInfo = ParametricCapabilityInfo;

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
    pub max_components: usize,
    pub max_recursion_depth: usize,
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
                max_components: 4,
                max_recursion_depth: 2,
            },
            TaskComplexity::Medium => Self {
                complexity,
                max_plan_iterations: 2,
                max_repair_iterations: 1,
                max_tool_calls: 5,
                max_vertices: 32_768,
                max_triangles: 32_768,
                max_components: 16,
                max_recursion_depth: 4,
            },
            TaskComplexity::Complex => Self {
                complexity,
                max_plan_iterations: 3,
                max_repair_iterations: 3,
                max_tool_calls: 10,
                max_vertices: MAX_GENERATED_VERTICES,
                max_triangles: MAX_GENERATED_TRIS,
                max_components: 64,
                max_recursion_depth: MAX_RECURSION_DEPTH,
            },
        }
    }
}

pub fn supported_geometry_capabilities() -> Vec<GeometryCapabilityInfo> {
    supported_parametric_capabilities()
}

pub fn validate_construction_op(op: &str) -> Result<(), String> {
    validate_parametric_op(op)
}

pub fn describe_geometry_ops_compact() -> Value {
    let caps = supported_geometry_capabilities();
    json!({
        "ok": true,
        "topic": "geometry_ops",
        "version": PARAMETRIC_ENGINE_VERSION,
        "limits": {
            "maxVertices": MAX_GENERATED_VERTICES,
            "maxTriangles": MAX_GENERATED_TRIS,
            "maxRecursionDepth": MAX_RECURSION_DEPTH
        },
        "formaEngine": {
            "dialects": ["pipe", "compact"],
            "gbnfGrammar": "grammar/forma_pipe.gbnf",
            "actions": ["forma_pipe", "forma_inspect", "forma_export", "forma_dfm"],
            "topics": ["forma_pipe", "forma_compact", "forma_gbnf", "deform", "curves", "uv", "remesh", "scene", "print"],
            "exportFormats": ["glb", "obj", "stl", "step", "3mf", "svg", "png"]
        },
        "operations": caps
    })
}

pub fn classify_artist_error(err: &str) -> &'static str {
    if err.contains("UNSUPPORTED_CAPABILITY") {
        "UNSUPPORTED_CAPABILITY"
    } else if err.contains("DEPENDENCY_CYCLE") {
        "DEPENDENCY_CYCLE"
    } else if err.contains("BUDGET_EXCEEDED") {
        "BUDGET_EXCEEDED"
    } else if err.contains("INVALID_REFERENCE") {
        "INVALID_REFERENCE"
    } else {
        "VALIDATION_ERROR"
    }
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
    pub parent_id: Option<String>,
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

fn is_supported_relationship_kind(kind: &str) -> bool {
    matches!(
        kind.trim(),
        "attached_to"
            | "connected_to"
            | "parent_of"
            | "aligned_with"
            | "symmetrical_to"
            | "above"
            | "below"
            | "boolean_union"
            | "boolean_difference"
            | "boolean_intersect"
    )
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
            if let Some(d) = c.dimensions {
                if !d.iter().all(|v| v.is_finite() && *v > 0.0) {
                    return Err(format!(
                        "[PERIKSA] component '{}' dimensions {:?} must be finite > 0",
                        c.id, d
                    ));
                }
            }
        }
        for c in &self.components {
            if let Some(ref pid) = c.parent_id {
                if pid == &c.id || !ids.contains(pid) {
                    return Err(format!(
                        "[PERIKSA] INVALID_REFERENCE: component '{}' has invalid parentId '{}'",
                        c.id, pid
                    ));
                }
            }
            for dep in &c.depends_on {
                if dep == &c.id || !ids.contains(dep) {
                    return Err(format!(
                        "[PERIKSA] INVALID_REFERENCE: component '{}' has invalid dependsOn '{}'",
                        c.id, dep
                    ));
                }
            }
        }
        for r in &self.relationships {
            if !is_supported_relationship_kind(&r.kind) {
                return Err(format!(
                    "[PERIKSA] UNSUPPORTED_CAPABILITY: unknown relationship type '{}'",
                    r.kind
                ));
            }
            if r.source == r.target || !ids.contains(&r.source) || !ids.contains(&r.target) {
                return Err(format!(
                    "[PERIKSA] INVALID_REFERENCE: relationship '{}' has invalid ('{}' -> '{}')",
                    r.kind, r.source, r.target
                ));
            }
        }
        let _order = self.topological_order()?;
        Ok(())
    }

    /// Computes a deterministic topological execution order over `depends_on`, `parent_id`,
    /// and directional spatial `relationships`, rejecting any cycle.
    pub fn topological_order(&self) -> Result<Vec<usize>, String> {
        let n = self.components.len();
        let mut id_to_idx = BTreeMap::new();
        for (i, c) in self.components.iter().enumerate() {
            id_to_idx.insert(c.id.as_str(), i);
        }

        let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        let mut indegree = vec![0usize; n];
        let mut add_edge = |from: usize, to: usize| {
            if from != to && adj[from].insert(to) {
                indegree[to] += 1;
            }
        };

        for (i, c) in self.components.iter().enumerate() {
            if let Some(ref pid) = c.parent_id {
                if let Some(&p_idx) = id_to_idx.get(pid.as_str()) {
                    add_edge(p_idx, i);
                }
            }
            for dep in &c.depends_on {
                if let Some(&d_idx) = id_to_idx.get(dep.as_str()) {
                    add_edge(d_idx, i);
                }
            }
        }
        for r in &self.relationships {
            if let (Some(&s), Some(&t)) = (
                id_to_idx.get(r.source.as_str()),
                id_to_idx.get(r.target.as_str()),
            ) {
                match r.kind.trim() {
                    "parent_of" => add_edge(s, t),
                    _ => add_edge(t, s),
                }
            }
        }

        let mut q = VecDeque::new();
        for (i, &deg) in indegree.iter().enumerate() {
            if deg == 0 {
                q.push_back(i);
            }
        }
        let mut order = Vec::with_capacity(n);
        while let Some(u) = q.pop_front() {
            order.push(u);
            for &v in &adj[u] {
                indegree[v] -= 1;
                if indegree[v] == 0 {
                    q.push_back(v);
                }
            }
        }
        if order.len() != n {
            let stuck: Vec<&str> = self
                .components
                .iter()
                .enumerate()
                .filter(|(i, _)| indegree[*i] > 0)
                .map(|(_, c)| c.id.as_str())
                .collect();
            return Err(format!(
                "[PERIKSA] DEPENDENCY_CYCLE: cyclic component dependency involving {:?}",
                stuck
            ));
        }
        Ok(order)
    }

    pub fn compile_to_generator(&self) -> Result<ParametricGeneratorSpec, String> {
        let (spec, _cache_hits) = self.compile_with_cache_stats()?;
        Ok(spec)
    }

    fn compile_with_cache_stats(&self) -> Result<(ParametricGeneratorSpec, usize), String> {
        self.validate()?;
        let order = self.topological_order()?;
        let reg = GeneratorRegistry::new();
        let budget = ArtistResourceBudget::for_complexity(self.complexity);
        if self.components.len() > budget.max_components {
            return Err(format!(
                "[PERIKSA] BUDGET_EXCEEDED: plan '{}' has {} components > {:?} max_components ({})",
                self.intent,
                self.components.len(),
                self.complexity,
                budget.max_components
            ));
        }

        let mut id_to_idx = BTreeMap::new();
        for (i, c) in self.components.iter().enumerate() {
            id_to_idx.insert(c.id.clone(), i);
        }

        // Resolve parent_of and boolean_* relationships into effective parent map
        let mut effective_parent: Vec<Option<usize>> = self
            .components
            .iter()
            .map(|c| c.parent_id.as_ref().and_then(|p| id_to_idx.get(p).copied()))
            .collect();
        let mut boolean_ops_for_parent: BTreeMap<usize, f32> = BTreeMap::new();
        for r in &self.relationships {
            let kind = r.kind.trim();
            if kind == "parent_of" {
                if let (Some(&p), Some(&ch)) = (id_to_idx.get(&r.source), id_to_idx.get(&r.target)) {
                    if effective_parent[ch].is_none() {
                        effective_parent[ch] = Some(p);
                    }
                }
            } else if matches!(kind, "boolean_union" | "boolean_difference" | "boolean_intersect") {
                if let (Some(&p), Some(&ch)) = (id_to_idx.get(&r.source), id_to_idx.get(&r.target)) {
                    effective_parent[ch] = Some(p);
                    let code = match kind {
                        "boolean_union" => 1.0,
                        "boolean_difference" => 2.0,
                        _ => 3.0,
                    };
                    boolean_ops_for_parent.insert(p, code);
                }
            }
        }

        // Check hierarchy depth against budget.max_recursion_depth
        for i in 0..self.components.len() {
            let mut d = 0usize;
            let mut cur = effective_parent[i];
            while let Some(p) = cur {
                d += 1;
                if d > budget.max_recursion_depth {
                    return Err(format!(
                        "[PERIKSA] BUDGET_EXCEEDED: component '{}' hierarchy depth {} > max_recursion_depth ({})",
                        self.components[i].id, d, budget.max_recursion_depth
                    ));
                }
                cur = effective_parent[p];
            }
        }

        // Evaluate each component in topological order to obtain local bounds & resolve spatial relationships
        let mut specs: Vec<Option<ParametricGeneratorSpec>> = vec![None; self.components.len()];
        let mut local_bounds: Vec<([f32; 3], [f32; 3])> = vec![([0.0; 3], [0.0; 3]); self.components.len()];
        let mut resolved_offsets: Vec<[f32; 3]> = self.components.iter().map(|c| c.offset).collect();
        let mut world_offsets: Vec<[f32; 3]> = vec![[0.0; 3]; self.components.len()];
        let mut world_scales: Vec<[f32; 3]> = vec![[1.0; 3]; self.components.len()];
        let mut cache_hits = 0usize;

        for &idx in &order {
            let c = &self.components[idx];
            let mut sub = build_component_generator_spec(c, self.seed)?;
            if let Some(&bcode) = boolean_ops_for_parent.get(&idx) {
                sub.params.insert("booleanOp".to_string(), bcode);
            }
            let (_k, mesh, hit) = get_or_generate_mesh(&sub, &reg)?;
            if hit {
                cache_hits += 1;
            }
            let (lmin, lmax) = forma_mesh_bounds_yup(&mesh);
            local_bounds[idx] = (lmin, lmax);
            specs[idx] = Some(sub);

            // Apply spatial relationships where `c` is the source
            let mut off = resolved_offsets[idx];
            for r in &self.relationships {
                if r.source != c.id {
                    continue;
                }
                let Some(&t_idx) = id_to_idx.get(&r.target) else {
                    continue;
                };
                let (tmin, tmax) = local_bounds[t_idx];
                let ts = world_scales[t_idx];
                let to = world_offsets[t_idx];
                let t_world_min = [tmin[0] * ts[0] + to[0], tmin[1] * ts[1] + to[1], tmin[2] * ts[2] + to[2]];
                let t_world_max = [tmax[0] * ts[0] + to[0], tmax[1] * ts[1] + to[1], tmax[2] * ts[2] + to[2]];
                let t_center = [
                    (t_world_min[0] + t_world_max[0]) * 0.5,
                    (t_world_min[1] + t_world_max[1]) * 0.5,
                    (t_world_min[2] + t_world_max[2]) * 0.5,
                ];
                match r.kind.trim() {
                    "above" => {
                        if off[1] <= t_world_max[1] {
                            off[1] = t_world_max[1] - lmin[1];
                        }
                    }
                    "below" => {
                        if off[1] >= t_world_min[1] {
                            off[1] = t_world_min[1] - lmax[1];
                        }
                    }
                    "attached_to" | "connected_to" => {
                        if off == [0.0, 0.0, 0.0] {
                            off = [t_center[0], t_world_max[1] - lmin[1], t_center[2]];
                        }
                    }
                    "aligned_with" => {
                        if off[0] == 0.0 && off[2] == 0.0 {
                            off[0] = t_center[0];
                            off[2] = t_center[2];
                        }
                    }
                    "symmetrical_to" => {
                        if off == [0.0, 0.0, 0.0] {
                            let t_off = resolved_offsets[t_idx];
                            off = [-t_off[0], t_off[1], t_off[2]];
                        }
                    }
                    _ => {}
                }
            }
            resolved_offsets[idx] = off;

            if let Some(p) = effective_parent[idx] {
                let ps = world_scales[p];
                let po = world_offsets[p];
                world_scales[idx] = [ps[0] * c.scale[0], ps[1] * c.scale[1], ps[2] * c.scale[2]];
                world_offsets[idx] = [po[0] + off[0] * ps[0], po[1] + off[1] * ps[1], po[2] + off[2] * ps[2]];
            } else {
                world_scales[idx] = c.scale;
                world_offsets[idx] = off;
            }
        }

        // Build nested ChildGeneratorRef tree so parent_id / parent_of hierarchy is preserved inside ParametricGeneratorSpec
        let mut child_indices: Vec<Vec<usize>> = vec![Vec::new(); self.components.len()];
        let mut roots = Vec::new();
        for &idx in &order {
            if let Some(p) = effective_parent[idx] {
                child_indices[p].push(idx);
            } else {
                roots.push(idx);
            }
        }

        fn build_subtree(
            idx: usize,
            specs: &mut [Option<ParametricGeneratorSpec>],
            components: &[ArtistComponentSpec],
            resolved_offsets: &[[f32; 3]],
            child_indices: &[Vec<usize>],
        ) -> ChildGeneratorRef {
            let mut spec = specs[idx].take().unwrap();
            for &ch in &child_indices[idx] {
                spec.children.push(build_subtree(
                    ch,
                    specs,
                    components,
                    resolved_offsets,
                    child_indices,
                ));
            }
            let c = &components[idx];
            ChildGeneratorRef {
                ref_id: None,
                inline: Some(Box::new(spec)),
                offset: resolved_offsets[idx],
                rot_deg: c.rot_deg,
                scale: c.scale,
            }
        }

        let mut children = Vec::with_capacity(roots.len());
        for r_idx in roots {
            children.push(build_subtree(
                r_idx,
                &mut specs,
                &self.components,
                &resolved_offsets,
                &child_indices,
            ));
        }

        Ok((
            ParametricGeneratorSpec {
                id: self.intent.clone(),
                version: PARAMETRIC_ENGINE_VERSION,
                family: ParametricFamily::Composite,
                seed: self.seed,
                dimensions: None,
                params: BTreeMap::new(),
                operators: Vec::new(),
                children,
                material_slots: BTreeMap::new(),
            },
            cache_hits,
        ))
    }
}

fn forma_mesh_bounds_yup(mesh: &aetheria_rig::mesh::MeshData) -> ([f32; 3], [f32; 3]) {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    let inv = forma_check_invariants(mesh);
    (
        [
            inv.bbox_min[0] as f32,
            inv.bbox_min[2] as f32,
            (-inv.bbox_max[1]) as f32,
        ],
        [
            inv.bbox_max[0] as f32,
            inv.bbox_max[2] as f32,
            (-inv.bbox_min[1]) as f32,
        ],
    )
}

fn selector_from_component(c: &ArtistComponentSpec, default_sel: &str) -> String {
    if let Some(sel) = c
        .operators
        .iter()
        .find_map(|o| o.args.get("selector").and_then(|v| v.as_str()))
    {
        return sel.to_string();
    }
    if let Some(code) = c.params.get("selectorCode").map(|v| v.round() as i32) {
        return match code {
            0 => "all",
            1 => "top",
            2 => "bottom",
            3 => "sides",
            4 => "top_rim",
            5 => "bottom_rim",
            6 => "outer_rim",
            7 => "vertical",
            8 => "sharp",
            _ => default_sel,
        }
        .to_string();
    }
    default_sel.to_string()
}

fn build_component_generator_spec(
    c: &ArtistComponentSpec,
    seed: u64,
) -> Result<ParametricGeneratorSpec, String> {
    let mut params = c.params.clone();
    let mut operators = Vec::new();
    let family = match c.construction.trim() {
        "domain_building" => ParametricFamily::Building,
        "domain_tree" => ParametricFamily::Tree,
        "domain_road" => ParametricFamily::Road,
        "domain_vehicle" => ParametricFamily::Vehicle,
        "domain_furniture" => ParametricFamily::Furniture,
        "domain_machine" => ParametricFamily::Machine,
        "prim_box" => {
            params.insert("shapeKind".to_string(), 0.0);
            ParametricFamily::Primitive
        }
        "prim_sphere" => {
            params.insert("shapeKind".to_string(), 1.0);
            ParametricFamily::Primitive
        }
        "prim_cylinder" => {
            params.insert("shapeKind".to_string(), 2.0);
            ParametricFamily::Primitive
        }
        "prim_cone" => {
            params.insert("shapeKind".to_string(), 3.0);
            ParametricFamily::Primitive
        }
        "prim_torus" => {
            params.insert("shapeKind".to_string(), 4.0);
            ParametricFamily::Primitive
        }
        "extrude_profile" => {
            params.insert("shapeKind".to_string(), 5.0);
            ParametricFamily::Primitive
        }
        "revolve_profile" => {
            params.insert("shapeKind".to_string(), 6.0);
            ParametricFamily::Primitive
        }
        "sweep_along_path" => {
            params.insert("shapeKind".to_string(), 7.0);
            ParametricFamily::Primitive
        }
        "loft_profiles" => {
            params.insert("shapeKind".to_string(), 8.0);
            ParametricFamily::Primitive
        }
        "facade_division" => {
            params.insert("shapeKind".to_string(), 9.0);
            ParametricFamily::Primitive
        }
        "subdivide_midpoint" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            let levels = params.get("levels").copied().unwrap_or(1.0).round() as u64;
            args.insert("levels".to_string(), json!(levels.clamp(1, 3)));
            operators.push(OperatorSpec {
                kind: "subdivide".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "repeat_grid" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            for k in ["nx", "ny", "nz"] {
                let v = params.get(k).copied().unwrap_or(1.0).round().max(1.0) as u64;
                args.insert(k.to_string(), json!(v));
            }
            for k in ["sx", "sy", "sz"] {
                let v = params.get(k).copied().unwrap_or(1.0);
                args.insert(k.to_string(), json!(v));
            }
            operators.push(OperatorSpec {
                kind: "repeat_grid".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "mirror" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let offset_x = c
                .dimensions
                .map(|d| d[0] * 0.6)
                .unwrap_or(0.6);
            operators.push(OperatorSpec {
                kind: "translate".to_string(),
                args: BTreeMap::from([("x".to_string(), json!(params.get("offsetX").copied().unwrap_or(offset_x)))]),
            });
            let mut args = BTreeMap::new();
            args.insert("x".to_string(), json!(params.get("x").copied().unwrap_or(1.0) != 0.0));
            args.insert("y".to_string(), json!(params.get("y").copied().unwrap_or(0.0) != 0.0));
            args.insert("z".to_string(), json!(params.get("z").copied().unwrap_or(0.0) != 0.0));
            operators.push(OperatorSpec {
                kind: "mirror".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "snap_to_floor" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert("floorY".to_string(), json!(params.get("floorY").copied().unwrap_or(0.0)));
            operators.push(OperatorSpec {
                kind: "snap_to_floor".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "distribute_along_path" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "count".to_string(),
                json!(params.get("count").copied().unwrap_or(4.0).round().max(1.0) as u64),
            );
            args.insert("stepZ".to_string(), json!(params.get("stepZ").copied().unwrap_or(1.5)));
            operators.push(OperatorSpec {
                kind: "distribute_along_path".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "bevel_edges" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "selector".to_string(),
                json!(selector_from_component(c, "all")),
            );
            args.insert("width".to_string(), json!(params.get("width").copied().unwrap_or(0.06)));
            args.insert(
                "segments".to_string(),
                json!(params.get("segments").copied().unwrap_or(1.0).round().clamp(1.0, 8.0) as u64),
            );
            operators.push(OperatorSpec {
                kind: "bevel_edges".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "shell_solid" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert("thickness".to_string(), json!(params.get("thickness").copied().unwrap_or(0.06)));
            args.insert("openTop".to_string(), json!(params.get("openTop").copied().unwrap_or(1.0) != 0.0));
            operators.push(OperatorSpec {
                kind: "shell_solid".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "extrude_faces" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "selector".to_string(),
                json!(selector_from_component(c, "top")),
            );
            args.insert("dist".to_string(), json!(params.get("dist").copied().unwrap_or(0.25)));
            operators.push(OperatorSpec {
                kind: "extrude_faces".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "inset_faces" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "selector".to_string(),
                json!(selector_from_component(c, "top")),
            );
            args.insert("amount".to_string(), json!(params.get("amount").copied().unwrap_or(0.1)));
            args.insert("depth".to_string(), json!(params.get("depth").copied().unwrap_or(0.0)));
            operators.push(OperatorSpec {
                kind: "inset_faces".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "subsurf_catmull_clark" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "levels".to_string(),
                json!(params.get("levels").copied().unwrap_or(1.0).round().clamp(1.0, 3.0) as u64),
            );
            if let Some(cd) = params.get("creaseDeg") {
                args.insert("creaseDeg".to_string(), json!(cd));
            }
            operators.push(OperatorSpec {
                kind: "subsurf_catmull_clark".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "deform_simple" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            let mode = c
                .operators
                .iter()
                .find_map(|o| o.args.get("mode").and_then(|v| v.as_str()))
                .unwrap_or("bend");
            args.insert("mode".to_string(), json!(mode));
            args.insert(
                "axis".to_string(),
                json!(c
                    .operators
                    .iter()
                    .find_map(|o| o.args.get("axis").and_then(|v| v.as_str()))
                    .unwrap_or("y")),
            );
            args.insert(
                "angleDeg".to_string(),
                json!(params.get("angleDeg").copied().unwrap_or(25.0)),
            );
            args.insert(
                "factor".to_string(),
                json!(params.get("factor").copied().unwrap_or(0.5)),
            );
            args.insert(
                "subdivs".to_string(),
                json!(params.get("subdivs").copied().unwrap_or(4.0).round().clamp(2.0, 24.0) as u64),
            );
            operators.push(OperatorSpec {
                kind: "deform_simple".to_string(),
                args,
            });
            operators.push(OperatorSpec {
                kind: "snap_to_floor".to_string(),
                args: BTreeMap::from([("floorY".to_string(), json!(0.0))]),
            });
            ParametricFamily::Primitive
        }
        "solidify_mesh" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "thickness".to_string(),
                json!(params.get("thickness").copied().unwrap_or(0.06)),
            );
            args.insert(
                "offset".to_string(),
                json!(params.get("offset").copied().unwrap_or(0.0)),
            );
            args.insert(
                "openTop".to_string(),
                json!(params.get("openTop").copied().unwrap_or(1.0) != 0.0),
            );
            operators.push(OperatorSpec {
                kind: "solidify_mesh".to_string(),
                args,
            });
            operators.push(OperatorSpec {
                kind: "snap_to_floor".to_string(),
                args: BTreeMap::from([("floorY".to_string(), json!(0.0))]),
            });
            ParametricFamily::Primitive
        }
        "radial_array" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "count".to_string(),
                json!(params.get("count").copied().unwrap_or(6.0).round().clamp(1.0, 256.0) as u64),
            );
            args.insert(
                "radius".to_string(),
                json!(params.get("radius").copied().unwrap_or(0.8)),
            );
            args.insert("axis".to_string(), json!("y"));
            operators.push(OperatorSpec {
                kind: "radial_array".to_string(),
                args,
            });
            operators.push(OperatorSpec {
                kind: "snap_to_floor".to_string(),
                args: BTreeMap::from([("floorY".to_string(), json!(0.0))]),
            });
            ParametricFamily::Primitive
        }
        "decimate" => {
            params.entry("shapeKind".to_string()).or_insert(1.0);
            let mut args = BTreeMap::new();
            args.insert(
                "targetRatio".to_string(),
                json!(params.get("targetRatio").copied().unwrap_or(0.5)),
            );
            operators.push(OperatorSpec {
                kind: "decimate".to_string(),
                args,
            });
            operators.push(OperatorSpec {
                kind: "snap_to_floor".to_string(),
                args: BTreeMap::from([("floorY".to_string(), json!(0.0))]),
            });
            ParametricFamily::Primitive
        }
        "remesh_voxel" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "voxelSize".to_string(),
                json!(params.get("voxelSize").copied().unwrap_or(0.15)),
            );
            operators.push(OperatorSpec {
                kind: "remesh_voxel".to_string(),
                args,
            });
            operators.push(OperatorSpec {
                kind: "snap_to_floor".to_string(),
                args: BTreeMap::from([("floorY".to_string(), json!(0.0))]),
            });
            ParametricFamily::Primitive
        }
        "uv_unwrap" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let mut args = BTreeMap::new();
            args.insert(
                "angleDeg".to_string(),
                json!(params.get("angleDeg").copied().unwrap_or(66.0)),
            );
            args.insert(
                "margin".to_string(),
                json!(params.get("margin").copied().unwrap_or(0.02)),
            );
            operators.push(OperatorSpec {
                kind: "uv_unwrap".to_string(),
                args,
            });
            ParametricFamily::Primitive
        }
        "boolean_union" | "boolean_difference" | "boolean_intersect" => {
            params.entry("shapeKind".to_string()).or_insert(0.0);
            let bcode = match c.construction.trim() {
                "boolean_union" => 1.0,
                "boolean_difference" => 2.0,
                _ => 3.0,
            };
            params.entry("booleanOp".to_string()).or_insert(bcode);
            ParametricFamily::Primitive
        }
        other => {
            return Err(format!(
                "[PERIKSA] UNSUPPORTED_CAPABILITY: construction '{}' on component '{}'",
                other, c.id
            ));
        }
    };
    operators.extend(c.operators.iter().cloned());

    Ok(ParametricGeneratorSpec {
        id: c.id.clone(),
        version: PARAMETRIC_ENGINE_VERSION,
        family,
        seed,
        dimensions: c.dimensions,
        params,
        operators,
        children: Vec::new(),
        material_slots: BTreeMap::new(),
    })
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spatial_diagnostics: Vec<String>,
}

pub fn execute_artist_plan(
    plan: &Artist3dConstructionPlan,
    preview_out: Option<&Path>,
) -> Result<ArtistExecutionReport, String> {
    execute_artist_plan_with_usage(plan, preview_out, 1, 1)
}

pub fn execute_artist_plan_with_usage(
    plan: &Artist3dConstructionPlan,
    preview_out: Option<&Path>,
    plan_iteration: usize,
    tool_calls: usize,
) -> Result<ArtistExecutionReport, String> {
    let (rep, _) = execute_artist_plan_core(plan, preview_out, plan_iteration, tool_calls)?;
    Ok(rep)
}

/// Executes `plan` via Forma and returns both the QA report and the final merged Y-up `MeshData`.
pub fn execute_artist_plan_with_mesh(
    plan: &Artist3dConstructionPlan,
    preview_out: Option<&Path>,
    plan_iteration: usize,
    tool_calls: usize,
) -> Result<(ArtistExecutionReport, aetheria_rig::mesh::MeshData), String> {
    execute_artist_plan_core(plan, preview_out, plan_iteration, tool_calls)
}

fn execute_artist_plan_core(
    plan: &Artist3dConstructionPlan,
    preview_out: Option<&Path>,
    plan_iteration: usize,
    tool_calls: usize,
) -> Result<(ArtistExecutionReport, aetheria_rig::mesh::MeshData), String> {
    let t0 = Instant::now();
    let budget = ArtistResourceBudget::for_complexity(plan.complexity);
    if plan_iteration > budget.max_plan_iterations {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: plan '{}' planIteration {} > {:?} max_plan_iterations ({})",
            plan.intent, plan_iteration, budget.complexity, budget.max_plan_iterations
        ));
    }
    if tool_calls > budget.max_tool_calls {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: plan '{}' toolCallCount {} > {:?} max_tool_calls ({})",
            plan.intent, tool_calls, budget.complexity, budget.max_tool_calls
        ));
    }

    let (gen, mut cache_hits) = plan.compile_with_cache_stats()?;
    let reg = GeneratorRegistry::new();
    let (_key, mesh, root_hit) = get_or_generate_mesh(&gen, &reg)?;
    if root_hit {
        cache_hits += 1;
    }

    let qa_report = lint_parametric_mesh_with_forma(&gen, &mesh, 0.0, plan.allow_floating, false);
    if qa_report.vertex_count > budget.max_vertices || qa_report.triangle_count > budget.max_triangles {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: plan '{}' ({}v/{}t > {:?} budget {}v/{}t)",
            plan.intent,
            qa_report.vertex_count,
            qa_report.triangle_count,
            budget.complexity,
            budget.max_vertices,
            budget.max_triangles
        ));
    }

    let features_summary = (!mesh.vertices.is_empty() && !mesh.indices.is_empty())
        .then(|| forma_extract_features(&mesh).summary(&plan.intent, Unit::Meter));

    // Evaluate spatial clearance / contact telemetry for attached/connected component pairs via Forma.
    let mut spatial_diagnostics = Vec::new();
    let contact_rels: Vec<&ArtistRelationship> = plan
        .relationships
        .iter()
        .filter(|r| matches!(r.kind.trim(), "attached_to" | "connected_to" | "above" | "below"))
        .collect();
    if !contact_rels.is_empty() {
        let mut comp_meshes = BTreeMap::new();
        for c in &plan.components {
            if let Ok(sub) = build_component_generator_spec(c, plan.seed) {
                if let Ok((_, m, _)) = get_or_generate_mesh(&sub, &reg) {
                    let mat = Mat4::from_scale_rotation_translation(
                        Vec3::from_array(c.scale),
                        Quat::from_euler(
                            glam::EulerRot::YXZ,
                            c.rot_deg[1].to_radians(),
                            c.rot_deg[0].to_radians(),
                            c.rot_deg[2].to_radians(),
                        ),
                        Vec3::from_array(c.offset),
                    );
                    let transformed = forma_transform_mesh(&m, mat);
                    comp_meshes.insert(c.id.as_str(), transformed);
                }
            }
        }
        for r in contact_rels {
            if let (Some(a), Some(b)) = (
                comp_meshes.get(r.source.as_str()),
                comp_meshes.get(r.target.as_str()),
            ) {
                let (kind, gap) = forma_contact(a, b);
                let cl = forma_clearance(a, b);
                spatial_diagnostics.push(format!(
                    "{}({})->{}: {:?} gap={:.4}m min_dist={:.4}m",
                    r.kind, r.source, r.target, kind, gap, cl.min_distance
                ));
            }
        }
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

    Ok((
        ArtistExecutionReport {
            ok: qa_report.ok,
            intent: plan.intent.clone(),
            complexity: plan.complexity,
            component_count: plan.components.len(),
            cache_hits,
            qa_report,
            execution_ms: t0.elapsed().as_secs_f64() * 1000.0,
            preview_path,
            features_summary,
            spatial_diagnostics,
        },
        mesh.as_ref().clone(),
    ))
}

/// Targeted repair: updates ONLY `component_id` in `plan` (preserving all other components & IDs),
/// re-validates dependencies, and re-executes without regenerating unaffected parts from scratch.
pub fn repair_artist_component(
    plan: &mut Artist3dConstructionPlan,
    component_id: &str,
    replacement: ArtistComponentSpec,
    preview_out: Option<&Path>,
) -> Result<ArtistExecutionReport, String> {
    repair_artist_component_with_usage(plan, component_id, replacement, preview_out, 1, 1)
}

pub fn repair_artist_component_with_usage(
    plan: &mut Artist3dConstructionPlan,
    component_id: &str,
    replacement: ArtistComponentSpec,
    preview_out: Option<&Path>,
    repair_iteration: usize,
    tool_calls: usize,
) -> Result<ArtistExecutionReport, String> {
    let (rep, _) = repair_artist_component_with_mesh(
        plan,
        component_id,
        replacement,
        preview_out,
        repair_iteration,
        tool_calls,
    )?;
    Ok(rep)
}

/// Targeted repair returning both `ArtistExecutionReport` and updated `MeshData`.
pub fn repair_artist_component_with_mesh(
    plan: &mut Artist3dConstructionPlan,
    component_id: &str,
    replacement: ArtistComponentSpec,
    preview_out: Option<&Path>,
    repair_iteration: usize,
    tool_calls: usize,
) -> Result<(ArtistExecutionReport, aetheria_rig::mesh::MeshData), String> {
    let budget = ArtistResourceBudget::for_complexity(plan.complexity);
    if repair_iteration > budget.max_repair_iterations {
        return Err(format!(
            "[PERIKSA] BUDGET_EXCEEDED: plan '{}' repairIteration {} > {:?} max_repair_iterations ({})",
            plan.intent, repair_iteration, budget.complexity, budget.max_repair_iterations
        ));
    }
    if replacement.id != component_id {
        return Err(format!(
            "[PERIKSA] targeted repair must preserve component id '{}' (got '{}')",
            component_id, replacement.id
        ));
    }
    let Some(slot) = plan.components.iter_mut().find(|c| c.id == component_id) else {
        return Err(format!(
            "[PERIKSA] INVALID_REFERENCE: targeted repair cannot find component '{}'",
            component_id
        ));
    };
    *slot = replacement;
    execute_artist_plan_core(plan, preview_out, 1, tool_calls)
}
