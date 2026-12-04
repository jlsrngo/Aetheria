//! Parametric Generator Framework (Part 7/19): declarative generator schema,
//! deterministic seeded RNG, cycle detection, recursion depth limit, and mesh budgets.

use crate::mesh::MeshData;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_RECURSION_DEPTH: usize = 8;
pub const MAX_GENERATED_VERTICES: usize = 65_536;
pub const MAX_GENERATED_TRIS: usize = 65_536;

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
        self.params.get(key).copied().filter(|v| v.is_finite()).unwrap_or(default)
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
        Ok(())
    }
}

/// Deterministic SplitMix64 PRNG for parametric variation.
#[derive(Debug, Clone, Copy)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed ^ 0x9e3779b97f4a7c15 }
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
