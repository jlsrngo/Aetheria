//! Parametric Generator Framework (Part 7/19): declarative generator schema,
//! deterministic seeded RNG, cycle detection, recursion depth limit, and mesh budgets.

use crate::mesh::MeshData;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_RECURSION_DEPTH: usize = 8;
pub const MAX_GENERATED_VERTICES: usize = 65_536;
pub const MAX_GENERATED_TRIS: usize = 65_536;
pub const PARAMETRIC_ENGINE_VERSION: u32 = 1;

fn default_spec_version() -> u32 {
    PARAMETRIC_ENGINE_VERSION
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParametricFamily {
    Building,
    Tree,
    Road,
    Vehicle,
    Furniture,
    Machine,
    Primitive,
    Composite,
}

impl Default for ParametricFamily {
    fn default() -> Self {
        Self::Primitive
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorSpec {
    pub kind: String,
    #[serde(default)]
    pub args: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildGeneratorRef {
    #[serde(default)]
    pub ref_id: Option<String>,
    #[serde(default)]
    pub inline: Option<Box<ParametricGeneratorSpec>>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default = "default_one_vec3")]
    pub scale: [f32; 3],
}

fn default_one_vec3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricGeneratorSpec {
    pub id: String,
    #[serde(default = "default_spec_version")]
    pub version: u32,
    #[serde(default)]
    pub family: ParametricFamily,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub dimensions: Option<[f32; 3]>,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub operators: Vec<OperatorSpec>,
    #[serde(default)]
    pub children: Vec<ChildGeneratorRef>,
    #[serde(default)]
    pub material_slots: BTreeMap<String, String>,
}

impl Default for ParametricGeneratorSpec {
    fn default() -> Self {
        Self {
            id: "default_gen".to_string(),
            version: PARAMETRIC_ENGINE_VERSION,
            family: ParametricFamily::Primitive,
            seed: 1,
            dimensions: None,
            params: BTreeMap::new(),
            operators: Vec::new(),
            children: Vec::new(),
            material_slots: BTreeMap::new(),
        }
    }
}

impl ParametricGeneratorSpec {
    pub fn param(&self, key: &str, default: f32) -> f32 {
        self.params
            .get(key)
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[PERIKSA] ParametricGeneratorSpec.id cannot be empty".to_string());
        }
        if let Some(d) = self.dimensions {
            if !d.iter().all(|v| v.is_finite() && *v > 0.0) {
                return Err(format!(
                    "[PERIKSA] generator '{}' dimensions {:?} must be finite > 0",
                    self.id, d
                ));
            }
        }
        for (k, v) in &self.params {
            if !v.is_finite() {
                return Err(format!(
                    "[PERIKSA] generator '{}' param '{}' is non-finite",
                    self.id, k
                ));
            }
        }
        if self.version == 0 {
            return Err(format!(
                "[PERIKSA] generator '{}' version must be >= 1",
                self.id
            ));
        }
        for op in &self.operators {
            if !is_supported_operator_kind(&op.kind) {
                return Err(format!(
                    "[PERIKSA] UNSUPPORTED_CAPABILITY: unknown grammar operator '{}' on generator '{}'",
                    op.kind, self.id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricCapabilityInfo {
    pub op: &'static str,
    pub category: &'static str,
    pub inputs: &'static str,
    pub output: &'static str,
    pub cost_estimate: &'static str,
    pub constraints: &'static str,
}

pub fn supported_parametric_capabilities() -> Vec<ParametricCapabilityInfo> {
    vec![
        ParametricCapabilityInfo {
            op: "prim_box",
            category: "primitive",
            inputs: "dimensions[3]",
            output: "MeshData",
            cost_estimate: "O(1)",
            constraints: "dims > 0",
        },
        ParametricCapabilityInfo {
            op: "prim_sphere",
            category: "primitive",
            inputs: "dimensions[0] (diameter)",
            output: "MeshData",
            cost_estimate: "O(rings*segs)",
            constraints: "dims > 0",
        },
        ParametricCapabilityInfo {
            op: "prim_cylinder",
            category: "primitive",
            inputs: "dimensions[0,1]",
            output: "MeshData",
            cost_estimate: "O(segs)",
            constraints: "dims > 0",
        },
        ParametricCapabilityInfo {
            op: "prim_cone",
            category: "primitive",
            inputs: "dimensions[0,1,2]",
            output: "MeshData",
            cost_estimate: "O(segs)",
            constraints: "dims > 0",
        },
        ParametricCapabilityInfo {
            op: "prim_torus",
            category: "primitive",
            inputs: "majorR, minorR",
            output: "MeshData",
            cost_estimate: "O(ms*ns)",
            constraints: "r > 0",
        },
        ParametricCapabilityInfo {
            op: "extrude_profile",
            category: "surface",
            inputs: "profileKind, dimensions, height",
            output: "MeshData",
            cost_estimate: "O(pts)",
            constraints: "pts >= 2, height > 0",
        },
        ParametricCapabilityInfo {
            op: "revolve_profile",
            category: "surface",
            inputs: "rBottom, rMid, rTop, segs",
            output: "MeshData",
            cost_estimate: "O(pts*segs)",
            constraints: "segs 4..64",
        },
        ParametricCapabilityInfo {
            op: "sweep_along_path",
            category: "surface",
            inputs: "radius, bendX, bendZ, height",
            output: "MeshData",
            cost_estimate: "O(pts*path)",
            constraints: "path >= 2",
        },
        ParametricCapabilityInfo {
            op: "loft_profiles",
            category: "surface",
            inputs: "dimensions, midScale, topScale",
            output: "MeshData",
            cost_estimate: "O(rings*pts)",
            constraints: "equal pts/ring",
        },
        ParametricCapabilityInfo {
            op: "subdivide_midpoint",
            category: "topology",
            inputs: "levels (1..3)",
            output: "MeshData",
            cost_estimate: "O(4^levels*tris)",
            constraints: "levels <= 3",
        },
        ParametricCapabilityInfo {
            op: "repeat_grid",
            category: "grammar",
            inputs: "nx,ny,nz,sx,sy,sz",
            output: "MeshData",
            cost_estimate: "O(n*tris)",
            constraints: "each <= 32",
        },
        ParametricCapabilityInfo {
            op: "mirror",
            category: "grammar",
            inputs: "x,y,z bool",
            output: "MeshData",
            cost_estimate: "O(2^axes*tris)",
            constraints: "non-zero mesh",
        },
        ParametricCapabilityInfo {
            op: "facade_division",
            category: "grammar",
            inputs: "w,floorH,cols,floors",
            output: "MeshData",
            cost_estimate: "O(cols+floors)",
            constraints: "cols<=24,floors<=32",
        },
        ParametricCapabilityInfo {
            op: "snap_to_floor",
            category: "grammar",
            inputs: "floorY",
            output: "MeshData",
            cost_estimate: "O(verts)",
            constraints: "finite floorY",
        },
        ParametricCapabilityInfo {
            op: "distribute_along_path",
            category: "grammar",
            inputs: "count, stepZ",
            output: "MeshData",
            cost_estimate: "O(count*tris)",
            constraints: "count 1..32",
        },
        ParametricCapabilityInfo {
            op: "domain_building",
            category: "composable",
            inputs: "dimensions, floors, windowCols, doorHeight",
            output: "MeshData",
            cost_estimate: "low",
            constraints: "doorHeight 1.8..2.6",
        },
        ParametricCapabilityInfo {
            op: "domain_tree",
            category: "composable",
            inputs: "dimensions, trunkRadius, canopyClusters",
            output: "MeshData",
            cost_estimate: "low",
            constraints: "clusters 1..8",
        },
        ParametricCapabilityInfo {
            op: "domain_road",
            category: "composable",
            inputs: "dimensions",
            output: "MeshData",
            cost_estimate: "low",
            constraints: "width >= 1.5",
        },
        ParametricCapabilityInfo {
            op: "domain_vehicle",
            category: "composable",
            inputs: "dimensions, wheelRadius",
            output: "MeshData",
            cost_estimate: "low",
            constraints: "wheelRadius 0.15..0.7",
        },
        ParametricCapabilityInfo {
            op: "domain_furniture",
            category: "composable",
            inputs: "dimensions, legRadius, topThickness",
            output: "MeshData",
            cost_estimate: "low",
            constraints: "dims >= 0.3",
        },
        ParametricCapabilityInfo {
            op: "domain_machine",
            category: "composable",
            inputs: "dimensions, gearTeeth",
            output: "MeshData",
            cost_estimate: "low",
            constraints: "gearTeeth 4..24",
        },
        ParametricCapabilityInfo {
            op: "bevel_edges",
            category: "forma_poly",
            inputs: "selector (all|top_rim|bottom_rim|outer_rim|vertical|sharp), width, segments",
            output: "MeshData",
            cost_estimate: "O(edges)",
            constraints: "width > 0, segs 1..8",
        },
        ParametricCapabilityInfo {
            op: "shell_solid",
            category: "forma_poly",
            inputs: "thickness, openTop",
            output: "MeshData",
            cost_estimate: "O(verts+faces)",
            constraints: "thickness > 0",
        },
        ParametricCapabilityInfo {
            op: "extrude_faces",
            category: "forma_poly",
            inputs: "selector (top|bottom|sides|all), dist",
            output: "MeshData",
            cost_estimate: "O(faces)",
            constraints: "dist != 0",
        },
        ParametricCapabilityInfo {
            op: "inset_faces",
            category: "forma_poly",
            inputs: "selector (top|bottom|sides|all), amount, depth",
            output: "MeshData",
            cost_estimate: "O(faces)",
            constraints: "amount > 0",
        },
        ParametricCapabilityInfo {
            op: "subsurf_catmull_clark",
            category: "forma_poly",
            inputs: "levels (1..3), creaseDeg",
            output: "MeshData",
            cost_estimate: "O(4^levels*faces)",
            constraints: "levels 1..3",
        },
        ParametricCapabilityInfo {
            op: "boolean_union",
            category: "forma_csg",
            inputs: "target + tool meshes",
            output: "MeshData",
            cost_estimate: "O(tris*log)",
            constraints: "closed manifold inputs",
        },
        ParametricCapabilityInfo {
            op: "boolean_difference",
            category: "forma_csg",
            inputs: "target - tool meshes",
            output: "MeshData",
            cost_estimate: "O(tris*log)",
            constraints: "closed manifold inputs",
        },
        ParametricCapabilityInfo {
            op: "boolean_intersect",
            category: "forma_csg",
            inputs: "target & tool meshes",
            output: "MeshData",
            cost_estimate: "O(tris*log)",
            constraints: "closed manifold inputs",
        },
        ParametricCapabilityInfo {
            op: "deform_simple",
            category: "forma_deform",
            inputs: "mode (bend|twist|taper), axis, angleDeg, factor",
            output: "MeshData",
            cost_estimate: "O(tris)",
            constraints: "finite params",
        },
        ParametricCapabilityInfo {
            op: "solidify_mesh",
            category: "forma_deform",
            inputs: "thickness, offset, openTop",
            output: "MeshData",
            cost_estimate: "O(verts+faces)",
            constraints: "thickness != 0",
        },
        ParametricCapabilityInfo {
            op: "radial_array",
            category: "forma_ops",
            inputs: "count, radius, axis (x|y|z), unionAll",
            output: "MeshData",
            cost_estimate: "O(count*tris)",
            constraints: "count 1..256",
        },
        ParametricCapabilityInfo {
            op: "decimate",
            category: "forma_remesh",
            inputs: "targetRatio (0.05..1.0), targetFaces",
            output: "MeshData",
            cost_estimate: "O(tris*log)",
            constraints: "ratio in 0.05..=1.0",
        },
        ParametricCapabilityInfo {
            op: "remesh_voxel",
            category: "forma_remesh",
            inputs: "voxelSize",
            output: "MeshData",
            cost_estimate: "O(grid^3)",
            constraints: "watertight output",
        },
        ParametricCapabilityInfo {
            op: "uv_unwrap",
            category: "forma_uv",
            inputs: "angleDeg, margin",
            output: "MeshData+UvStats",
            cost_estimate: "O(verts*log)",
            constraints: "non-empty mesh",
        },
    ]
}

pub fn validate_parametric_op(op: &str) -> Result<(), String> {
    let norm = op.trim();
    if supported_parametric_capabilities()
        .iter()
        .any(|c| c.op == norm)
    {
        return Ok(());
    }
    let alt = match norm {
        "boolean_csg" | "boolean" => {
            "use `boolean_union`, `boolean_difference`, or `boolean_intersect`"
        }
        "sculpt_brush" | "sculpt" => {
            "use `loft_profiles`, `sweep_along_path`, or `subsurf_catmull_clark`"
        }
        "bevel" => "use `bevel_edges` (with `selector`, `width`, `segments`)",
        _ => "query `rig_studio` action=`describe` topic=`geometry_ops`",
    };
    Err(format!(
        "[PERIKSA] UNSUPPORTED_CAPABILITY '{}'; alternative: {}",
        op, alt
    ))
}

pub fn is_supported_operator_kind(kind: &str) -> bool {
    matches!(
        kind.trim(),
        "repeat_grid"
            | "mirror"
            | "snap_to_floor"
            | "subdivide"
            | "subdivide_midpoint"
            | "translate"
            | "scale"
            | "rotate_y"
            | "facade_division"
            | "distribute_along_path"
            | "along_path"
            | "bevel_edges"
            | "bevel"
            | "shell_solid"
            | "shell"
            | "extrude_faces"
            | "inset_faces"
            | "subsurf_catmull_clark"
            | "subsurf"
            | "deform_simple"
            | "deform"
            | "solidify_mesh"
            | "solidify"
            | "decimate"
            | "remesh_voxel"
            | "remesh"
            | "radial_array"
            | "uv_unwrap"
    )
}

/// Deterministic SplitMix64 PRNG for parametric variation.
#[derive(Debug, Clone, Copy)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9e3779b97f4a7c15,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

/// Registry holding named `ParametricGeneratorSpec` definitions with cycle & depth guards.
#[derive(Debug, Clone, Default)]
pub struct GeneratorRegistry {
    specs: BTreeMap<String, ParametricGeneratorSpec>,
}

impl GeneratorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, spec: ParametricGeneratorSpec) -> Result<(), String> {
        spec.validate()?;
        self.specs.insert(spec.id.clone(), spec);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&ParametricGeneratorSpec> {
        self.specs.get(id)
    }

    /// Validates that `spec` and its `children` graph contain no cycles and stay within `MAX_RECURSION_DEPTH`.
    pub fn validate_graph(&self, spec: &ParametricGeneratorSpec) -> Result<(), String> {
        let mut active = BTreeSet::new();
        self.walk_graph(spec, 0, &mut active)
    }

    fn walk_graph(
        &self,
        spec: &ParametricGeneratorSpec,
        depth: usize,
        active: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        spec.validate()?;
        if depth > MAX_RECURSION_DEPTH {
            return Err(format!(
                "[PERIKSA] generator '{}' exceeded MAX_RECURSION_DEPTH ({})",
                spec.id, MAX_RECURSION_DEPTH
            ));
        }
        if !active.insert(spec.id.clone()) {
            return Err(format!(
                "[PERIKSA] cyclic generator dependency detected on '{}'",
                spec.id
            ));
        }
        for child in &spec.children {
            if let Some(ref inline) = child.inline {
                self.walk_graph(inline, depth + 1, active)?;
            } else if let Some(ref rid) = child.ref_id {
                let target = self.specs.get(rid).ok_or_else(|| {
                    format!(
                        "[PERIKSA] generator '{}' references unknown child generator '{}'",
                        spec.id, rid
                    )
                })?;
                self.walk_graph(target, depth + 1, active)?;
            }
        }
        active.remove(&spec.id);
        Ok(())
    }
}

pub fn enforce_mesh_budget(id: &str, mesh: &MeshData) -> Result<(), String> {
    let tris = mesh.indices.len() / 3;
    if mesh.vertices.len() > MAX_GENERATED_VERTICES || tris > MAX_GENERATED_TRIS {
        return Err(format!(
            "[PERIKSA] generator '{}' mesh ({} verts, {} tris) exceeds budget ({} / {})",
            id,
            mesh.vertices.len(),
            tris,
            MAX_GENERATED_VERTICES,
            MAX_GENERATED_TRIS
        ));
    }
    Ok(())
}
