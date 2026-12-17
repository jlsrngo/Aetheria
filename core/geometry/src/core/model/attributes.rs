//! Named attribute system (`geometry::core::attributes`, geometry-parity G1) —
//! Blender-style per-domain attributes on a [`PolyMesh`]: Point / Edge / Face /
//! FaceCorner domains with typed storage, validation against mesh topology counts,
//! and domain interpolation (the operation behind the *Interpolate Domain* node).
//!
//! Attributes are the currency of Geometry Nodes fields: nodes read/write named
//! attributes instead of hard-coding channels (radius, ID, density, custom data).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;

/// Attribute domain (Blender `AttributeDomain` equivalent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttributeDomain {
    Point,
    Edge,
    Face,
    FaceCorner,
    /// A single curve spline (valid on curve components, not on meshes).
    Curve,
    Instance,
    /// A Grease Pencil layer (valid on GP components, not on meshes).
    Layer,
}

/// Typed attribute storage (all values aligned 1:1 with the domain elements).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum AttributeStorage {
    Float(Vec<f64>),
    Float2(Vec<[f64; 2]>),
    Float3(Vec<Vec3>),
    Int(Vec<i64>),
    Bool(Vec<bool>),
    Color(Vec<[f32; 4]>),
    /// Rotation quaternions `[w, x, y, z]` (Blender rotation attributes).
    Quaternion(Vec<[f64; 4]>),
    String(Vec<String>),
    /// Constant single value broadcast over the whole domain (Blender `AttrStorageType::Single`).
    Single(Box<AttributeStorage>),
}

impl AttributeStorage {
    pub fn len(&self) -> usize {
        match self {
            AttributeStorage::Float(v) => v.len(),
            AttributeStorage::Float2(v) => v.len(),
            AttributeStorage::Float3(v) => v.len(),
            AttributeStorage::Int(v) => v.len(),
            AttributeStorage::Bool(v) => v.len(),
            AttributeStorage::Color(v) => v.len(),
            AttributeStorage::Quaternion(v) => v.len(),
            AttributeStorage::String(v) => v.len(),
            AttributeStorage::Single(inner) => inner.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Creates an empty storage of the same concrete kind as `self`.
    pub fn empty_like(&self) -> Self {
        match self {
            AttributeStorage::Float(_) => AttributeStorage::Float(Vec::new()),
            AttributeStorage::Float2(_) => AttributeStorage::Float2(Vec::new()),
            AttributeStorage::Float3(_) => AttributeStorage::Float3(Vec::new()),
            AttributeStorage::Int(_) => AttributeStorage::Int(Vec::new()),
            AttributeStorage::Bool(_) => AttributeStorage::Bool(Vec::new()),
            AttributeStorage::Color(_) => AttributeStorage::Color(Vec::new()),
            AttributeStorage::Quaternion(_) => AttributeStorage::Quaternion(Vec::new()),
            AttributeStorage::String(_) => AttributeStorage::String(Vec::new()),
            AttributeStorage::Single(inner) => inner.empty_like(),
        }
    }

    /// Expands `Single` into a flat array of `count` copies; clones already-flat arrays.
    pub fn expanded_to(&self, count: usize) -> Self {
        match self {
            AttributeStorage::Single(inner) => match &**inner {
                AttributeStorage::Float(v) => AttributeStorage::Float(vec![v.first().copied().unwrap_or(0.0); count]),
                AttributeStorage::Float2(v) => AttributeStorage::Float2(vec![v.first().copied().unwrap_or([0.0; 2]); count]),
                AttributeStorage::Float3(v) => AttributeStorage::Float3(vec![v.first().copied().unwrap_or(Vec3::ZERO); count]),
                AttributeStorage::Int(v) => AttributeStorage::Int(vec![v.first().copied().unwrap_or(0); count]),
                AttributeStorage::Bool(v) => AttributeStorage::Bool(vec![v.first().copied().unwrap_or(false); count]),
                AttributeStorage::Color(v) => AttributeStorage::Color(vec![v.first().copied().unwrap_or([0.0; 4]); count]),
                AttributeStorage::Quaternion(v) => AttributeStorage::Quaternion(vec![v.first().copied().unwrap_or([1.0, 0.0, 0.0, 0.0]); count]),
                AttributeStorage::String(v) => AttributeStorage::String(vec![v.first().cloned().unwrap_or_default(); count]),
                AttributeStorage::Single(_) => AttributeStorage::Float(vec![0.0; count]),
            },
            other => other.clone(),
        }
    }

    /// Appends `count` default values (promoting `Single` to a concrete buffer first if needed).
    pub fn push_default(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        match self {
            AttributeStorage::Float(v) => v.resize(v.len() + count, 0.0),
            AttributeStorage::Float2(v) => v.resize(v.len() + count, [0.0; 2]),
            AttributeStorage::Float3(v) => v.resize(v.len() + count, Vec3::ZERO),
            AttributeStorage::Int(v) => v.resize(v.len() + count, 0),
            AttributeStorage::Bool(v) => v.resize(v.len() + count, false),
            AttributeStorage::Color(v) => v.resize(v.len() + count, [0.0; 4]),
            AttributeStorage::Quaternion(v) => v.resize(v.len() + count, [1.0, 0.0, 0.0, 0.0]),
            AttributeStorage::String(v) => v.resize(v.len() + count, String::new()),
            AttributeStorage::Single(inner) => {
                let mut concrete = inner.expanded_to(1);
                concrete.push_default(count);
                *self = concrete;
            }
        }
    }

    /// Appends all elements from `other` into `self` (expanding `Single` when appending arrays).
    pub fn append_from(&mut self, other: &Self) -> Result<(), String> {
        if let AttributeStorage::Single(inner) = self {
            *self = inner.expanded_to(1);
        }
        if let AttributeStorage::Single(inner) = other {
            return self.append_from(inner);
        }
        match (self, other) {
            (AttributeStorage::Float(a), AttributeStorage::Float(b)) => a.extend_from_slice(b),
            (AttributeStorage::Float2(a), AttributeStorage::Float2(b)) => a.extend_from_slice(b),
            (AttributeStorage::Float3(a), AttributeStorage::Float3(b)) => a.extend_from_slice(b),
            (AttributeStorage::Int(a), AttributeStorage::Int(b)) => a.extend_from_slice(b),
            (AttributeStorage::Bool(a), AttributeStorage::Bool(b)) => a.extend_from_slice(b),
            (AttributeStorage::Color(a), AttributeStorage::Color(b)) => a.extend_from_slice(b),
            (AttributeStorage::Quaternion(a), AttributeStorage::Quaternion(b)) => a.extend_from_slice(b),
            (AttributeStorage::String(a), AttributeStorage::String(b)) => a.extend(b.iter().cloned()),
            _ => return Err("[CHECK] Incompatible attribute storage types during append".into()),
        }
        Ok(())
    }

    /// Remaps element indices via `remap[old] -> new` (`usize::MAX` drops the entry).
    pub fn remap_indices(&self, remap: &[usize], new_len: usize) -> Self {
        if matches!(self, AttributeStorage::Single(_)) {
            return self.clone();
        }
        fn fill_vec<T: Clone + Default>(src: &[T], remap: &[usize], new_len: usize) -> Vec<T> {
            let mut out = vec![T::default(); new_len];
            for (old, &new_i) in remap.iter().enumerate() {
                if new_i < new_len && old < src.len() {
                    out[new_i] = src[old].clone();
                }
            }
            out
        }
        match self {
            AttributeStorage::Float(v) => AttributeStorage::Float(fill_vec(v, remap, new_len)),
            AttributeStorage::Float2(v) => AttributeStorage::Float2(fill_vec(v, remap, new_len)),
            AttributeStorage::Float3(v) => {
                let mut out = vec![Vec3::ZERO; new_len];
                for (old, &new_i) in remap.iter().enumerate() {
                    if new_i < new_len && old < v.len() {
                        out[new_i] = v[old];
                    }
                }
                AttributeStorage::Float3(out)
            }
            AttributeStorage::Int(v) => AttributeStorage::Int(fill_vec(v, remap, new_len)),
            AttributeStorage::Bool(v) => AttributeStorage::Bool(fill_vec(v, remap, new_len)),
            AttributeStorage::Color(v) => AttributeStorage::Color(fill_vec(v, remap, new_len)),
            AttributeStorage::Quaternion(v) => {
                let mut out = vec![[1.0, 0.0, 0.0, 0.0]; new_len];
                for (old, &new_i) in remap.iter().enumerate() {
                    if new_i < new_len && old < v.len() {
                        out[new_i] = v[old];
                    }
                }
                AttributeStorage::Quaternion(out)
            }
            AttributeStorage::String(v) => AttributeStorage::String(fill_vec(v, remap, new_len)),
            AttributeStorage::Single(_) => unreachable!(),
        }
    }

    /// Gathers elements indexed by `old_indices` into a new storage of `old_indices.len()`.
    pub fn reindex(&self, old_indices: &[usize]) -> Self {
        if matches!(self, AttributeStorage::Single(_)) {
            return self.clone();
        }
        fn pick<T: Clone + Default>(src: &[T], idx: &[usize]) -> Vec<T> {
            idx.iter()
                .map(|&i| src.get(i).cloned().unwrap_or_default())
                .collect()
        }
        match self {
            AttributeStorage::Float(v) => AttributeStorage::Float(pick(v, old_indices)),
            AttributeStorage::Float2(v) => AttributeStorage::Float2(pick(v, old_indices)),
            AttributeStorage::Float3(v) => AttributeStorage::Float3(
                old_indices
                    .iter()
                    .map(|&i| v.get(i).copied().unwrap_or(Vec3::ZERO))
                    .collect(),
            ),
            AttributeStorage::Int(v) => AttributeStorage::Int(pick(v, old_indices)),
            AttributeStorage::Bool(v) => AttributeStorage::Bool(pick(v, old_indices)),
            AttributeStorage::Color(v) => AttributeStorage::Color(pick(v, old_indices)),
            AttributeStorage::Quaternion(v) => AttributeStorage::Quaternion(
                old_indices
                    .iter()
                    .map(|&i| v.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]))
                    .collect(),
            ),
            AttributeStorage::String(v) => AttributeStorage::String(pick(v, old_indices)),
            AttributeStorage::Single(_) => unreachable!(),
        }
    }

    /// Reverses the sub-slice `[start..start + len]` (e.g. when flipping face corner winding).
    pub fn reverse_slice(&mut self, start: usize, len: usize) {
        let end = start.saturating_add(len);
        match self {
            AttributeStorage::Float(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::Float2(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::Float3(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::Int(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::Bool(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::Color(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::Quaternion(v) if end <= v.len() => v[start..end].reverse(),
            AttributeStorage::String(v) if end <= v.len() => v[start..end].reverse(),
            _ => {}
        }
    }

    /// Pushes one element computed as an arbitrary weighted combination of `src` indices.
    pub fn push_weighted_from(
        &mut self,
        src: &Self,
        indices: &[usize],
        weights: &[f64],
    ) {
        if indices.is_empty() || weights.is_empty() {
            self.push_default(1);
            return;
        }
        if let AttributeStorage::Single(inner) = src {
            self.push_weighted_from(inner, &[0], &[1.0]);
            return;
        }
        let best_i = indices
            .iter()
            .zip(weights.iter())
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(&i, _)| i)
            .unwrap_or(indices[0]);
        match (self, src) {
            (AttributeStorage::Float(dst), AttributeStorage::Float(s)) => {
                let val = indices
                    .iter()
                    .zip(weights.iter())
                    .map(|(&i, &w)| s.get(i).copied().unwrap_or(0.0) * w)
                    .sum();
                dst.push(val);
            }
            (AttributeStorage::Float2(dst), AttributeStorage::Float2(s)) => {
                let mut acc = [0.0f64; 2];
                for (&i, &w) in indices.iter().zip(weights.iter()) {
                    let p = s.get(i).copied().unwrap_or([0.0; 2]);
                    acc[0] += p[0] * w;
                    acc[1] += p[1] * w;
                }
                dst.push(acc);
            }
            (AttributeStorage::Float3(dst), AttributeStorage::Float3(s)) => {
                let mut acc = Vec3::ZERO;
                for (&i, &w) in indices.iter().zip(weights.iter()) {
                    acc += s.get(i).copied().unwrap_or(Vec3::ZERO) * w;
                }
                dst.push(acc);
            }
            (AttributeStorage::Color(dst), AttributeStorage::Color(s)) => {
                let mut acc = [0.0f64; 4];
                for (&i, &w) in indices.iter().zip(weights.iter()) {
                    let c = s.get(i).copied().unwrap_or([0.0; 4]);
                    for ch in 0..4 {
                        acc[ch] += c[ch] as f64 * w;
                    }
                }
                dst.push([acc[0] as f32, acc[1] as f32, acc[2] as f32, acc[3] as f32]);
            }
            (AttributeStorage::Quaternion(dst), AttributeStorage::Quaternion(s)) => {
                let qref = s.get(indices[0]).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
                let mut acc = [0.0f64; 4];
                for (&i, &w) in indices.iter().zip(weights.iter()) {
                    let mut q = s.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
                    let dot = q[0] * qref[0] + q[1] * qref[1] + q[2] * qref[2] + q[3] * qref[3];
                    if dot < 0.0 {
                        q = [-q[0], -q[1], -q[2], -q[3]];
                    }
                    for k in 0..4 {
                        acc[k] += q[k] * w;
                    }
                }
                let n2 = acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2] + acc[3] * acc[3];
                if n2 > 1e-24 {
                    let inv = 1.0 / n2.sqrt();
                    dst.push([acc[0] * inv, acc[1] * inv, acc[2] * inv, acc[3] * inv]);
                } else {
                    dst.push([1.0, 0.0, 0.0, 0.0]);
                }
            }
            (AttributeStorage::Int(dst), AttributeStorage::Int(s)) => {
                dst.push(s.get(best_i).copied().unwrap_or(0));
            }
            (AttributeStorage::Bool(dst), AttributeStorage::Bool(s)) => {
                dst.push(s.get(best_i).copied().unwrap_or(false));
            }
            (AttributeStorage::String(dst), AttributeStorage::String(s)) => {
                dst.push(s.get(best_i).cloned().unwrap_or_default());
            }
            _ => {}
        }
    }

    /// Appends one element computed as the uniform average of `src` at `indices`.
    pub fn push_average_from(&mut self, src: &Self, indices: &[usize]) {
        if indices.is_empty() {
            self.push_default(1);
            return;
        }
        let inv = 1.0 / indices.len() as f64;
        let weights = vec![inv; indices.len()];
        self.push_weighted_from(src, indices, &weights);
    }

    /// Pushes one barycentrically interpolated (or nearest discrete) sample from `src`.
    pub fn push_barycentric_from(
        &mut self,
        src: &Self,
        indices: [usize; 3],
        weights: [f64; 3],
    ) {
        self.push_weighted_from(src, &indices, &weights);
    }

    /// Float view of length `expected_len` (Single broadcasts; strings become zeros).
    fn as_f64_vec_len(&self, expected_len: usize) -> Vec<f64> {
        match self {
            AttributeStorage::Single(inner) => {
                let one = inner.as_f64_vec_len(1);
                vec![one.first().copied().unwrap_or(0.0); expected_len]
            }
            AttributeStorage::Float(v) => v.clone(),
            AttributeStorage::Float2(v) => v.iter().map(|p| (p[0] + p[1]) * 0.5).collect(),
            AttributeStorage::Float3(v) => v.iter().map(|p| (p.x + p.y + p.z) / 3.0).collect(),
            AttributeStorage::Int(v) => v.iter().map(|&i| i as f64).collect(),
            AttributeStorage::Bool(v) => v.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect(),
            AttributeStorage::Color(v) => v
                .iter()
                .map(|c| (c[0] as f64 + c[1] as f64 + c[2] as f64) / 3.0)
                .collect(),
            AttributeStorage::Quaternion(v) => v
                .iter()
                .map(|q| (q[0] + q[1] + q[2] + q[3]) * 0.25)
                .collect(),
            AttributeStorage::String(v) => vec![0.0; v.len()],
        }
    }
}

/// One named attribute: a name, a domain, and typed storage aligned to that domain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedAttribute {
    pub name: String,
    pub domain: AttributeDomain,
    pub storage: AttributeStorage,
}

impl NamedAttribute {
    pub fn new(name: impl Into<String>, domain: AttributeDomain, storage: AttributeStorage) -> Self {
        Self {
            name: name.into(),
            domain,
            storage,
        }
    }

    /// Expected element count for `domain` on `mesh` (instances are caller-counted;
    /// Curve/Layer domains have no mesh elements and report 0).
    pub fn expected_count(mesh: &PolyMesh, domain: AttributeDomain, instance_count: usize) -> usize {
        match domain {
            AttributeDomain::Point => mesh.verts.len(),
            AttributeDomain::Edge => mesh_edge_list(mesh).len(),
            AttributeDomain::Face => mesh.faces.len(),
            AttributeDomain::FaceCorner => mesh.faces.iter().map(|f| f.verts.len()).sum(),
            AttributeDomain::Curve | AttributeDomain::Layer => 0,
            AttributeDomain::Instance => instance_count,
        }
    }

    /// Validates storage length against the mesh topology for this attribute's domain.
    /// `Single` storage broadcasts and only requires one inner value; Curve/Layer
    /// domains are rejected on mesh components.
    pub fn validate_on_mesh(&self, mesh: &PolyMesh, instance_count: usize) -> Result<(), String> {
        if matches!(self.domain, AttributeDomain::Curve | AttributeDomain::Layer) {
            return Err(format!(
                "[CHECK] Attribute '{}' domain {:?} is not valid on a mesh component",
                self.name, self.domain
            ));
        }
        if let AttributeStorage::Single(inner) = &self.storage {
            if inner.len() != 1 {
                return Err(format!(
                    "[CHECK] Single attribute '{}' must hold exactly one value, has {}",
                    self.name,
                    inner.len()
                ));
            }
            return Ok(());
        }
        let expected = Self::expected_count(mesh, self.domain, instance_count);
        if self.storage.len() != expected {
            return Err(format!(
                "[CHECK] Attribute '{}' has {} values but domain {:?} needs {}",
                self.name,
                self.storage.len(),
                self.domain,
                expected
            ));
        }
        Ok(())
    }
}

/// Derived sorted undirected edge list of a mesh (face edges union `loose_edges`).
pub fn mesh_edge_list(mesh: &PolyMesh) -> Vec<(usize, usize)> {
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in &mesh.faces {
        let n = face.verts.len();
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a != b {
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    let nv = mesh.verts.len();
    for &(a, b) in &mesh.loose_edges {
        if a != b && a < nv && b < nv {
            edges.insert(if a < b { (a, b) } else { (b, a) });
        }
    }
    edges.into_iter().collect()
}

/// A named-attribute container attached to one geometry component (mesh here).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeometryAttributes {
    pub attributes: BTreeMap<String, NamedAttribute>,
}

impl GeometryAttributes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts/replaces an attribute after validating it against `mesh` topology.
    pub fn set(&mut self, mesh: &PolyMesh, instance_count: usize, attribute: NamedAttribute) -> Result<(), String> {
        if attribute.name.trim().is_empty() {
            return Err("[CHECK] Attribute name must not be empty".into());
        }
        attribute.validate_on_mesh(mesh, instance_count)?;
        self.attributes.insert(attribute.name.clone(), attribute);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&NamedAttribute> {
        self.attributes.get(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut NamedAttribute> {
        self.attributes.get_mut(name)
    }

    pub fn remove(&mut self, name: &str) -> Option<NamedAttribute> {
        self.attributes.remove(name)
    }

    /// Merge all attributes from `other` into `self` (`other` overwrites matching names).
    pub fn merge_from(&mut self, other: &Self) {
        for (k, v) in &other.attributes {
            self.attributes.insert(k.clone(), v.clone());
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &NamedAttribute)> {
        self.attributes.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut NamedAttribute)> {
        self.attributes.iter_mut()
    }

    pub fn clear(&mut self) {
        self.attributes.clear();
    }

    pub fn names(&self) -> Vec<&str> {
        self.attributes.keys().map(|s| s.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.attributes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.attributes.len()
    }

    /// Interpolates `name` from its domain to `target` domain as Float storage
    /// (Blender *Interpolate Domain* node semantics: averaging connected elements).
    pub fn interpolate_domain(
        &self,
        mesh: &PolyMesh,
        name: &str,
        target: AttributeDomain,
    ) -> Result<NamedAttribute, String> {
        let source = self
            .attributes
            .get(name)
            .ok_or_else(|| format!("[CHECK] Unknown attribute '{name}'"))?;
        source.validate_on_mesh(mesh, 0)?;
        let expected_len = NamedAttribute::expected_count(mesh, source.domain, 0);
        let values = source.storage.as_f64_vec_len(expected_len);
        let out: Vec<f64> = match (source.domain, target) {
            (AttributeDomain::Point, AttributeDomain::Face) => mesh
                .faces
                .iter()
                .map(|f| {
                    if f.verts.is_empty() {
                        0.0
                    } else {
                        f.verts.iter().map(|&vi| values[vi]).sum::<f64>() / f.verts.len() as f64
                    }
                })
                .collect(),
            (AttributeDomain::Point, AttributeDomain::Edge) => mesh_edge_list(mesh)
                .iter()
                .map(|&(a, b)| (values[a] + values[b]) * 0.5)
                .collect(),
            (AttributeDomain::Point, AttributeDomain::FaceCorner) => mesh
                .faces
                .iter()
                .flat_map(|f| f.verts.iter().map(|&vi| values[vi]))
                .collect(),
            (AttributeDomain::Face, AttributeDomain::Point) => {
                let mut sums = vec![0.0f64; mesh.verts.len()];
                let mut counts = vec![0usize; mesh.verts.len()];
                for (fi, face) in mesh.faces.iter().enumerate() {
                    for &vi in &face.verts {
                        sums[vi] += values[fi];
                        counts[vi] += 1;
                    }
                }
                sums.iter()
                    .zip(counts.iter())
                    .map(|(s, c)| if *c > 0 { s / *c as f64 } else { 0.0 })
                    .collect()
            }
            (AttributeDomain::Face, AttributeDomain::FaceCorner) => mesh
                .faces
                .iter()
                .enumerate()
                .flat_map(|(fi, f)| std::iter::repeat(values[fi]).take(f.verts.len()))
                .collect(),
            (AttributeDomain::Edge, AttributeDomain::Point) => {
                let edges = mesh_edge_list(mesh);
                let mut sums = vec![0.0f64; mesh.verts.len()];
                let mut counts = vec![0usize; mesh.verts.len()];
                for (ei, &(a, b)) in edges.iter().enumerate() {
                    sums[a] += values[ei];
                    counts[a] += 1;
                    sums[b] += values[ei];
                    counts[b] += 1;
                }
                sums.iter()
                    .zip(counts.iter())
                    .map(|(s, c)| if *c > 0 { s / *c as f64 } else { 0.0 })
                    .collect()
            }
            (AttributeDomain::FaceCorner, AttributeDomain::Face) => {
                let mut out = Vec::with_capacity(mesh.faces.len());
                let mut offset = 0usize;
                for face in &mesh.faces {
                    let n = face.verts.len();
                    let slice = &values[offset..offset + n];
                    out.push(if n > 0 { slice.iter().sum::<f64>() / n as f64 } else { 0.0 });
                    offset += n;
                }
                out
            }
            (d, t) if d == t => values.clone(),
            (from, to) => {
                return Err(format!(
                    "[CHECK] Domain interpolation {from:?} -> {to:?} is not supported"
                ))
            }
        };
        Ok(NamedAttribute {
            name: source.name.clone(),
            domain: target,
            storage: AttributeStorage::Float(out),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    #[test]
    fn set_validate_and_domain_interpolation() {
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let mut attrs = GeometryAttributes::new();
        // Point attribute: x coordinate of every vertex.
        let point_values: Vec<f64> = mesh.verts.iter().map(|v| v.x).collect();
        attrs
            .set(
                &mesh,
                0,
                NamedAttribute::new("px", AttributeDomain::Point, AttributeStorage::Float(point_values)),
            )
            .unwrap();

        // Point -> Face corner: values must match per-face vertex x average.
        let face_attr = attrs
            .interpolate_domain(&mesh, "px", AttributeDomain::Face)
            .unwrap();
        assert_eq!(face_attr.storage.len(), mesh.faces.len());
        if let AttributeStorage::Float(vals) = &face_attr.storage {
            for (fi, face) in mesh.faces.iter().enumerate() {
                let expected: f64 =
                    face.verts.iter().map(|&vi| mesh.verts[vi].x).sum::<f64>() / face.verts.len() as f64;
                assert!((vals[fi] - expected).abs() < 1e-9, "face {fi}: {} vs {expected}", vals[fi]);
            }
        }

        // Face -> Point roundtrip keeps the attribute queryable.
        attrs.set(&mesh, 0, face_attr).unwrap();
        let back = attrs
            .interpolate_domain(&mesh, "px", AttributeDomain::Point)
            .unwrap();
        assert_eq!(back.storage.len(), mesh.verts.len());

        // Wrong-length storage is rejected at set time.
        let bad = NamedAttribute::new("bad", AttributeDomain::Face, AttributeStorage::Float(vec![1.0]));
        assert!(attrs.set(&mesh, 0, bad).is_err());
        assert!(attrs.interpolate_domain(&mesh, "missing", AttributeDomain::Point).is_err());
        assert!(attrs
            .interpolate_domain(&mesh, "px", AttributeDomain::Instance)
            .is_err());
    }

    #[test]
    fn edge_domain_counts_match_topology() {
        let mesh = make_box(1.0, 1.0, 1.0, 1);
        let edges = mesh_edge_list(&mesh);
        assert_eq!(edges.len(), 12, "box has 12 edges");
        let mut attrs = GeometryAttributes::new();
        let edge_attr = NamedAttribute::new(
            "edge_w",
            AttributeDomain::Edge,
            AttributeStorage::Float(vec![1.0; edges.len()]),
        );
        attrs.set(&mesh, 0, edge_attr).unwrap();
        let to_point = attrs
            .interpolate_domain(&mesh, "edge_w", AttributeDomain::Point)
            .unwrap();
        assert_eq!(to_point.storage.len(), mesh.verts.len());
    }

    #[test]
    fn quaternion_storage_validates_and_broadcasts() {
        let mesh = make_box(1.0, 1.0, 1.0, 1);
        let mut attrs = GeometryAttributes::new();
        let quats = vec![[1.0, 0.0, 0.0, 0.0]; mesh.verts.len()];
        attrs
            .set(
                &mesh,
                0,
                NamedAttribute::new("rot", AttributeDomain::Point, AttributeStorage::Quaternion(quats)),
            )
            .unwrap();
        assert_eq!(attrs.get("rot").unwrap().storage.len(), mesh.verts.len());
        let bad = NamedAttribute::new(
            "badrot",
            AttributeDomain::Point,
            AttributeStorage::Quaternion(vec![[1.0, 0.0, 0.0, 0.0]]),
        );
        assert!(attrs.set(&mesh, 0, bad).is_err(), "wrong-length quaternion rejected");
        // Single quaternion broadcasts through domain interpolation to faces.
        let single = NamedAttribute::new(
            "rot1",
            AttributeDomain::Point,
            AttributeStorage::Single(Box::new(AttributeStorage::Quaternion(vec![[1.0, 0.0, 0.0, 0.0]]))),
        );
        attrs.set(&mesh, 0, single).unwrap();
        let face_vals = attrs.interpolate_domain(&mesh, "rot1", AttributeDomain::Face).unwrap();
        assert_eq!(face_vals.storage.len(), mesh.faces.len());
    }

    #[test]
    fn single_storage_broadcasts_and_string_and_curve_domains_validate() {
        let mesh = make_box(1.0, 1.0, 1.0, 1);
        let mut attrs = GeometryAttributes::new();
        attrs
            .set(
                &mesh,
                0,
                NamedAttribute::new(
                    "const_w",
                    AttributeDomain::Point,
                    AttributeStorage::Single(Box::new(AttributeStorage::Float(vec![2.5]))),
                ),
            )
            .unwrap();
        // Single broadcasts through domain interpolation: every face is 2.5.
        let face_vals = attrs
            .interpolate_domain(&mesh, "const_w", AttributeDomain::Face)
            .unwrap();
        if let AttributeStorage::Float(vals) = &face_vals.storage {
            assert!(vals.iter().all(|v| (*v - 2.5).abs() < 1e-12));
        } else {
            panic!("expected Float storage after interpolation");
        }

        // String attribute validates by length like other array storage.
        let labels: Vec<String> = mesh.verts.iter().map(|_| "vtx".to_string()).collect();
        attrs
            .set(
                &mesh,
                0,
                NamedAttribute::new("label", AttributeDomain::Point, AttributeStorage::String(labels)),
            )
            .unwrap();
        assert_eq!(attrs.get("label").unwrap().storage.len(), mesh.verts.len());

        // Curve/Layer domains do not belong on a mesh component.
        let curve_attr = NamedAttribute::new(
            "curve_attr",
            AttributeDomain::Curve,
            AttributeStorage::Float(vec![1.0]),
        );
        assert!(attrs.set(&mesh, 0, curve_attr).is_err());
        let layer_attr = NamedAttribute::new(
            "layer_attr",
            AttributeDomain::Layer,
            AttributeStorage::Float(vec![1.0]),
        );
        assert!(attrs.set(&mesh, 0, layer_attr).is_err());
    }
}
