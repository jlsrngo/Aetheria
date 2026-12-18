//! Polyhedral B-Rep mesh with double-precision vertices, half-edge adjacency queries,
//! persistent topological lineage, and semantic face tags.

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::math::{Aabb, Vec3};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type LineageId = u64;

#[inline]
fn default_emissive_strength() -> f32 {
    1.0
}

#[inline]
fn default_ior() -> f32 {
    1.5
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Material {
    pub name: String,
    /// Display sRGB `[r, g, b]` plus linear `alpha` in `0.0..=1.0`.
    /// Converted to linear RGB on glTF 2.0 `baseColorFactor` export.
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Display sRGB emissive color `[r, g, b]` in `0.0..=1.0` (all zeros = non-emissive).
    #[serde(default)]
    pub emissive: [f32; 3],
    /// Emissive intensity multiplier (`>= 0.0`, default `1.0`; emits `KHR_materials_emissive_strength` when `!= 1.0`).
    #[serde(default = "default_emissive_strength")]
    pub emissive_strength: f32,
    /// Optical transmission factor `0.0..=1.0` (`KHR_materials_transmission`) for glass/water.
    #[serde(default)]
    pub transmission: f32,
    /// Index of refraction (`1.0..=3.0`, default `1.5`; emits `KHR_materials_ior` when `!= 1.5`).
    #[serde(default = "default_ior")]
    pub ior: f32,
    /// Render both sides of faces (emits glTF `doubleSided: true`).
    #[serde(default)]
    pub double_sided: bool,
    /// K-MAT18 clearcoat layer strength (`KHR_materials_clearcoat`), 0..1.
    #[serde(default)]
    pub clearcoat: f32,
    /// Clearcoat roughness factor, 0..1.
    #[serde(default)]
    pub clearcoat_roughness: f32,
    /// K-MAT18 sheen (fabric fuzz) strength (`KHR_materials_sheen`), 0..1.
    #[serde(default)]
    pub sheen: f32,
    /// Sheen color (sRGB); used when `sheen > 0`.
    #[serde(default)]
    pub sheen_color: [f32; 3],
    /// Sheen roughness factor, 0..1.
    #[serde(default)]
    pub sheen_roughness: f32,
    /// K-MAT18 thin-film iridescence strength (`KHR_materials_iridescence`), 0..1.
    #[serde(default)]
    pub iridescence: f32,
    /// K-MAT18 anisotropic highlight strength (`KHR_materials_anisotropy`), 0..1.
    #[serde(default)]
    pub anisotropy: f32,
    /// K-MAT18 VRM MToon parameters (`VRMC_materials_mtoon`) when present.
    #[serde(default)]
    pub mtoon: Option<MtoonParams>,
}

/// VRM 1.0 MToon extension parameters (K-MAT18 subset carried by Material).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MtoonParams {
    /// Shade (shadow-side) color, sRGB 0..1.
    pub shade_color: [f32; 3],
    /// Outline width in texture units (glTF `outlineWidthFactor`).
    #[serde(default)]
    pub outline_width: f32,
    /// Outline color, sRGB 0..1.
    #[serde(default = "default_mtoon_outline")]
    pub outline_color: [f32; 3],
}

fn default_mtoon_outline() -> [f32; 3] {
    [0.0, 0.0, 0.0]
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: "default".into(),
            color: [0.78, 0.80, 0.84, 1.0],
            metallic: 0.0,
            roughness: 0.55,
            emissive: [0.0, 0.0, 0.0],
            emissive_strength: 1.0,
            transmission: 0.0,
            ior: 1.5,
            double_sided: false,
            clearcoat: 0.0,
            clearcoat_roughness: 0.0,
            sheen: 0.0,
            sheen_color: [1.0, 1.0, 1.0],
            sheen_roughness: 0.5,
            iridescence: 0.0,
            anisotropy: 0.0,
            mtoon: None,
        }
    }
}

/// Where a part's exported glTF node origin (pivot) sits. Geometry is written relative to the
/// pivot and the node is translated to it, so the part lands in the same world position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum Pivot {
    /// World origin: vertices stay in world space and the node has no translation (legacy behaviour).
    #[default]
    Origin,
    /// Bounding-box centre.
    Center,
    /// Bounding-box bottom centre (centre in X/Y, minimum Z): the usual engine "BottomCenter" pivot.
    Base,
    /// Explicit point in model coordinates (for example a hinge axis).
    Point([f64; 3]),
}

impl Pivot {
    /// Parse a named pivot mode: `origin`, `center`/`centre`, or `base`/`bottom`.
    pub fn parse(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_lowercase().as_str() {
            "origin" | "world" => Ok(Pivot::Origin),
            "center" | "centre" => Ok(Pivot::Center),
            "base" | "bottom" => Ok(Pivot::Base),
            other => Err(format!("unknown pivot '{other}' (expected origin, center, base, or a point (x,y,z))")),
        }
    }

    /// Resolve the pivot to a point in model coordinates for `mesh`.
    pub fn resolve(&self, mesh: &PolyMesh) -> Vec3 {
        match *self {
            Pivot::Origin => Vec3::ZERO,
            Pivot::Point(p) => Vec3::new(p[0], p[1], p[2]),
            Pivot::Center | Pivot::Base => {
                if mesh.verts.is_empty() {
                    return Vec3::ZERO;
                }
                let bb = mesh.aabb();
                let c = (bb.min + bb.max) * 0.5;
                if *self == Pivot::Base { Vec3::new(c.x, c.y, bb.min.z) } else { c }
            }
        }
    }

    /// Short label used in diagnostics and glTF extras.
    pub fn label(&self) -> String {
        match *self {
            Pivot::Origin => "origin".into(),
            Pivot::Center => "center".into(),
            Pivot::Base => "base".into(),
            Pivot::Point(p) => format!("({}, {}, {})", p[0], p[1], p[2]),
        }
    }
}

impl Material {
    /// True when the material uses alpha blending (`color[3] < 1.0`).
    #[inline]
    pub fn is_alpha_blended(&self) -> bool {
        self.color[3] < 1.0 - 1e-4
    }

    /// True when any emissive channel is non-zero with positive strength.
    #[inline]
    pub fn has_emissive(&self) -> bool {
        self.emissive_strength > 1e-4
            && (self.emissive[0] > 1e-6 || self.emissive[1] > 1e-6 || self.emissive[2] > 1e-6)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Face {
    pub verts: SmallVec<[usize; 4]>,
    pub lineage: LineageId,
    pub tags: SmallVec<[String; 2]>,
    pub op_id: u32,
    #[serde(default)]
    pub mat_id: u16,
    #[serde(default)]
    pub uvs: Vec<[f32; 2]>,
    #[serde(default)]
    pub colors: Vec<[f32; 4]>,
    /// Per-corner split normals aligned with `verts` when non-empty
    /// (audit F6: persistent corner domain, like Blender loop normals);
    /// empty means shading normals are derived from geometry.
    #[serde(default)]
    pub corner_normals: Vec<Vec3>,
    #[serde(default)]
    pub surface: Option<SurfaceRef>,
    /// Persistent sculpt face-set id (Blender `.sculpt_face_set` int
    /// attribute; audit D5). 0 = unassigned (derived from connectivity
    /// by `face_set_ids`); brush-assigned sets are >= 1.
    #[serde(default)]
    pub face_set: u32,
}

impl Face {
    pub fn new(verts: impl Into<SmallVec<[usize; 4]>>, lineage: LineageId, op_id: u32) -> Self {
        Self {
            verts: verts.into(),
            lineage,
            tags: SmallVec::new(),
            op_id,
            mat_id: 0,
            uvs: Vec::new(),
            colors: Vec::new(),
            corner_normals: Vec::new(),
            surface: None,
            face_set: 0,
        }
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        let t = tag.into();
        if !self.tags.iter().any(|x| x == &t) {
            self.tags.push(t);
        }
        self
    }

    pub fn add_tag(&mut self, tag: impl Into<String>) {
        let t = tag.into();
        if !self.tags.iter().any(|x| x == &t) {
            self.tags.push(t);
        }
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }
}

/// Canonical undirected edge key (min_v, max_v).
#[inline]
pub fn edge_key(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

/// Adjacency index computed on demand for O(1) topological queries.
#[derive(Debug, Clone)]
pub struct EdgeAdjacency {
    /// Undirected edge -> list of incident face indices.
    pub edge_faces: HashMap<(usize, usize), SmallVec<[usize; 2]>>,
    /// Directed half-edge (u, v) -> count of faces using it in that direction.
    pub directed_counts: HashMap<(usize, usize), usize>,
}

/// Per-vertex skin data (Blender Skin modifier `skin_vertices`, GEO-07):
/// radius pair (root -> tip) and root flag. `PolyMesh::skin_vertices` is
/// aligned with `verts` when non-empty; empty means no skin layer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SkinVertex {
    #[serde(default = "default_skin_radius_pair")]
    pub radius: [f32; 2],
    #[serde(default)]
    pub root: bool,
}

fn default_skin_radius_pair() -> [f32; 2] {
    [0.3, 0.3]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolyMesh {
    pub verts: Vec<Vec3>,
    pub faces: Vec<Face>,
    #[serde(default)]
    pub materials: Vec<Material>,
    #[serde(default)]
    pub smooth_angle_deg: Option<f64>,
    #[serde(default)]
    pub weighted_normals: bool,
    /// Per-part export pivot; `None` falls back to the scene's export default.
    #[serde(default)]
    pub pivot: Option<Pivot>,
    /// Geometry name attribute (audit F40, GeoNodes Set Geometry Name).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub surfaces: Vec<AnalyticSurface>,
    /// K-MAT4 named multi-UV layers: layer name -> per-face per-corner UVs.
    /// `Face::uvs` remains the active-layer alias for backward compatibility.
    #[serde(default)]
    pub uv_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 2]>>>,
    /// K-MAT4 active UV layer name (`None` = legacy unnamed active `Face::uvs`).
    #[serde(default)]
    pub active_uv_layer: Option<String>,
    /// Multi-layer per-corner RGBA colors aligned with `faces` (`F22`: Blender Color attributes).
    /// `Face::colors` remains the active-layer alias for backward compatibility.
    #[serde(default)]
    pub color_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 4]>>>,
    /// Active color layer name (`None` = legacy unnamed active `Face::colors`).
    #[serde(default)]
    pub active_color_layer: Option<String>,
    /// Per-edge semi-sharp Catmull-Clark crease weights (`0.0..=1.0`, canonical `(min_v, max_v)` key).
    #[serde(default)]
    pub edge_creases: BTreeMap<(usize, usize), f32>,
    /// Persistent sharp-edge flags (canonical (min_v, max_v) keys;
    /// audit E16, Blender edge sharp). Corner normals never smooth
    /// across these edges. Empty = legacy smooth-angle behavior only.
    #[serde(default)]
    pub sharp_edges: BTreeSet<(usize, usize)>,
    /// Undirected bare wireframe edges not covered by any face (audit A7/F35:
    /// `extrude_verts`, `MeshLine`, `MeshCircle`, wire edges).
    #[serde(default)]
    pub loose_edges: BTreeSet<(usize, usize)>,
    /// Per-vertex semi-sharp Catmull-Clark crease weights (`0.0..=1.0`, Blender `crease_vert`, C3).
    #[serde(default)]
    pub vertex_creases: BTreeMap<usize, f32>,
    /// Persistent flat-shaded face indices (Blender `sharp_face` attribute, audit E16).
    #[serde(default)]
    pub sharp_faces: BTreeSet<usize>,
    /// Persistent per-vertex sculpt mask aligned with `verts` (`0.0..=1.0`, audit D4).
    #[serde(default)]
    pub sculpt_mask: Vec<f32>,
    /// Persistent UV seam edge flags (canonical `(min_v, max_v)` keys, Blender `uv_seam`, A10/E14).
    #[serde(default)]
    pub uv_seams: BTreeSet<(usize, usize)>,
    /// Persistent named attributes attached to this mesh (F21/GeoNodes).
    #[serde(default)]
    pub named_attributes: crate::core::model::attributes::GeometryAttributes,
    /// Per-vertex skin layer aligned with `verts` when non-empty (GEO-07).
    #[serde(default)]
    pub skin_vertices: Vec<SkinVertex>,
    /// Imported per-vertex normals aligned with `verts` when non-empty
    /// (GEO-03: OBJ `vn`, FBX LayerElementNormal, USD `primvars:normals`,
    /// Alembic `N`). Shading currently derives normals from geometry and
    /// smooth angle; this preserves importer fidelity for export/roundtrip.
    #[serde(default)]
    pub vertex_normals: Vec<Vec3>,
    next_lineage: LineageId,
}

impl Default for PolyMesh {
    fn default() -> Self {
        Self::new()
    }
}

/// Default auto-smooth dihedral threshold in degrees (keeps 45°/60°/90° hard edges crisp
/// while smoothly shading curved primitives, multi-segment bevels, and organic surfaces).
pub const DEFAULT_SMOOTH_ANGLE_DEG: f64 = 35.0;

/// Weighted-normal aggregation mode (Blender `MOD_WEIGHTEDNORMAL_MODE_*`):
/// which per-face/per-corner value drives the exponential weight groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WeightedNormalMode {
    /// Weight by face area.
    Face,
    /// Weight by (π − corner angle).
    Angle,
    /// Weight by face area × (π − corner angle) (default; matches the
    /// long-standing `weighted_normals` area×angle shading).
    #[default]
    FaceAngle,
}

impl PolyMesh {
    pub fn new() -> Self {
        Self {
            verts: Vec::new(),
            faces: Vec::new(),
            materials: Vec::new(),
            smooth_angle_deg: Some(DEFAULT_SMOOTH_ANGLE_DEG),
            weighted_normals: true,
            pivot: None,
            name: None,
            surfaces: Vec::new(),
            uv_layers: std::collections::BTreeMap::new(),
            active_uv_layer: None,
            color_layers: std::collections::BTreeMap::new(),
            active_color_layer: None,
            edge_creases: BTreeMap::new(),
            sharp_edges: BTreeSet::new(),
            loose_edges: BTreeSet::new(),
            vertex_creases: BTreeMap::new(),
            sharp_faces: BTreeSet::new(),
            sculpt_mask: Vec::new(),
            uv_seams: BTreeSet::new(),
            named_attributes: crate::core::model::attributes::GeometryAttributes::new(),
            skin_vertices: Vec::new(),
            vertex_normals: Vec::new(),
            next_lineage: 1,
        }
    }

    /// Assign a semi-sharp Catmull-Clark crease weight (`0.0..=1.0`) to edge `(a, b)`.
    /// Weights `<= 0.0` remove the crease entry.
    pub fn set_edge_crease(&mut self, a: usize, b: usize, weight: f32) {
        if a == b || !weight.is_finite() {
            return;
        }
        let key = edge_key(a, b);
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-6 {
            self.edge_creases.remove(&key);
        } else {
            self.edge_creases.insert(key, w);
        }
    }

    /// Read the semi-sharp Catmull-Clark crease weight (`0.0..=1.0`) for edge `(a, b)`.
    #[inline]
    pub fn edge_crease(&self, a: usize, b: usize) -> f32 {
        self.edge_creases.get(&edge_key(a, b)).copied().unwrap_or(0.0)
    }

    /// Mark edges as sharp (audit E16): corner normals never smooth
    /// across a sharp edge. Keys are stored canonical (min, max);
    /// out-of-range or degenerate pairs are skipped.
    pub fn mark_sharp_edges(&mut self, edges: &[(usize, usize)]) {
        for &(a, b) in edges {
            if a != b && a < self.verts.len() && b < self.verts.len() {
                self.sharp_edges.insert(edge_key(a, b));
            }
        }
    }

    /// Whether edge (a, b) is marked sharp (audit E16).
    #[inline]
    pub fn is_sharp_edge(&self, a: usize, b: usize) -> bool {
        self.sharp_edges.contains(&edge_key(a, b))
    }

    /// Insert an undirected bare wireframe edge `(a, b)` into `loose_edges`.
    pub fn add_loose_edge(&mut self, a: usize, b: usize) {
        if a != b && a < self.verts.len() && b < self.verts.len() {
            self.loose_edges.insert(edge_key(a, b));
        }
    }

    /// Assign a semi-sharp Catmull-Clark vertex crease weight (`0.0..=1.0`).
    /// Weights `<= 0.0` remove the crease entry.
    pub fn set_vertex_crease(&mut self, vi: usize, weight: f32) {
        if vi >= self.verts.len() || !weight.is_finite() {
            return;
        }
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-6 {
            self.vertex_creases.remove(&vi);
        } else {
            self.vertex_creases.insert(vi, w);
        }
    }

    /// Read the semi-sharp vertex crease weight (`0.0..=1.0`) for vertex `vi`.
    #[inline]
    pub fn vertex_crease(&self, vi: usize) -> f32 {
        self.vertex_creases.get(&vi).copied().unwrap_or(0.0)
    }

    /// Mark faces as flat-shaded / sharp (`sharp_faces`, Blender `sharp_face`, E16).
    pub fn mark_sharp_faces(&mut self, faces: &[usize]) {
        for &fi in faces {
            if fi < self.faces.len() {
                self.sharp_faces.insert(fi);
            }
        }
    }

    /// Whether face `fi` is sharp/flat-shaded via `sharp_faces` or legacy `flat_shaded` tag.
    #[inline]
    pub fn is_face_sharp(&self, fi: usize) -> bool {
        self.sharp_faces.contains(&fi)
            || self.faces.get(fi).map_or(false, |f| f.has_tag("flat_shaded"))
    }

    /// Mark edges as UV seams (`uv_seams`, canonical `(min_v, max_v)` keys).
    pub fn mark_uv_seams(&mut self, edges: &[(usize, usize)]) {
        for &(a, b) in edges {
            if a != b && a < self.verts.len() && b < self.verts.len() {
                self.uv_seams.insert(edge_key(a, b));
            }
        }
    }

    /// Whether edge `(a, b)` is marked as a UV seam.
    #[inline]
    pub fn is_uv_seam(&self, a: usize, b: usize) -> bool {
        self.uv_seams.contains(&edge_key(a, b))
    }

    /// Set the persistent sculpt mask on vertex `vi` (lazily allocating `sculpt_mask`).
    pub fn set_sculpt_mask(&mut self, vi: usize, value: f32) {
        if vi >= self.verts.len() || !value.is_finite() {
            return;
        }
        if self.sculpt_mask.len() != self.verts.len() {
            self.sculpt_mask.resize(self.verts.len(), 0.0);
        }
        self.sculpt_mask[vi] = value.clamp(0.0, 1.0);
    }

    /// Validates and sets/replaces a named attribute directly on this mesh.
    pub fn set_named_attribute(
        &mut self,
        attribute: crate::core::model::attributes::NamedAttribute,
    ) -> Result<(), String> {
        if attribute.name.trim().is_empty() {
            return Err("[CHECK] Attribute name must not be empty".into());
        }
        attribute.validate_on_mesh(self, 0)?;
        self.named_attributes
            .attributes
            .insert(attribute.name.clone(), attribute);
        Ok(())
    }

    /// Read persistent sculpt mask value at vertex `vi` (`0.0` when absent).
    #[inline]
    pub fn sculpt_mask_value(&self, vi: usize) -> f32 {
        self.sculpt_mask.get(vi).copied().unwrap_or(0.0)
    }

    /// Append an exact [`AnalyticSurface`] entry to this mesh's surface table and return its ID.
    #[inline]
    pub fn add_surface(&mut self, surf: AnalyticSurface) -> u32 {
        let id = self.surfaces.len() as u32;
        self.surfaces.push(surf);
        id
    }

    /// Clear all analytic surface metadata (e.g. after nonlinear deformation or remeshing).
    pub fn clear_surfaces(&mut self) {
        self.surfaces.clear();
        for f in &mut self.faces {
            f.surface = None;
        }
    }

    /// Stored per-corner split normals for face `fi` (audit F6),
    /// normalized, when the face carries a complete finite set.
    fn stored_corner_normals(&self, fi: usize) -> Option<Vec<Vec3>> {
        let f = &self.faces[fi];
        if !f.corner_normals.is_empty()
            && f.corner_normals.len() == f.verts.len()
            && f.corner_normals
                .iter()
                .all(|n| n.is_finite() && n.len_sq() > 1e-18)
        {
            Some(f.corner_normals.iter().map(|n| n.normalized()).collect())
        } else {
            None
        }
    }

    /// Compute per-face-corner shading normals respecting `smooth_angle_deg` and `weighted_normals`.
    /// Faces carrying stored split normals (audit F6) keep them verbatim
    /// (normalized); other faces derive normals from geometry. When
    /// `smooth_angle_deg` is `None`, returns flat face normals with guaranteed unit-length
    /// fallback from incident non-degenerate faces on collinear/micro-sliver faces.
    pub fn compute_corner_normals(&self) -> Vec<Vec<Vec3>> {
        let nf = self.faces.len();
        let face_n: Vec<Vec3> = (0..nf).map(|fi| self.face_normal(fi)).collect();
        let any_degen = face_n.iter().any(|n| n.len_sq() <= 1e-18);

        if self.smooth_angle_deg.is_none() && !any_degen {
            return (0..nf)
                .map(|fi| {
                    self.stored_corner_normals(fi)
                        .unwrap_or_else(|| vec![face_n[fi]; self.faces[fi].verts.len()])
                })
                .collect();
        }

        let cos_thresh = self
            .smooth_angle_deg
            .map(|deg| deg.clamp(0.0, 180.0).to_radians().cos());
        let face_area: Vec<f64> = if self.weighted_normals || any_degen {
            (0..nf).map(|fi| self.face_area(fi).max(1e-12)).collect()
        } else {
            vec![1.0; nf]
        };

        let mut v_faces: Vec<Vec<(usize, usize)>> = vec![Vec::new(); self.verts.len()];
        for (fi, f) in self.faces.iter().enumerate() {
            for (ci, &vi) in f.verts.iter().enumerate() {
                if vi < v_faces.len() {
                    v_faces[vi].push((fi, ci));
                }
            }
        }

        let incident_fallback = |vi: usize| -> Vec3 {
            let mut acc = Vec3::ZERO;
            if vi < v_faces.len() {
                for &(nfi, _) in &v_faces[vi] {
                    let fn1 = face_n[nfi];
                    if fn1.len_sq() > 1e-18 {
                        acc += fn1 * face_area[nfi];
                    }
                }
            }
            acc
        };

        let mut out = Vec::with_capacity(nf);
        for (fi, f) in self.faces.iter().enumerate() {
            let fn0 = face_n[fi];
            let fn0_valid = fn0.len_sq() > 1e-18;
            // Faces tagged `flat_shaded` (e.g. hardened bevel strips,
            // Blender `harden_normals`) keep their exact face normal at
            // every corner regardless of the smooth angle.
            if fn0_valid && self.is_face_sharp(fi) {
                out.push(vec![fn0.normalized(); f.verts.len()]);
                continue;
            }
            let mut cn = Vec::with_capacity(f.verts.len());
            for &vi in &f.verts {
                let mut acc = Vec3::ZERO;
                if let Some(ct) = cos_thresh {
                    if fn0_valid && vi < v_faces.len() {
                        for &(nfi, nci) in &v_faces[vi] {
                            // Audit E16: sharp faces never contribute to neighbor
                            // smoothing, and sharp edges split smoothing across them.
                            if nfi != fi && self.is_face_sharp(nfi) {
                                continue;
                            }
                            if !self.sharp_edges.is_empty()
                                && nfi != fi
                                && self.faces[nfi].verts.iter().any(|&w| {
                                    w != vi
                                        && self.faces[fi].verts.contains(&w)
                                        && self.sharp_edges.contains(&edge_key(vi, w))
                                })
                            {
                                continue;
                            }
                            let fn1 = face_n[nfi];
                            if fn1.len_sq() > 1e-18 && fn0.dot(fn1) >= ct - 1e-6 {
                                let mut w = if self.weighted_normals { face_area[nfi] } else { 1.0 };
                                // Multiply by corner opening angle at vertex vi for exact angle+area weighting
                                let nf_verts = &self.faces[nfi].verts;
                                let k = nf_verts.len();
                                if k >= 3 {
                                    let p = self.verts[nf_verts[nci]];
                                    let prev = self.verts[nf_verts[(nci + k - 1) % k]];
                                    let next = self.verts[nf_verts[(nci + 1) % k]];
                                    let e1 = (prev - p).normalized();
                                    let e2 = (next - p).normalized();
                                    let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
                                    w *= ang;
                                }
                                acc += fn1 * w;
                            }
                        }
                    }
                } else if fn0_valid {
                    acc = fn0;
                }

                let n = if acc.len_sq() > 1e-18 {
                    acc.normalized()
                } else if fn0_valid {
                    fn0.normalized()
                } else {
                    // Degenerate/collinear sliver face: inherit unit normal from incident valid faces
                    let fb = incident_fallback(vi);
                    if fb.len_sq() > 1e-18 {
                        fb.normalized()
                    } else {
                        let mut face_fb = Vec3::ZERO;
                        for &ovi in &f.verts {
                            face_fb += incident_fallback(ovi);
                        }
                        if face_fb.len_sq() > 1e-18 {
                            face_fb.normalized()
                        } else {
                            Vec3::Z
                        }
                    }
                };
                cn.push(n);
            }
            out.push(cn);
        }
        // Audit F6: stored split normals override derived ones per face.
        for fi in 0..nf {
            if let Some(sn) = self.stored_corner_normals(fi) {
                out[fi] = sn;
            }
        }
        out
    }

    /// Blender WeightedNormal aggregation (audit E17): items sorted by
    /// descending mode value; per-vertex accumulator whose contribution
    /// is divided by `weight^loops`, where `loops` increments whenever
    /// the value changes by more than `thresh` (Blender
    /// `aggregate_item_normal`). Returns flat per-corner normals
    /// (faces × corners, broadcast from per-vertex accumulators).
    pub fn compute_weighted_corner_normals(
        &self,
        mode: WeightedNormalMode,
        weight: f64,
        thresh: f64,
    ) -> Vec<Vec3> {
        self.compute_weighted_corner_normals_ex(mode, weight, thresh, false, None, false)
    }

    /// WeightedNormal with Blender keep_sharp / vertex-group options
    /// (audit E17 residual): keep_sharp accumulates per corner-normal
    /// space, splitting at sharp edges (dihedral beyond
    /// smooth_angle_deg, the sharp_edges equivalent here) and
    /// flat_shaded faces; vertex_weights gates verts in/out of the
    /// group (inverted when invert_vertex_group). Zero accumulators
    /// fall back to compute_corner_normals (Blender keeps existing
    /// loop normals for untouched items).
    pub fn compute_weighted_corner_normals_ex(
        &self,
        mode: WeightedNormalMode,
        weight: f64,
        thresh: f64,
        keep_sharp: bool,
        vertex_weights: Option<&[f64]>,
        invert_vertex_group: bool,
    ) -> Vec<Vec3> {
        let nf = self.faces.len();
        let face_n: Vec<Vec3> = (0..nf).map(|fi| self.face_normal(fi)).collect();
        let corner_angle = |fi: usize, ci: usize| -> f64 {
            let f = &self.faces[fi];
            let k = f.verts.len();
            if k < 3 {
                return 0.0;
            }
            let p = self.verts[f.verts[ci]];
            let prev = self.verts[f.verts[(ci + k - 1) % k]];
            let next = self.verts[f.verts[(ci + 1) % k]];
            let e1 = prev - p;
            let e2 = next - p;
            if e1.len_sq() < 1e-24 || e2.len_sq() < 1e-24 {
                return 0.0;
            }
            let d = e1.normalized().dot(e2.normalized()).clamp(-1.0, 1.0);
            std::f64::consts::PI - d.acos()
        };
        // (value, face, corner, vert)
        let mut items: Vec<(f64, usize, usize, usize)> = Vec::new();
        match mode {
            WeightedNormalMode::Face => {
                for fi in 0..nf {
                    let area = self.face_area(fi);
                    let v = if area.is_finite() { area } else { 0.0 };
                    for (ci, &vi) in self.faces[fi].verts.iter().enumerate() {
                        items.push((v, fi, ci, vi));
                    }
                }
            }
            WeightedNormalMode::Angle | WeightedNormalMode::FaceAngle => {
                for fi in 0..nf {
                    let area = self.face_area(fi);
                    for ci in 0..self.faces[fi].verts.len() {
                        let mut v = corner_angle(fi, ci);
                        if mode == WeightedNormalMode::FaceAngle {
                            v *= area;
                        }
                        if !v.is_finite() {
                            v = 0.0;
                        }
                        items.push((v, fi, ci, self.faces[fi].verts[ci]));
                    }
                }
            }
        }
        items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let eff_weight = if weight.is_finite() && weight > 0.0 { weight } else { 1.0 };
        let thr = if thresh.is_finite() && thresh >= 0.0 { thresh } else { 0.01 };
        // Corner-normal spaces for keep_sharp (audit E17): corners union
        // across smooth edges only; sharp dihedrals and flat_shaded faces
        // split spaces (the sharp_edges/sharp_faces equivalent here).
        let total_corners: usize = self.faces.iter().map(|f| f.verts.len()).sum();
        let mut face_start: Vec<usize> = Vec::with_capacity(nf + 1);
        {
            let mut acc_brk = 0usize;
            for f in &self.faces {
                face_start.push(acc_brk);
                acc_brk += f.verts.len();
            }
            face_start.push(acc_brk);
        }
        let corner_space: Vec<usize> = if keep_sharp {
            fn find(parent: &mut [usize], mut x: usize) -> usize {
                while parent[x] != x {
                    parent[x] = parent[parent[x]];
                    x = parent[x];
                }
                x
            }
            let mut parent: Vec<usize> = (0..total_corners).collect();
            let mut edge_inc: std::collections::HashMap<
                (usize, usize),
                Vec<(usize, usize, usize)>,
            > = std::collections::HashMap::new();
            for (fi, f) in self.faces.iter().enumerate() {
                let k = f.verts.len();
                for ci in 0..k {
                    let a = f.verts[ci];
                    let b = f.verts[(ci + 1) % k];
                    if a == b {
                        continue;
                    }
                    let (lo, hi, ci_lo, ci_hi) = if a < b {
                        (a, b, ci, (ci + 1) % k)
                    } else {
                        (b, a, (ci + 1) % k, ci)
                    };
                    edge_inc.entry((lo, hi)).or_default().push((fi, ci_lo, ci_hi));
                }
            }
            let cos_thresh = self
                .smooth_angle_deg
                .map(|deg| deg.clamp(0.0, 180.0).to_radians().cos());
            for inc in edge_inc.values() {
                if inc.len() != 2 {
                    continue;
                }
                let (f1, c1lo, c1hi) = inc[0];
                let (f2, c2lo, c2hi) = inc[1];
                if self.is_face_sharp(f1) || self.is_face_sharp(f2) {
                    continue;
                }
                let e_lo = self.faces[f1].verts[c1lo];
                let e_hi = self.faces[f1].verts[c1hi];
                if self.is_sharp_edge(e_lo, e_hi) {
                    continue;
                }
                let smooth = match cos_thresh {
                    Some(ct) => face_n[f1].dot(face_n[f2]) >= ct - 1e-6,
                    None => true,
                };
                if !smooth {
                    continue;
                }
                for (ca, cb) in [(c1lo, c2lo), (c1hi, c2hi)] {
                    let ra = find(&mut parent, face_start[f1] + ca);
                    let rb = find(&mut parent, face_start[f2] + cb);
                    if ra != rb {
                        parent[ra] = rb;
                    }
                }
            }
            for (fi, f) in self.faces.iter().enumerate() {
                for i in 0..f.verts.len() {
                    for j in (i + 1)..f.verts.len() {
                        if f.verts[i] == f.verts[j] {
                            let ra = find(&mut parent, face_start[fi] + i);
                            let rb = find(&mut parent, face_start[fi] + j);
                            if ra != rb {
                                parent[ra] = rb;
                            }
                        }
                    }
                }
            }
            let mut root_to_space: std::collections::HashMap<usize, usize> =
                std::collections::HashMap::new();
            (0..total_corners)
                .map(|idx| {
                    let r = find(&mut parent, idx);
                    let next = root_to_space.len();
                    *root_to_space.entry(r).or_insert(next)
                })
                .collect()
        } else {
            Vec::new()
        };
        let n_keys = if keep_sharp {
            corner_space.iter().max().map(|m| m + 1).unwrap_or(0)
        } else {
            self.verts.len()
        };
        #[derive(Clone, Copy)]
        struct Acc {
            curr_val: f64,
            loops: i32,
            n: Vec3,
        }
        let mut states: Vec<Acc> = (0..n_keys)
            .map(|_| Acc { curr_val: 0.0, loops: 0, n: Vec3::ZERO })
            .collect();
        for (val, fi, ci, vi) in items {
            if let Some(w) = vertex_weights {
                if w.len() == self.verts.len() {
                    let in_group = w[vi] > 0.0;
                    if in_group == invert_vertex_group {
                        continue;
                    }
                }
            }
            let key = if keep_sharp {
                corner_space[face_start[fi] + ci]
            } else {
                vi
            };
            if key >= states.len() {
                continue;
            }
            let st = &mut states[key];
            if st.curr_val == 0.0 {
                st.curr_val = val;
            }
            if (st.curr_val - val).abs() > thr {
                st.loops += 1;
                st.curr_val = val;
            }
            let div = eff_weight.powi(st.loops);
            st.n += face_n[fi] * (val / div);
        }
        let mut out: Vec<Vec3> = Vec::with_capacity(total_corners);
        let mut derived: Option<Vec<Vec<Vec3>>> = None;
        for (fi, f) in self.faces.iter().enumerate() {
            for (ci, &vi) in f.verts.iter().enumerate() {
                let key = if keep_sharp {
                    corner_space[face_start[fi] + ci]
                } else {
                    vi
                };
                let acc_n = states.get(key).map(|s| s.n).unwrap_or(Vec3::ZERO);
                if acc_n.len_sq() > 1e-18 {
                    out.push(acc_n.normalized());
                } else {
                    if derived.is_none() {
                        derived = Some(self.compute_corner_normals());
                    }
                    out.push(derived.as_ref().unwrap()[fi][ci]);
                }
            }
        }
        out
    }

    /// Triangulate face `fi` returning local corner index triples `[ci0, ci1, ci2]` into `faces[fi].verts`.
    pub fn triangulate_face_corners(&self, fi: usize) -> Vec<[usize; 3]> {
        let f = &self.faces[fi];
        let n = f.verts.len();
        if n < 3 {
            return Vec::new();
        }
        if n == 3 {
            return vec![[0, 1, 2]];
        }
        let mut idx_map: HashMap<usize, usize> = HashMap::with_capacity(n);
        for (ci, &vi) in f.verts.iter().enumerate() {
            idx_map.entry(vi).or_insert(ci);
        }
        self.triangulate_face(fi)
            .into_iter()
            .filter_map(|[a, b, c]| {
                Some([*idx_map.get(&a)?, *idx_map.get(&b)?, *idx_map.get(&c)?])
            })
            .collect()
    }

    /// Register a PBR material on this mesh (deduplicating by name/params) and return its material slot index.
    pub fn add_material(&mut self, mat: Material) -> u16 {
        if let Some(pos) = self.materials.iter().position(|m| m == &mat) {
            return pos as u16;
        }
        let idx = self.materials.len() as u16;
        self.materials.push(mat);
        idx
    }

    /// Assign a PBR material to faces matching `selector`.
    pub fn assign_material_selector(
        &mut self,
        mat: Material,
        selector: &crate::selector::FaceSelector,
    ) {
        let is_all = matches!(selector, crate::selector::FaceSelector::All);
        if !is_all && self.materials.is_empty() {
            self.materials.push(Material::default());
        }
        let selected = selector.select(self);
        let id = self.add_material(mat);
        for fi in selected {
            self.faces[fi].mat_id = id;
        }
    }

    /// Assign a PBR material to all faces, or only faces matching `tag_filter`
    /// (parsed as a [`crate::selector::FaceSelector`] so semantic selectors like `"sides"`,
    /// `"all"`, `"top"`, `"z>0"`, as well as arbitrary face tags, all work uniformly).
    pub fn assign_material(&mut self, mat: Material, tag_filter: Option<&str>) {
        if let Some(filter) = tag_filter {
            if let Ok(sel) = crate::selector::FaceSelector::parse_simple(filter) {
                self.assign_material_selector(mat, &sel);
                return;
            }
        }
        // Ensure slot 0 exists if we're assigning a subset of faces so untagged faces keep default
        if tag_filter.is_some() && self.materials.is_empty() {
            self.materials.push(Material::default());
        }
        let id = self.add_material(mat);
        for f in &mut self.faces {
            if tag_filter.is_none_or(|t| f.has_tag(t)) {
                f.mat_id = id;
            }
        }
    }

    pub fn alloc_lineage(&mut self) -> LineageId {
        let id = self.next_lineage;
        self.next_lineage += 1;
        id
    }

    pub fn add_vert(&mut self, p: Vec3) -> usize {
        let idx = self.verts.len();
        self.verts.push(p);
        idx
    }

    pub fn add_face(&mut self, verts: impl Into<SmallVec<[usize; 4]>>, op_id: u32, tag: Option<&str>) -> usize {
        let lid = self.alloc_lineage();
        let mut f = Face::new(verts, lid, op_id);
        if let Some(t) = tag {
            f.add_tag(t);
        }
        let idx = self.faces.len();
        self.faces.push(f);
        idx
    }

    pub fn add_face_with_tags(
        &mut self,
        verts: impl Into<SmallVec<[usize; 4]>>,
        op_id: u32,
        lineage: Option<LineageId>,
        tags: &[String],
    ) -> usize {
        let lid = lineage.unwrap_or_else(|| self.alloc_lineage());
        let mut f = Face::new(verts, lid, op_id);
        for t in tags {
            f.add_tag(t.clone());
        }
        let idx = self.faces.len();
        self.faces.push(f);
        idx
    }

    pub fn tag_all_faces(&mut self, tag: &str) {
        for f in &mut self.faces {
            f.add_tag(tag);
        }
    }

    pub fn aabb(&self) -> Aabb {
        let mut bb = Aabb::empty();
        for &v in &self.verts {
            bb.include(v);
        }
        bb
    }

    /// Origin-shifted Newell's method for translation-invariant, robust polygon normal.
    pub fn face_normal(&self, fi: usize) -> Vec3 {
        let fv = &self.faces[fi].verts;
        let n = fv.len();
        if n < 3 {
            return Vec3::ZERO;
        }
        let origin = self.verts[fv[0]];
        if n == 3 {
            let e1 = self.verts[fv[1]] - origin;
            let e2 = self.verts[fv[2]] - origin;
            return e1.cross(e2).normalized();
        }
        let mut norm = Vec3::ZERO;
        for i in 0..n {
            let a = self.verts[fv[i]] - origin;
            let b = self.verts[fv[(i + 1) % n]] - origin;
            norm.x += (a.y - b.y) * (a.z + b.z);
            norm.y += (a.z - b.z) * (a.x + b.x);
            norm.z += (a.x - b.x) * (a.y + b.y);
        }
        norm.normalized()
    }

    pub fn face_area(&self, fi: usize) -> f64 {
        let fv = &self.faces[fi].verts;
        if fv.len() < 3 {
            return 0.0;
        }
        let mut area_vec = Vec3::ZERO;
        let v0 = self.verts[fv[0]];
        for i in 1..(fv.len() - 1) {
            let e1 = self.verts[fv[i]] - v0;
            let e2 = self.verts[fv[i + 1]] - v0;
            area_vec += e1.cross(e2);
        }
        0.5 * area_vec.len()
    }

    pub fn face_centroid(&self, fi: usize) -> Vec3 {
        let fv = &self.faces[fi].verts;
        if fv.is_empty() {
            return Vec3::ZERO;
        }
        let mut sum = Vec3::ZERO;
        for &vi in fv {
            sum += self.verts[vi];
        }
        sum / (fv.len() as f64)
    }

    pub fn build_adjacency(&self) -> EdgeAdjacency {
        let mut edge_faces: HashMap<(usize, usize), SmallVec<[usize; 2]>> = HashMap::new();
        let mut directed_counts: HashMap<(usize, usize), usize> = HashMap::new();
        for (fi, f) in self.faces.iter().enumerate() {
            let n = f.verts.len();
            for i in 0..n {
                let u = f.verts[i];
                let v = f.verts[(i + 1) % n];
                if u == v {
                    continue;
                }
                edge_faces.entry(edge_key(u, v)).or_default().push(fi);
                *directed_counts.entry((u, v)).or_insert(0) += 1;
            }
        }
        EdgeAdjacency {
            edge_faces,
            directed_counts,
        }
    }

    /// Dihedral angle (in radians, 0 = coplanar, pi/2 = 90deg corner) between two incident faces.
    pub fn dihedral_angle(&self, f0: usize, f1: usize) -> f64 {
        let n0 = self.face_normal(f0);
        let n1 = self.face_normal(f1);
        let d = n0.dot(n1).clamp(-1.0, 1.0);
        d.acos()
    }

    /// Triangulate a single face using fan (for convex) or ear-clipping (for concave n-gons).
    pub fn triangulate_face(&self, fi: usize) -> SmallVec<[[usize; 3]; 2]> {
        let fv = &self.faces[fi].verts;
        let n = fv.len();
        let mut out = SmallVec::new();
        if n < 3 {
            return out;
        }
        if n == 3 {
            out.push([fv[0], fv[1], fv[2]]);
            return out;
        }
        if n == 4 {
            // For concave quads, only one diagonal stays inside the face; check signed triangle
            // orientations against the Newell face normal before choosing the shorter diagonal.
            let v0 = self.verts[fv[0]];
            let v1 = self.verts[fv[1]];
            let v2 = self.verts[fv[2]];
            let v3 = self.verts[fv[3]];
            let normal = self.face_normal(fi);
            let split02_ok = (v1 - v0).cross(v2 - v0).dot(normal) >= 0.0
                && (v2 - v0).cross(v3 - v0).dot(normal) >= 0.0;
            let split13_ok = (v2 - v1).cross(v3 - v1).dot(normal) >= 0.0
                && (v3 - v1).cross(v0 - v1).dot(normal) >= 0.0;
            let use_02 = match (split02_ok, split13_ok) {
                (true, false) => true,
                (false, true) => false,
                _ => (v0 - v2).len_sq() <= (v1 - v3).len_sq(),
            };
            if use_02 {
                out.push([fv[0], fv[1], fv[2]]);
                out.push([fv[0], fv[2], fv[3]]);
            } else {
                out.push([fv[1], fv[2], fv[3]]);
                out.push([fv[1], fv[3], fv[0]]);
            }
            return out;
        }

        // General ear-clipping projected onto face normal plane
        let normal = self.face_normal(fi);
        if normal.len_sq() < 1e-18 {
            return out;
        }
        let u_axis = if normal.x.abs() < 0.9 {
            normal.cross(Vec3::X).normalized()
        } else {
            normal.cross(Vec3::Y).normalized()
        };
        let v_axis = normal.cross(u_axis).normalized();
        let origin = self.verts[fv[0]];

        let proj = |vi: usize| -> (f64, f64) {
            let d = self.verts[vi] - origin;
            (d.dot(u_axis), d.dot(v_axis))
        };

        let mut poly: Vec<usize> = fv.iter().copied().collect();
        let mut guard = poly.len() * poly.len() + 10;
        while poly.len() > 3 && guard > 0 {
            guard -= 1;
            let m = poly.len();
            let mut clipped = false;
            for i in 0..m {
                let prev = poly[(i + m - 1) % m];
                let curr = poly[i];
                let next = poly[(i + 1) % m];
                let a = proj(prev);
                let b = proj(curr);
                let c = proj(next);
                let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                if cross <= 1e-12 {
                    continue;
                }
                let mut any_inside = false;
                for &vj in &poly[..m] {
                    if vj == prev || vj == curr || vj == next {
                        continue;
                    }
                    if point_in_tri_2d(proj(vj), a, b, c) {
                        any_inside = true;
                        break;
                    }
                }
                if !any_inside {
                    out.push([prev, curr, next]);
                    poly.remove(i);
                    clipped = true;
                    break;
                }
            }
            if !clipped {
                // Fallback fan if polygon is slightly non-planar
                for i in 1..(poly.len() - 1) {
                    out.push([poly[0], poly[i], poly[i + 1]]);
                }
                poly.clear();
                break;
            }
        }
        if poly.len() == 3 {
            out.push([poly[0], poly[1], poly[2]]);
        }
        out
    }

    pub fn triangulated(&self) -> PolyMesh {
        use crate::core::model::attributes::{mesh_edge_list, AttributeDomain, NamedAttribute};
        let mut out = PolyMesh::new();
        out.verts = self.verts.clone();
        out.materials = self.materials.clone();
        out.smooth_angle_deg = self.smooth_angle_deg;
        out.weighted_normals = self.weighted_normals;
        out.pivot = self.pivot;
        out.name = self.name.clone();
        out.surfaces = self.surfaces.clone();
        out.next_lineage = self.next_lineage;
        // Audit A16/E18/F6 residual: preserve all aligned vertex, edge, seam,
        // crease, mask, face-set, sharp-face, and UV/named-attribute layers.
        out.edge_creases = self.edge_creases.clone();
        out.sharp_edges = self.sharp_edges.clone();
        out.loose_edges = self.loose_edges.clone();
        out.vertex_creases = self.vertex_creases.clone();
        out.uv_seams = self.uv_seams.clone();
        out.sculpt_mask = self.sculpt_mask.clone();
        out.skin_vertices = self.skin_vertices.clone();
        out.vertex_normals = self.vertex_normals.clone();
        out.active_uv_layer = self.active_uv_layer.clone();
        let layer_names: Vec<String> = self.uv_layers.keys().cloned().collect();
        for name in &layer_names {
            out.uv_layers.insert(name.clone(), Vec::new());
        }
        out.active_color_layer = self.active_color_layer.clone();
        let color_layer_names: Vec<String> = self.color_layers.keys().cloned().collect();
        for name in &color_layer_names {
            out.color_layers.insert(name.clone(), Vec::new());
        }
        let mut tri_to_face: Vec<usize> = Vec::with_capacity(self.faces.len() * 2);
        let mut tri_corner_map: Vec<usize> = Vec::with_capacity(self.faces.len() * 6);
        let mut src_corner_offsets: Vec<usize> = Vec::with_capacity(self.faces.len());
        let mut c_acc = 0usize;
        for f in &self.faces {
            src_corner_offsets.push(c_acc);
            c_acc += f.verts.len();
        }
        for (fi, f) in self.faces.iter().enumerate() {
            let arity = f.verts.len();
            let has_uvs = f.uvs.len() == arity;
            let has_colors = f.colors.len() == arity;
            let has_cn = f.corner_normals.len() == arity;
            let named_entries: Vec<Vec<[f32; 2]>> = layer_names
                .iter()
                .map(|name| match self.uv_layers.get(name).and_then(|l| l.get(fi)) {
                    Some(uvs) if uvs.len() == arity => uvs.clone(),
                    _ => Vec::new(),
                })
                .collect();
            let color_entries: Vec<Vec<[f32; 4]>> = color_layer_names
                .iter()
                .map(|name| match self.color_layers.get(name).and_then(|l| l.get(fi)) {
                    Some(cols) if cols.len() == arity => cols.clone(),
                    _ => Vec::new(),
                })
                .collect();
            let f_sharp = self.sharp_faces.contains(&fi);
            let f_base = src_corner_offsets[fi];
            for [ca, cb, cc] in self.triangulate_face_corners(fi) {
                let tri = [f.verts[ca], f.verts[cb], f.verts[cc]];
                let mut nf = Face::new(SmallVec::from_slice(&tri), f.lineage, f.op_id);
                nf.tags = f.tags.clone();
                nf.mat_id = f.mat_id;
                nf.face_set = f.face_set;
                if has_uvs {
                    nf.uvs = vec![f.uvs[ca], f.uvs[cb], f.uvs[cc]];
                }
                if has_colors {
                    nf.colors = vec![f.colors[ca], f.colors[cb], f.colors[cc]];
                }
                if has_cn {
                    nf.corner_normals =
                        vec![f.corner_normals[ca], f.corner_normals[cb], f.corner_normals[cc]];
                }
                nf.surface = f.surface;
                let out_fi = out.faces.len();
                out.faces.push(nf);
                if f_sharp {
                    out.sharp_faces.insert(out_fi);
                }
                tri_to_face.push(fi);
                tri_corner_map.extend_from_slice(&[f_base + ca, f_base + cb, f_base + cc]);
                for (li, name) in layer_names.iter().enumerate() {
                    let entry = if named_entries[li].is_empty() {
                        Vec::new()
                    } else {
                        vec![
                            named_entries[li][ca],
                            named_entries[li][cb],
                            named_entries[li][cc],
                        ]
                    };
                    out.uv_layers
                        .get_mut(name)
                        .expect("uv layer seeded above")
                        .push(entry);
                }
                for (li, name) in color_layer_names.iter().enumerate() {
                    let entry = if color_entries[li].is_empty() {
                        Vec::new()
                    } else {
                        vec![
                            color_entries[li][ca],
                            color_entries[li][cb],
                            color_entries[li][cc],
                        ]
                    };
                    out.color_layers
                        .get_mut(name)
                        .expect("color layer seeded above")
                        .push(entry);
                }
            }
        }
        if !self.named_attributes.is_empty() {
            let src_edge_idx: HashMap<(usize, usize), usize> = mesh_edge_list(self)
                .into_iter()
                .enumerate()
                .map(|(i, e)| (e, i))
                .collect();
            let dst_edges = mesh_edge_list(&out);
            for (name, attr) in self.named_attributes.iter() {
                let next_storage = match attr.domain {
                    AttributeDomain::Point | AttributeDomain::Instance | AttributeDomain::Curve | AttributeDomain::Layer => {
                        Some(attr.storage.clone())
                    }
                    AttributeDomain::Face => Some(attr.storage.reindex(&tri_to_face)),
                    AttributeDomain::FaceCorner => Some(attr.storage.reindex(&tri_corner_map)),
                    AttributeDomain::Edge => {
                        let edge_map: Vec<usize> = dst_edges
                            .iter()
                            .map(|e| src_edge_idx.get(e).copied().unwrap_or(0))
                            .collect();
                        Some(attr.storage.reindex(&edge_map))
                    }
                };
                if let Some(storage) = next_storage {
                    let _ = out.set_named_attribute(
                        NamedAttribute::new(name.clone(), attr.domain, storage),
                    );
                }
            }
        }
        out
    }

    pub fn translate(&mut self, delta: Vec3) {
        for v in &mut self.verts {
            *v += delta;
        }
        for s in &mut self.surfaces {
            *s = s.translated(delta);
        }
    }

    pub fn scale(&mut self, s: Vec3) {
        for v in &mut self.verts {
            v.x *= s.x;
            v.y *= s.y;
            v.z *= s.z;
        }
        if !self.surfaces.is_empty() {
            let mut valid = Vec::with_capacity(self.surfaces.len());
            for surf in &mut self.surfaces {
                if let Some(next) = surf.scaled(s) {
                    *surf = next;
                    valid.push(true);
                } else {
                    valid.push(false);
                }
            }
            if valid.iter().any(|&ok| !ok) {
                for f in &mut self.faces {
                    if let Some(sr) = f.surface {
                        if !valid.get(sr.id as usize).copied().unwrap_or(false) {
                            f.surface = None;
                        }
                    }
                }
            }
        }
        // Flip vertex winding if odd number of negative scale axes. Note: `AnalyticSurface::scaled`
        // preserves outward canonical normals across reflections, so `SurfaceRef::same_sense` stays
        // unchanged when reversing vertex order here.
        if s.x * s.y * s.z < 0.0 {
            let all: Vec<usize> = (0..self.faces.len()).collect();
            self.reverse_face_list_data(&all, false, false);
        }
    }

    fn reverse_face_list_data(
        &mut self,
        face_indices: &[usize],
        negate_corner_normals: bool,
        flip_surfaces: bool,
    ) {
        if face_indices.is_empty() {
            return;
        }
        let mut corner_offsets = Vec::with_capacity(self.faces.len());
        let mut acc = 0usize;
        for f in &self.faces {
            corner_offsets.push(acc);
            acc += f.verts.len();
        }
        for &fi in face_indices {
            let f = &mut self.faces[fi];
            f.verts.reverse();
            if f.uvs.len() == f.verts.len() {
                f.uvs.reverse();
            }
            if f.colors.len() == f.verts.len() {
                f.colors.reverse();
            }
            if f.corner_normals.len() == f.verts.len() {
                f.corner_normals.reverse();
                if negate_corner_normals {
                    for n in &mut f.corner_normals {
                        *n = -*n;
                    }
                }
            }
            if flip_surfaces {
                if let Some(sr) = f.surface {
                    f.surface = Some(sr.flipped());
                }
            }
            for layer in self.uv_layers.values_mut() {
                if let Some(fuvs) = layer.get_mut(fi) {
                    fuvs.reverse();
                }
            }
            for layer in self.color_layers.values_mut() {
                if let Some(fcols) = layer.get_mut(fi) {
                    fcols.reverse();
                }
            }
            let start = corner_offsets[fi];
            let k = f.verts.len();
            for attr in self.named_attributes.attributes.values_mut() {
                if attr.domain == crate::core::model::attributes::AttributeDomain::FaceCorner {
                    attr.storage.reverse_slice(start, k);
                }
            }
        }
    }

    pub fn rotate_deg(&mut self, rx: f64, ry: f64, rz: f64) {
        let m = Vec3::euler_xyz_deg_matrix(rx, ry, rz);
        for v in &mut self.verts {
            *v = v.mul_mat3(&m);
        }
        for s in &mut self.surfaces {
            *s = s.rotated_mat3(&m);
        }
    }

    pub fn flip_winding(&mut self) {
        let all: Vec<usize> = (0..self.faces.len()).collect();
        self.reverse_face_list_data(&all, true, true);
        for n in &mut self.vertex_normals {
            *n = -*n;
        }
    }

    pub fn signed_volume(&self) -> f64 {
        let origin = self.verts.first().copied().unwrap_or(Vec3::ZERO);
        let mut vol6 = 0.0;
        for fi in 0..self.faces.len() {
            for [a, b, c] in self.triangulate_face(fi) {
                let va = self.verts[a] - origin;
                let vb = self.verts[b] - origin;
                let vc = self.verts[c] - origin;
                vol6 += va.dot(vb.cross(vc));
            }
        }
        vol6 / 6.0
    }

    pub fn ensure_outward_winding(&mut self) -> bool {
        if self.faces.is_empty() {
            return false;
        }
        // Audit A17 residual: orient per connected component (faces
        // joined through shared edges) instead of one global volume
        // sign, which left inverted islands inverted whenever the
        // total signed volume stayed positive. Nesting parity for
        // cavity shells is not modeled (inner shells flip by their own
        // signed volume); importers keep their global closed-mesh rule.
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        let nf = self.faces.len();
        let mut parent: Vec<usize> = (0..nf).collect();
        let mut edge_faces: std::collections::HashMap<(usize, usize), Vec<usize>> =
            std::collections::HashMap::new();
        for (fi, f) in self.faces.iter().enumerate() {
            let k = f.verts.len();
            for ci in 0..k {
                let a = f.verts[ci];
                let b = f.verts[(ci + 1) % k];
                if a != b {
                    let key = if a < b { (a, b) } else { (b, a) };
                    edge_faces.entry(key).or_default().push(fi);
                }
            }
        }
        for inc in edge_faces.values() {
            for w in 1..inc.len() {
                let (ra, rb) = (find(&mut parent, inc[0]), find(&mut parent, inc[w]));
                if ra != rb {
                    parent[ra] = rb;
                }
            }
        }
        // Per-component signed volume (same fan-from-first-vertex
        // formula as signed_volume, restricted per component).
        let origin = self.verts.first().copied().unwrap_or(Vec3::ZERO);
        let mut comp_vol: std::collections::HashMap<usize, f64> =
            std::collections::HashMap::new();
        for fi in 0..nf {
            let root = find(&mut parent, fi);
            let mut v6 = 0.0;
            for [a, b, c] in self.triangulate_face(fi) {
                let va = self.verts[a] - origin;
                let vb = self.verts[b] - origin;
                let vc = self.verts[c] - origin;
                v6 += va.dot(vb.cross(vc));
            }
            *comp_vol.entry(root).or_insert(0.0) += v6 / 6.0;
        }
        let flipped_roots: std::collections::HashSet<usize> = comp_vol
            .iter()
            .filter(|(_, &v)| v < 0.0)
            .map(|(&r, _)| r)
            .collect();
        if flipped_roots.is_empty() {
            return false;
        }
        // Vertices belonging to exactly one component follow its flip;
        // verts shared between components keep their stored normal.
        let mut vert_root: Vec<Option<usize>> = vec![None; self.verts.len()];
        let mut vert_mixed: Vec<bool> = vec![false; self.verts.len()];
        for (fi, f) in self.faces.iter().enumerate() {
            let root = find(&mut parent, fi);
            for &vi in &f.verts {
                if let Some(slot) = vert_root.get_mut(vi) {
                    if slot.is_none() {
                        *slot = Some(root);
                    } else if *slot != Some(root) {
                        vert_mixed[vi] = true;
                    }
                }
            }
        }
        let flipped_face_indices: Vec<usize> = (0..nf)
            .filter(|fi| flipped_roots.contains(&find(&mut parent, *fi)))
            .collect();
        self.reverse_face_list_data(&flipped_face_indices, true, true);
        for (vi, n) in self.vertex_normals.iter_mut().enumerate() {
            if !vert_mixed[vi] {
                if let Some(Some(root)) = vert_root.get(vi) {
                    if flipped_roots.contains(root) {
                        *n = -*n;
                    }
                }
            }
        }
        true
    }

    /// Weld vertices within `tol` using a deterministic X-sorted sweep with a lazy Y/Z index,
    /// drop degenerate faces, and compact vertices.
    pub fn weld_and_clean(&mut self, tol: f64) {
        let nv = self.verts.len();
        if nv == 0 {
            return;
        }
        let pre_edges = if self
            .named_attributes
            .iter()
            .any(|(_, a)| a.domain == crate::core::model::attributes::AttributeDomain::Edge)
        {
            Some(crate::core::model::attributes::mesh_edge_list(self))
        } else {
            None
        };
        let WeldRemap {
            verts: new_verts,
            remap,
            ..
        } = weld_remap(&self.verts, tol);
        self.verts = new_verts;
        let old_face_attrs = if !self.named_attributes.is_empty() || !self.uv_layers.is_empty() || !self.color_layers.is_empty() || !self.sharp_faces.is_empty() {
            Some((
                std::mem::take(&mut self.uv_layers),
                std::mem::take(&mut self.color_layers),
                std::mem::take(&mut self.sharp_faces),
            ))
        } else {
            None
        };
        let mut clean_faces: Vec<Face> = Vec::with_capacity(self.faces.len());
        let mut kept_old_faces: Vec<usize> = Vec::with_capacity(self.faces.len());
        let mut kept_local_corners: Vec<SmallVec<[usize; 4]>> = Vec::with_capacity(self.faces.len());
        let mut kept_corner_map: Vec<usize> = Vec::new();
        let mut corner_acc = 0usize;
        for (old_fi, mut f) in self.faces.drain(..).enumerate() {
            let old_len = f.verts.len();
            let has_uvs = f.uvs.len() == old_len;
            let has_colors = f.colors.len() == old_len;
            let has_cn = f.corner_normals.len() == old_len;
            let mut dedup: SmallVec<[usize; 4]> = SmallVec::new();
            let mut dedup_corners: SmallVec<[usize; 4]> = SmallVec::new();
            for (idx, &vi) in f.verts.iter().enumerate() {
                let nvi = remap[vi];
                if dedup.last().copied() != Some(nvi) {
                    dedup.push(nvi);
                    dedup_corners.push(idx);
                }
            }
            if dedup.len() > 1 && dedup.first() == dedup.last() {
                dedup.pop();
                dedup_corners.pop();
            }
            if dedup.len() < 3 {
                corner_acc += old_len;
                continue;
            }
            f.verts = dedup;
            if has_uvs {
                f.uvs = dedup_corners.iter().map(|&c| f.uvs[c]).collect();
            }
            if has_colors {
                f.colors = dedup_corners.iter().map(|&c| f.colors[c]).collect();
            }
            if has_cn {
                f.corner_normals = dedup_corners.iter().map(|&c| f.corner_normals[c]).collect();
            }
            let v0 = self.verts[f.verts[0]];
            let mut area2 = Vec3::ZERO;
            for k in 1..(f.verts.len() - 1) {
                area2 += (self.verts[f.verts[k]] - v0).cross(self.verts[f.verts[k + 1]] - v0);
            }
            if area2.len_sq() > 1e-24 {
                clean_faces.push(f);
                kept_old_faces.push(old_fi);
                for &c in &dedup_corners {
                    kept_corner_map.push(corner_acc + c);
                }
                kept_local_corners.push(dedup_corners);
            }
            corner_acc += old_len;
        }
        self.faces = clean_faces;
        if let Some((old_uvs, old_cols, old_sharp_faces)) = old_face_attrs {
            for (new_fi, &old_fi) in kept_old_faces.iter().enumerate() {
                if old_sharp_faces.contains(&old_fi) {
                    self.sharp_faces.insert(new_fi);
                }
            }
            for (lname, old_rows) in old_uvs {
                let new_rows: Vec<Vec<[f32; 2]>> = kept_old_faces
                    .iter()
                    .enumerate()
                    .map(|(new_fi, &old_fi)| match old_rows.get(old_fi) {
                        Some(srow) if !srow.is_empty() => kept_local_corners[new_fi]
                            .iter()
                            .filter_map(|&c| srow.get(c).copied())
                            .collect(),
                        _ => Vec::new(),
                    })
                    .collect();
                self.uv_layers.insert(lname, new_rows);
            }
            for (lname, old_rows) in old_cols {
                let new_rows: Vec<Vec<[f32; 4]>> = kept_old_faces
                    .iter()
                    .enumerate()
                    .map(|(new_fi, &old_fi)| match old_rows.get(old_fi) {
                        Some(srow) if !srow.is_empty() => kept_local_corners[new_fi]
                            .iter()
                            .filter_map(|&c| srow.get(c).copied())
                            .collect(),
                        _ => Vec::new(),
                    })
                    .collect();
                self.color_layers.insert(lname, new_rows);
            }
            use crate::core::model::attributes::AttributeDomain;
            for attr in self.named_attributes.attributes.values_mut() {
                match attr.domain {
                    AttributeDomain::Face => attr.storage = attr.storage.reindex(&kept_old_faces),
                    AttributeDomain::FaceCorner => {
                        attr.storage = attr.storage.reindex(&kept_corner_map);
                    }
                    _ => {}
                }
            }
        }
        let nv = self.verts.len();
        self.remap_vertex_and_edge_layers(&remap, nv, pre_edges.as_deref());
        self.compact_unused_verts();
    }

    fn remap_edge_set(set: &BTreeSet<(usize, usize)>, remap: &[usize]) -> BTreeSet<(usize, usize)> {
        let mut out = BTreeSet::new();
        for &(a, b) in set {
            if a >= remap.len() || b >= remap.len() {
                continue;
            }
            let (na, nb) = (remap[a], remap[b]);
            if na != usize::MAX && nb != usize::MAX && na != nb {
                out.insert(edge_key(na, nb));
            }
        }
        out
    }

    fn remap_vertex_and_edge_layers(
        &mut self,
        remap: &[usize],
        new_verts_len: usize,
        old_edges: Option<&[(usize, usize)]>,
    ) {
        if self.vertex_normals.len() == remap.len() {
            let old = std::mem::take(&mut self.vertex_normals);
            let mut next = vec![Vec3::ZERO; new_verts_len];
            for (old_i, &new_i) in remap.iter().enumerate() {
                if new_i < new_verts_len {
                    next[new_i] = old[old_i];
                }
            }
            self.vertex_normals = next;
        } else {
            self.vertex_normals.clear();
        }
        if self.skin_vertices.len() == remap.len() {
            let old = std::mem::take(&mut self.skin_vertices);
            let mut next = vec![SkinVertex::default(); new_verts_len];
            for (old_i, &new_i) in remap.iter().enumerate() {
                if new_i < new_verts_len {
                    next[new_i] = old[old_i];
                }
            }
            self.skin_vertices = next;
        } else {
            self.skin_vertices.clear();
        }
        if self.sculpt_mask.len() == remap.len() {
            let old = std::mem::take(&mut self.sculpt_mask);
            let mut next = vec![0.0f32; new_verts_len];
            for (old_i, &new_i) in remap.iter().enumerate() {
                if new_i < new_verts_len {
                    next[new_i] = next[new_i].max(old[old_i]);
                }
            }
            self.sculpt_mask = next;
        } else {
            self.sculpt_mask.clear();
        }
        if !self.vertex_creases.is_empty() {
            let mut next = BTreeMap::new();
            for (&v, &w) in &self.vertex_creases {
                if let Some(&nv) = remap.get(v) {
                    if nv < new_verts_len {
                        let e = next.entry(nv).or_insert(w);
                        if w > *e {
                            *e = w;
                        }
                    }
                }
            }
            self.vertex_creases = next;
        }
        if !self.edge_creases.is_empty() {
            let mut next = BTreeMap::new();
            for (&(a, b), &w) in &self.edge_creases {
                if a >= remap.len() || b >= remap.len() {
                    continue;
                }
                let (na, nb) = (remap[a], remap[b]);
                if na != usize::MAX && nb != usize::MAX && na != nb {
                    let key = edge_key(na, nb);
                    let e = next.entry(key).or_insert(w);
                    if w > *e {
                        *e = w;
                    }
                }
            }
            self.edge_creases = next;
        }
        if !self.sharp_edges.is_empty() {
            self.sharp_edges = Self::remap_edge_set(&self.sharp_edges, remap);
        }
        if !self.uv_seams.is_empty() {
            self.uv_seams = Self::remap_edge_set(&self.uv_seams, remap);
        }
        if !self.loose_edges.is_empty() {
            self.loose_edges = Self::remap_edge_set(&self.loose_edges, remap);
        }
        if !self.named_attributes.is_empty() {
            use crate::core::model::attributes::{mesh_edge_list, AttributeDomain};
            let new_edges = if self
                .named_attributes
                .iter()
                .any(|(_, a)| a.domain == AttributeDomain::Edge)
            {
                Some(mesh_edge_list(self))
            } else {
                None
            };
            let old_edge_map: Option<HashMap<(usize, usize), usize>> = old_edges.map(|oe| {
                oe.iter()
                    .enumerate()
                    .filter_map(|(i, &(a, b))| {
                        let (na, nb) = (remap.get(a).copied()?, remap.get(b).copied()?);
                        if na != usize::MAX && nb != usize::MAX && na != nb {
                            Some((edge_key(na, nb), i))
                        } else {
                            None
                        }
                    })
                    .collect()
            });
            for attr in self.named_attributes.attributes.values_mut() {
                match attr.domain {
                    AttributeDomain::Point => {
                        attr.storage = attr.storage.remap_indices(remap, new_verts_len);
                    }
                    AttributeDomain::Edge => {
                        if let (Some(ne), Some(oem)) = (&new_edges, &old_edge_map) {
                            let idx: Vec<usize> = ne
                                .iter()
                                .map(|ek| oem.get(ek).copied().unwrap_or(0))
                                .collect();
                            attr.storage = attr.storage.reindex(&idx);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn compact_unused_verts(&mut self) {
        let pre_edges = if self
            .named_attributes
            .iter()
            .any(|(_, a)| a.domain == crate::core::model::attributes::AttributeDomain::Edge)
        {
            Some(crate::core::model::attributes::mesh_edge_list(self))
        } else {
            None
        };
        let mut used = vec![false; self.verts.len()];
        for f in &self.faces {
            for &vi in &f.verts {
                if vi < used.len() {
                    used[vi] = true;
                }
            }
        }
        for &(a, b) in &self.loose_edges {
            if a < used.len() && b < used.len() && a != b {
                used[a] = true;
                used[b] = true;
            }
        }
        let mut remap = vec![usize::MAX; self.verts.len()];
        let mut new_verts = Vec::with_capacity(self.verts.len());
        for (i, &u) in used.iter().enumerate() {
            if u {
                remap[i] = new_verts.len();
                new_verts.push(self.verts[i]);
            }
        }
        self.verts = new_verts;
        for f in &mut self.faces {
            for vi in &mut f.verts {
                *vi = remap[*vi];
            }
        }
        let nv = self.verts.len();
        self.remap_vertex_and_edge_layers(&remap, nv, pre_edges.as_deref());
    }

    /// Merge another mesh's geometry, materials, attributes, and analytic surfaces into self (disjoint append, no boolean).
    pub fn append_mesh(&mut self, other: &PolyMesh) {
        let offset = self.verts.len();
        let face_offset = self.faces.len();
        let self_edges_pre = if self
            .named_attributes
            .iter()
            .any(|(_, a)| a.domain == crate::core::model::attributes::AttributeDomain::Edge)
            || other
                .named_attributes
                .iter()
                .any(|(_, a)| a.domain == crate::core::model::attributes::AttributeDomain::Edge)
        {
            Some(crate::core::model::attributes::mesh_edge_list(self))
        } else {
            None
        };
        let self_corner_pre: usize = self.faces.iter().map(|f| f.verts.len()).sum();
        let other_corner_len: usize = other.faces.iter().map(|f| f.verts.len()).sum();

        self.verts.extend_from_slice(&other.verts);
        let new_nv = self.verts.len();
        if !self.vertex_normals.is_empty() || !other.vertex_normals.is_empty() {
            self.vertex_normals.resize(offset, Vec3::ZERO);
            if other.vertex_normals.len() == other.verts.len() {
                self.vertex_normals.extend_from_slice(&other.vertex_normals);
            } else {
                self.vertex_normals.resize(new_nv, Vec3::ZERO);
            }
        }
        if !self.skin_vertices.is_empty() || !other.skin_vertices.is_empty() {
            self.skin_vertices.resize(offset, SkinVertex::default());
            if other.skin_vertices.len() == other.verts.len() {
                self.skin_vertices.extend_from_slice(&other.skin_vertices);
            } else {
                self.skin_vertices.resize(new_nv, SkinVertex::default());
            }
        }
        if !self.sculpt_mask.is_empty() || !other.sculpt_mask.is_empty() {
            self.sculpt_mask.resize(offset, 0.0);
            if other.sculpt_mask.len() == other.verts.len() {
                self.sculpt_mask.extend_from_slice(&other.sculpt_mask);
            } else {
                self.sculpt_mask.resize(new_nv, 0.0);
            }
        }
        for (&(a, b), &w) in &other.edge_creases {
            self.set_edge_crease(a + offset, b + offset, w);
        }
        for &(a, b) in &other.sharp_edges {
            self.sharp_edges.insert(edge_key(a + offset, b + offset));
        }
        for &(a, b) in &other.uv_seams {
            self.uv_seams.insert(edge_key(a + offset, b + offset));
        }
        for &(a, b) in &other.loose_edges {
            self.loose_edges.insert(edge_key(a + offset, b + offset));
        }
        for (&v, &w) in &other.vertex_creases {
            self.set_vertex_crease(v + offset, w);
        }
        for &fi in &other.sharp_faces {
            self.sharp_faces.insert(fi + face_offset);
        }
        if self.active_uv_layer.is_none() && other.active_uv_layer.is_some() {
            self.active_uv_layer = other.active_uv_layer.clone();
        }
        if !self.uv_layers.is_empty() || !other.uv_layers.is_empty() {
            let mut all_layers: BTreeSet<String> = self.uv_layers.keys().cloned().collect();
            all_layers.extend(other.uv_layers.keys().cloned());
            for lname in all_layers {
                let dst_rows = self.uv_layers.entry(lname.clone()).or_default();
                if dst_rows.len() < face_offset {
                    dst_rows.resize_with(face_offset, Vec::new);
                }
                if let Some(orows) = other.uv_layers.get(&lname) {
                    dst_rows.extend(orows.iter().cloned());
                }
                if dst_rows.len() < face_offset + other.faces.len() {
                    dst_rows.resize_with(face_offset + other.faces.len(), Vec::new);
                }
            }
        }
        if self.active_color_layer.is_none() && other.active_color_layer.is_some() {
            self.active_color_layer = other.active_color_layer.clone();
        }
        if !self.color_layers.is_empty() || !other.color_layers.is_empty() {
            let mut all_cols: BTreeSet<String> = self.color_layers.keys().cloned().collect();
            all_cols.extend(other.color_layers.keys().cloned());
            for lname in all_cols {
                let dst_rows = self.color_layers.entry(lname.clone()).or_default();
                if dst_rows.len() < face_offset {
                    dst_rows.resize_with(face_offset, Vec::new);
                }
                if let Some(orows) = other.color_layers.get(&lname) {
                    dst_rows.extend(orows.iter().cloned());
                }
                if dst_rows.len() < face_offset + other.faces.len() {
                    dst_rows.resize_with(face_offset + other.faces.len(), Vec::new);
                }
            }
        }

        let surf_offset = self.surfaces.len() as u32;
        self.surfaces.extend_from_slice(&other.surfaces);
        let default_other_mat = if other.materials.is_empty() && !self.materials.is_empty() && !other.faces.is_empty() {
            Some(self.add_material(Material::default()))
        } else {
            None
        };
        let mat_remap: Vec<u16> = if other.materials.is_empty() {
            Vec::new()
        } else {
            if self.materials.is_empty() && !self.faces.is_empty() {
                self.materials.push(Material::default());
            }
            other.materials.iter().map(|m| self.add_material(m.clone())).collect()
        };
        for f in &other.faces {
            let mut nf = f.clone();
            for vi in &mut nf.verts {
                *vi += offset;
            }
            if !mat_remap.is_empty() {
                nf.mat_id = mat_remap.get(nf.mat_id as usize).copied().unwrap_or(0);
            } else if let Some(def_id) = default_other_mat {
                nf.mat_id = def_id;
            }
            if let Some(sr) = nf.surface {
                nf.surface = Some(SurfaceRef::new(sr.id + surf_offset, sr.same_sense));
            }
            nf.lineage = self.alloc_lineage();
            self.faces.push(nf);
        }

        if !self.named_attributes.is_empty() || !other.named_attributes.is_empty() {
            use crate::core::model::attributes::{AttributeDomain, NamedAttribute};
            let mut attr_names: BTreeSet<String> =
                self.named_attributes.names().into_iter().map(str::to_string).collect();
            for n in other.named_attributes.names() {
                attr_names.insert(n.to_string());
            }
            let _ = self_edges_pre;
            for name in attr_names {
                match (
                    self.named_attributes.get(&name).cloned(),
                    other.named_attributes.get(&name).cloned(),
                ) {
                    (Some(mut sa), Some(oa)) if sa.domain == oa.domain => {
                        if let Some(expected_self) = match sa.domain {
                            AttributeDomain::Point => Some(offset),
                            AttributeDomain::Face => Some(face_offset),
                            AttributeDomain::FaceCorner => Some(self_corner_pre),
                            AttributeDomain::Edge => self_edges_pre.as_ref().map(|e| e.len()),
                            _ => None,
                        } {
                            let cur = sa.storage.len();
                            if cur < expected_self {
                                sa.storage.push_default(expected_self - cur);
                            }
                            if sa.storage.append_from(&oa.storage).is_ok() {
                                let _ = self.set_named_attribute(sa);
                            }
                        }
                    }
                    (Some(mut sa), None) => {
                        let pad = match sa.domain {
                            AttributeDomain::Point => other.verts.len(),
                            AttributeDomain::Face => other.faces.len(),
                            AttributeDomain::FaceCorner => other_corner_len,
                            AttributeDomain::Edge => {
                                crate::core::model::attributes::mesh_edge_list(other).len()
                            }
                            _ => 0,
                        };
                        if !matches!(
                            sa.storage,
                            crate::core::model::attributes::AttributeStorage::Single(_)
                        ) {
                            sa.storage.push_default(pad);
                            let _ = self.set_named_attribute(sa);
                        }
                    }
                    (None, Some(oa)) => {
                        let pad = match oa.domain {
                            AttributeDomain::Point => offset,
                            AttributeDomain::Face => face_offset,
                            AttributeDomain::FaceCorner => self_corner_pre,
                            AttributeDomain::Edge => self_edges_pre.as_ref().map_or(0, |e| e.len()),
                            _ => 0,
                        };
                        let mut combined = oa.storage.empty_like();
                        combined.push_default(pad);
                        if combined.append_from(&oa.storage).is_ok() {
                            let _ = self.set_named_attribute(
                                NamedAttribute::new(name, oa.domain, combined),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn tag_histogram(&self) -> BTreeMap<String, usize> {
        let mut map = BTreeMap::new();
        for f in &self.faces {
            for t in &f.tags {
                *map.entry(t.clone()).or_insert(0) += 1;
            }
        }
        map
    }
}

struct WeldRemap {
    verts: Vec<Vec3>,
    remap: Vec<usize>,
    #[cfg(test)]
    index_attempts: usize,
    #[cfg(test)]
    indexed_at: Option<usize>,
}

// Long enough that ordinary sweeps never pay the index's hashing cost.
const WELD_SCAN_WINDOW: usize = 2048;

struct WeldIndex {
    h: f64,
    heads: HashMap<(i64, i64), usize>,
    prev: Vec<usize>,
    last_x: f64,
}

impl WeldIndex {
    fn new(verts: &[Vec3], tol: f64, reps: &[Vec3]) -> Option<Self> {
        let h = 4.0 * tol;
        if !tol.is_finite() || tol <= 0.0 || !(tol * tol).is_normal() || !h.is_finite() {
            return None;
        }
        // Four-tolerance cells retain rounded matches; bounded quotients limit division error to 2^-13.
        let limit = (1u64 << 40) as f64;
        if !verts.iter().all(|p| {
            let y = p.y / h;
            let z = p.z / h;
            p.is_finite() && y.is_finite() && z.is_finite() && y.abs() <= limit && z.abs() <= limit
        }) {
            return None;
        }
        let mut index = Self {
            h,
            heads: HashMap::with_capacity(reps.len()),
            prev: Vec::with_capacity(reps.len()),
            last_x: reps.last().map_or(f64::NEG_INFINITY, |p| p.x),
        };
        for (i, &p) in reps.iter().enumerate() {
            index.insert(p, i);
        }
        Some(index)
    }

    fn key(&self, p: Vec3) -> (i64, i64) {
        ((p.y / self.h).floor() as i64, (p.z / self.h).floor() as i64)
    }

    fn insert(&mut self, p: Vec3, i: usize) {
        debug_assert_eq!(self.prev.len(), i);
        let previous = self.heads.insert(self.key(p), i).unwrap_or(usize::MAX);
        self.prev.push(previous);
        self.last_x = p.x;
    }

    fn find(&self, p: Vec3, reps: &[Vec3], tol: f64, tol_sq: f64) -> Option<usize> {
        if p.x - self.last_x > tol {
            return None;
        }
        let (y, z) = self.key(p);
        let mut found: Option<usize> = None;
        for dy in -1..=1 {
            for dz in -1..=1 {
                let mut k = self
                    .heads
                    .get(&(y + dy, z + dz))
                    .copied()
                    .unwrap_or(usize::MAX);
                while k != usize::MAX {
                    let q = reps[k];
                    if p.x - q.x > tol {
                        break;
                    }
                    if (p - q).len_sq() <= tol_sq {
                        // The latest emitted representative wins, not the first bucket visited.
                        found = Some(found.map_or(k, |best| best.max(k)));
                        break;
                    }
                    k = self.prev[k];
                }
            }
        }
        found
    }
}

fn weld_remap(verts: &[Vec3], tol: f64) -> WeldRemap {
    let nv = verts.len();
    let tol_sq = tol * tol;
    // Inline `x` into sort key so 99% of sort comparisons avoid indirect `verts[idx]` cache misses.
    let mut order: Vec<(f64, u32)> = verts
        .iter()
        .enumerate()
        .map(|(i, v)| (v.x, i as u32))
        .collect();
    order.sort_unstable_by(|&(ax, ai), &(bx, bi)| {
        ax.total_cmp(&bx).then_with(|| {
            let va = verts[ai as usize];
            let vb = verts[bi as usize];
            va.y.total_cmp(&vb.y)
                .then_with(|| va.z.total_cmp(&vb.z))
                .then_with(|| ai.cmp(&bi))
        })
    });

    let mut remap: Vec<usize> = vec![0; nv];
    let mut new_verts: Vec<Vec3> = Vec::with_capacity(nv);
    let mut index: Option<WeldIndex> = None;
    let mut may_index = true;
    #[cfg(test)]
    let mut index_attempts = 0;
    #[cfg(test)]
    let mut indexed_at = None;
    for &(_, orig_u32) in &order {
        let orig_i = orig_u32 as usize;
        let p = verts[orig_i];
        let mut found = None;
        if let Some(index) = &index {
            found = index.find(p, &new_verts, tol, tol_sq);
        } else {
            let start = new_verts.len();
            let mut k = start;
            while k > 0 {
                k -= 1;
                let q = new_verts[k];
                if p.x - q.x > tol {
                    break;
                }
                if (p - q).len_sq() <= tol_sq {
                    found = Some(k);
                    break;
                }
            }
            if found.is_none() && may_index && start - k >= WELD_SCAN_WINDOW {
                may_index = false;
                #[cfg(test)]
                {
                    index_attempts += 1;
                }
                index = WeldIndex::new(verts, tol, &new_verts);
                if index.is_some() {
                    #[cfg(test)]
                    {
                        indexed_at = Some(new_verts.len());
                    }
                }
            }
        }
        if let Some(ni) = found {
            remap[orig_i] = ni;
        } else {
            let ni = new_verts.len();
            new_verts.push(p);
            if let Some(index) = &mut index {
                index.insert(p, ni);
            }
            remap[orig_i] = ni;
        }
    }
    WeldRemap {
        verts: new_verts,
        remap,
        #[cfg(test)]
        index_attempts,
        #[cfg(test)]
        indexed_at,
    }
}
fn point_in_tri_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let s1 = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let s2 = (c.0 - b.0) * (p.1 - b.1) - (c.1 - b.1) * (p.0 - b.0);
    let s3 = (a.0 - c.0) * (p.1 - c.1) - (a.1 - c.1) * (p.0 - c.0);
    s1 >= -1e-12 && s2 >= -1e-12 && s3 >= -1e-12
}

#[cfg(test)]
mod weld_tests;

#[cfg(test)]
mod corner_normal_tests {
    use super::*;

    #[test]
    fn stored_split_normals_win_and_flip_negates() {
        // Audit F6 regression: stored per-corner normals override
        // derived shading normals; flip_winding reverses + negates.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        // Flat-shaded mesh (smooth_angle None) would derive +Z normals;
        // stored split normals must win with a distinct direction.
        m.smooth_angle_deg = None;
        let f = m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        m.faces[f].corner_normals = vec![Vec3::Y; 4];
        let cn = m.compute_corner_normals();
        assert!(
            cn[f].iter().all(|n| (*n - Vec3::Y).len() < 1e-12),
            "stored split normals must win: {:?}",
            cn[f]
        );
        m.flip_winding();
        assert_eq!(m.faces[f].verts.as_slice(), &[3, 2, 1, 0]);
        assert!(
            m.faces[f].corner_normals.iter().all(|n| (*n + Vec3::Y).len() < 1e-12),
            "flip must negate split normals: {:?}",
            m.faces[f].corner_normals
        );
        let cn2 = m.compute_corner_normals();
        assert!(cn2[f].iter().all(|n| (*n + Vec3::Y).len() < 1e-12));
    }

    #[test]
    fn triangulated_preserves_all_layers() {
        // Audit A16/E18/F6 residual: triangulated() dropped named UV
        // layers, corner normals, vertex normals, skin and creases.
        let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let mut named: Vec<Vec<[f32; 2]>> = Vec::new();
        for (fi, f) in m.faces.iter_mut().enumerate() {
            f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
            f.colors = (0..f.verts.len()).map(|c| [c as f32, fi as f32, 0.0, 1.0]).collect();
            f.corner_normals = (0..f.verts.len())
                .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
                .collect();
            named.push((0..f.verts.len()).map(|c| [50.0 + c as f32, fi as f32]).collect());
        }
        m.uv_layers.insert("UVMap".to_string(), named);
        m.active_uv_layer = Some("UVMap".to_string());
        m.vertex_normals = m
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
            .collect();
        m.skin_vertices = m
            .verts
            .iter()
            .map(|_| SkinVertex {
                radius: [0.4, 0.4],
                root: false,
            })
            .collect();
        m.edge_creases.insert((0, 1), 0.5);
        let out = m.triangulated();
        assert_eq!(out.verts.len(), m.verts.len());
        assert!(out.faces.iter().all(|f| f.verts.len() == 3));
        assert_eq!(out.vertex_normals.len(), out.verts.len());
        assert_eq!(out.skin_vertices.len(), out.verts.len());
        assert_eq!(out.edge_creases.get(&(0, 1)), Some(&0.5));
        assert_eq!(out.active_uv_layer.as_deref(), Some("UVMap"));
        for f in &out.faces {
            assert_eq!(f.uvs.len(), 3);
            assert_eq!(f.colors.len(), 3);
            assert_eq!(f.corner_normals.len(), 3, "corner_normals dropped by triangulated()");
        }
        let layers = out
            .uv_layers
            .get("UVMap")
            .expect("named layer dropped by triangulated()");
        assert_eq!(layers.len(), out.faces.len());
        assert!(layers.iter().all(|l| l.len() == 3));
    }

    #[test]
    fn compact_unused_verts_remaps_vertex_layers_and_creases() {
        // Audit A16 residual: compaction remapped only verts/faces,
        // leaving vertex_normals/skin at pre-compaction length/indexing
        // and crease keys pointing at deleted vertices.
        let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let n0 = m.verts.len();
        m.vertex_normals = m
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
            .collect();
        m.skin_vertices = m
            .verts
            .iter()
            .map(|_| SkinVertex {
                radius: [0.4, 0.4],
                root: false,
            })
            .collect();
        m.edge_creases.insert((0, 1), 0.5);
        let orphan = m.add_vert(Vec3::new(9.0, 9.0, 9.0));
        m.vertex_normals.push(Vec3::new(999.0, 0.0, 0.0));
        m.skin_vertices.push(SkinVertex {
            radius: [9.0, 9.0],
            root: true,
        });
        m.edge_creases.insert((0, orphan), 0.7);
        m.compact_unused_verts();
        assert_eq!(m.verts.len(), n0);
        assert_eq!(m.vertex_normals.len(), n0);
        assert_eq!(m.skin_vertices.len(), n0);
        for (i, n) in m.vertex_normals.iter().enumerate() {
            assert_eq!(n.x, i as f64, "vertex {i} normal not remapped");
        }
        assert!(m.skin_vertices.iter().all(|s| s.radius == [0.4, 0.4]));
        assert_eq!(m.edge_creases.get(&(0, 1)), Some(&0.5));
        assert!(
            m.edge_creases
                .keys()
                .all(|&(a, b)| a < b && b < m.verts.len()),
            "crease keys not remapped: {:?}",
            m.edge_creases.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn ensure_outward_winding_flips_each_component_independently() {
        // Audit A17 residual: the global volume-sign flip left inverted
        // islands inverted whenever the total signed volume stayed
        // positive. Each connected component must orient independently.
        let mut a = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let mut b = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for v in &mut b.verts {
            v.x += 5.0;
        }
        for f in &mut b.faces {
            f.verts.reverse();
        }
        a.append_mesh(&b);
        assert!(
            a.signed_volume().abs() < 1e-9,
            "precondition: +8 and -8 cancel, got {}",
            a.signed_volume()
        );
        let flipped = a.ensure_outward_winding();
        assert!(flipped, "negative component must flip");
        assert!(
            (a.signed_volume() - 16.0).abs() < 1e-6,
            "both islands outward after fix, volume {}",
            a.signed_volume()
        );
        assert!(!a.ensure_outward_winding());
        assert!((a.signed_volume() - 16.0).abs() < 1e-6);
    }

    #[test]
    fn ensure_outward_winding_negates_only_flipped_component_vertex_normals() {
        let mut a = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let mut b = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for v in &mut b.verts {
            v.x += 5.0;
        }
        for f in &mut b.faces {
            f.verts.reverse();
        }
        let na = a.verts.len();
        a.append_mesh(&b);
        a.vertex_normals = a
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| Vec3::new(i as f64 + 1.0, 0.0, 0.0))
            .collect();
        assert!(a.ensure_outward_winding());
        for (i, n) in a.vertex_normals.iter().enumerate() {
            if i < na {
                assert_eq!(n.x, i as f64 + 1.0, "outward island vert {i} must keep its normal");
            } else {
                assert_eq!(n.x, -(i as f64 + 1.0), "flipped island vert {i} must negate");
            }
        }
    }

    #[test]
    fn sharp_edges_split_corner_normals() {
        // Audit E16 residual: no persistent sharp-edge flags existed;
        // corner normals smoothed across every in-angle edge.
        let mut m = PolyMesh::new();
        m.smooth_angle_deg = Some(180.0);
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 1.0),
            Vec3::new(2.0, 1.0, 1.0),
        ] {
            m.add_vert(v);
        }
        m.faces.push(Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
        m.faces.push(Face::new(smallvec::smallvec![1, 4, 5, 2], 1, 1));
        let smooth = m.compute_corner_normals();
        let c_smooth = smooth[0][1];
        assert!(c_smooth.z < 0.99, "unmarked shared edge smooths: {c_smooth:?}");
        m.mark_sharp_edges(&[(1, 2)]);
        let sharp = m.compute_corner_normals();
        let c0 = sharp[0][1];
        assert!(
            (c0 - Vec3::new(0.0, 0.0, 1.0)).len() < 1e-9,
            "sharp edge keeps face0 normal: {c0:?}"
        );
        let c1 = sharp[1][0];
        let fn1 = m.face_normal(1).normalized();
        assert!(
            (c1 - fn1).len() < 1e-9,
            "sharp edge keeps face1 normal: {c1:?} vs {fn1:?}"
        );
    }

    #[test]
    fn weighted_normals_keep_sharp_splits_at_sharp_hinge() {
        // Audit E17 residual: keep_sharp accumulates per corner-normal
        // space, splitting at sharp edges, instead of broadcasting one
        // per-vertex normal across the hinge.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.smooth_angle_deg = Some(35.0);
        let fa = m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        let fb = m.add_face(smallvec::smallvec![1, 0, 5, 4], 1, None);
        let na = m.face_normal(fa);
        let nb = m.face_normal(fb);
        assert!(na.dot(nb).abs() < 0.01, "hinge faces must be perpendicular");
        let blended = m.compute_weighted_corner_normals(WeightedNormalMode::Face, 1.0, 0.01);
        let sharp =
            m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, true, None, false);
        // Vert 0 is corner 0 of face A and corner 1 of face B (flat offset 4).
        assert_eq!(blended[0], blended[4], "per-vertex broadcast without keep_sharp");
        assert_ne!(sharp[0], sharp[4], "keep_sharp must split hinge corners");
        assert!(sharp[0].dot(na).abs() > 0.999, "face A corner keeps its face normal");
        assert!(sharp[4].dot(nb).abs() > 0.999, "face B corner keeps its face normal");

        // Audit G-E-03: without smooth_angle_deg, keep_sharp=true only splits marked sharp edges/faces
        // and merges corners across unmarked smooth edges.
        m.smooth_angle_deg = None;
        let smooth_unmarked =
            m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, true, None, false);
        assert_eq!(smooth_unmarked[0], smooth_unmarked[4], "unmarked hinge stays smooth when smooth_angle_deg is None");
        m.mark_sharp_edges(&[(0, 1)]);
        let marked_sharp =
            m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, true, None, false);
        assert_ne!(marked_sharp[0], marked_sharp[4], "explicit sharp edge still splits corner spaces");
    }

    #[test]
    fn weighted_normals_vertex_group_gates_accumulation() {
        // Blender: verts outside the group contribute nothing (inverted:
        // inside verts contribute nothing); gated corners fall back to
        // derived normals instead of the blended per-vertex normal.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(4.0, 4.0, 0.0),
            Vec3::new(0.0, 4.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
        ] {
            m.add_vert(v);
        }
        m.smooth_angle_deg = Some(35.0);
        m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        m.add_face(smallvec::smallvec![0, 4, 5], 1, None);
        let weights = [0.0f64, 1.0, 1.0, 1.0, 1.0, 1.0];
        let plain =
            m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, false, None, false);
        assert_eq!(plain[0], plain[4], "ungated vert 0 broadcasts one blended normal");
        let gated = m.compute_weighted_corner_normals_ex(
            WeightedNormalMode::Face,
            1.0,
            0.01,
            false,
            Some(&weights),
            false,
        );
        assert_ne!(gated[0], gated[4], "gated-out vert 0 must not blend across faces");
        let inverted = m.compute_weighted_corner_normals_ex(
            WeightedNormalMode::Face,
            1.0,
            0.01,
            false,
            Some(&weights),
            true,
        );
        assert_eq!(inverted[0], inverted[4], "inverted gate includes vert 0 again");
    }

    #[test]
    fn sharp_faces_match_blender_corner_normals_and_survive_triangulation() {
        let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        m.smooth_angle_deg = Some(180.0);
        // Pick one face (e.g. +Z top face) as flat-shaded via `sharp_faces`.
        let top_fi = m
            .faces
            .iter()
            .enumerate()
            .max_by(|(a, _), (b, _)| m.face_normal(*a).z.total_cmp(&m.face_normal(*b).z))
            .map(|(i, _)| i)
            .unwrap();
        m.mark_sharp_faces(&[top_fi]);
        let cn = m.compute_corner_normals();
        let top_n = m.face_normal(top_fi).normalized();
        for n in &cn[top_fi] {
            assert!((*n - top_n).len() < 1e-9, "sharp face keeps its own flat normal");
        }
        // Adjacent face sharing an edge with top_fi must exclude top_fi from smoothing,
        // matching live Blender cube `use_smooth=False` behavior.
        let adj_fi = m
            .faces
            .iter()
            .enumerate()
            .find(|(fi, f)| {
                *fi != top_fi
                    && f.verts.iter().filter(|v| m.faces[top_fi].verts.contains(v)).count() == 2
            })
            .map(|(i, _)| i)
            .unwrap();
        let shared_corner = m.faces[adj_fi]
            .verts
            .iter()
            .position(|v| m.faces[top_fi].verts.contains(v))
            .unwrap();
        assert!(
            cn[adj_fi][shared_corner].z.abs() < 1e-6,
            "neighbor at shared sharp_face vertex must not tilt toward top_fi: {:?}",
            cn[adj_fi][shared_corner]
        );
        let tri = m.triangulated();
        assert_eq!(tri.sharp_faces.len(), 2, "triangulated sharp quad yields 2 sharp tris");
    }

    #[test]
    fn append_mesh_preserves_layers_loose_edges_masks_and_named_attrs() {
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let mut a = crate::core::primitives::make_box(1.0, 1.0, 1.0, 1);
        a.sculpt_mask = vec![0.25; a.verts.len()];
        a.mark_uv_seams(&[(0, 1)]);
        a.set_vertex_crease(0, 0.5);
        a.mark_sharp_faces(&[0]);
        a.set_named_attribute(NamedAttribute::new(
            "weight",
            AttributeDomain::Point,
            AttributeStorage::Float(vec![1.5; a.verts.len()]),
        ))
        .unwrap();
        let mut b = crate::core::primitives::make_box(1.0, 1.0, 1.0, 2);
        b.translate(Vec3::new(3.0, 0.0, 0.0));
        let bv = b.add_vert(Vec3::new(5.0, 0.0, 0.0));
        b.add_loose_edge(0, bv);
        b.sculpt_mask = vec![0.75; b.verts.len()];
        b.mark_sharp_faces(&[0]);
        b.set_named_attribute(NamedAttribute::new(
            "weight",
            AttributeDomain::Point,
            AttributeStorage::Float(vec![2.5; b.verts.len()]),
        ))
        .unwrap();
        a.append_mesh(&b);
        assert_eq!(a.sculpt_mask.len(), a.verts.len());
        assert_eq!(a.loose_edges.len(), 1);
        assert_eq!(a.sharp_faces.len(), 2);
        assert_eq!(a.uv_seams.len(), 1);
        assert!((a.vertex_crease(0) - 0.5).abs() < 1e-6);
        let attr = a.named_attributes.get("weight").unwrap();
        assert_eq!(attr.storage.len(), a.verts.len());
        a.compact_unused_verts();
        assert_eq!(a.loose_edges.len(), 1, "loose edge endpoint survives compaction");
    }
}
