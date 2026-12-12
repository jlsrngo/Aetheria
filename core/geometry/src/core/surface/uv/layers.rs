//! Multi-UV layers, UDIM tiles and UV transfer (kernel K-MAT4).
//!
//! `PolyMesh::uv_layers` stores named layers (layer -> per-face per-corner
//! UVs); `Face::uvs` is kept as the active-layer alias so every existing
//! consumer (unwrap, tangents, glTF export) keeps working unchanged.
//! Switching the active layer stores the current `Face::uvs` back into the
//! previous layer first, then loads the new layer into `Face::uvs`.
//!
//! UDIM tile id follows the Mari/Blender convention also used by
//! `core/material` baking: `1001 + floor(u) + floor(v) * 10`.

use crate::bvh::MeshBvh;
use crate::mesh::PolyMesh;
use std::collections::BTreeSet;

/// UDIM tile id for a UV coordinate (`1001 + floor(u) + floor(v)*10`).
/// Tiles below 1001 occur for negative coordinates (Blender allows them).
pub fn udim_tile_of_uv(uv: [f64; 2]) -> u32 {
    let tu = uv[0].floor() as i32;
    let tv = uv[1].floor() as i32;
    let id = 1001i32 + tu + tv * 10;
    id.max(0) as u32
}

/// `(tile_u, tile_v)` grid offsets for a UDIM tile id (inverse of
/// [`udim_tile_of_uv`] for tiles >= 1001).
pub fn udim_tile_origin(tile: u32) -> (i32, i32) {
    let d = tile as i32 - 1001;
    (d.rem_euclid(10), d.div_euclid(10))
}

impl PolyMesh {
    /// Names of all stored UV layers (sorted, `BTreeMap` order).
    pub fn uv_layer_names(&self) -> Vec<String> {
        self.uv_layers.keys().cloned().collect()
    }

    /// Active layer name (`None` = legacy unnamed active `Face::uvs`).
    pub fn active_uv_layer_name(&self) -> Option<&str> {
        self.active_uv_layer.as_deref()
    }

    fn snapshot_faces_uvs(&self) -> Vec<Vec<[f32; 2]>> {
        self.faces.iter().map(|f| f.uvs.clone()).collect()
    }

    fn load_layer_into_faces(&mut self, layer: &Vec<Vec<[f32; 2]>>) {
        for (fi, f) in self.faces.iter_mut().enumerate() {
            f.uvs = layer.get(fi).cloned().unwrap_or_default();
        }
    }

    /// Writes the current `Face::uvs` back into the active layer's storage
    /// (no-op when no named layer is active).
    pub fn store_active_uv_layer(&mut self) {
        if let Some(name) = self.active_uv_layer.clone() {
            let snap = self.snapshot_faces_uvs();
            self.uv_layers.insert(name, snap);
        }
    }

    /// Creates a new UV layer initialized from the current active UVs.
    pub fn create_uv_layer(&mut self, name: &str) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("[CHECK] uv layer name is required".into());
        }
        if self.uv_layers.contains_key(name) {
            return Err(format!("[CHECK] uv layer '{name}' already exists"));
        }
        let snap = self.snapshot_faces_uvs();
        self.uv_layers.insert(name.to_string(), snap);
        Ok(())
    }

    /// Switches the active UV layer: current UVs are stored into the
    /// previous layer (if named), then the new layer is loaded into
    /// `Face::uvs`.
    pub fn set_active_uv_layer(&mut self, name: &str) -> Result<(), String> {
        if !self.uv_layers.contains_key(name) {
            return Err(format!("[CHECK] unknown uv layer '{name}'"));
        }
        if self.active_uv_layer.as_deref() == Some(name) {
            return Ok(());
        }
        self.store_active_uv_layer();
        let layer = self.uv_layers.get(name).unwrap().clone();
        self.load_layer_into_faces(&layer);
        self.active_uv_layer = Some(name.to_string());
        Ok(())
    }

    /// Removes a UV layer. Removing the active layer leaves `Face::uvs`
    /// intact as the (now unnamed) active set.
    pub fn remove_uv_layer(&mut self, name: &str) -> Result<(), String> {
        if self.uv_layers.remove(name).is_none() {
            return Err(format!("[CHECK] unknown uv layer '{name}'"));
        }
        if self.active_uv_layer.as_deref() == Some(name) {
            self.active_uv_layer = None;
        }
        Ok(())
    }

    pub fn rename_uv_layer(&mut self, old: &str, new: &str) -> Result<(), String> {
        if new.trim().is_empty() {
            return Err("[CHECK] uv layer name is required".into());
        }
        if self.uv_layers.contains_key(new) {
            return Err(format!("[CHECK] uv layer '{new}' already exists"));
        }
        match self.uv_layers.remove(old) {
            Some(data) => {
                self.uv_layers.insert(new.to_string(), data);
            }
            None => return Err(format!("[CHECK] unknown uv layer '{old}'")),
        }
        if self.active_uv_layer.as_deref() == Some(old) {
            self.active_uv_layer = Some(new.to_string());
        }
        Ok(())
    }

    /// Stored UVs of a named layer (`None` for the active/legacy set is
    /// expressed by passing `None` to [`PolyMesh::uv_layer_data`]).
    pub fn uv_layer_data(&self, name: &str) -> Option<&Vec<Vec<[f32; 2]>>> {
        self.uv_layers.get(name)
    }

    /// UDIM tiles used by a layer (`None` = active `Face::uvs`), from
    /// `1001 + floor(u) + floor(v)*10` over all corners.
    pub fn udim_tiles_used(&self, layer: Option<&str>) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        let mut scan = |uvs: &[[f32; 2]]| {
            for &uv in uvs {
                out.insert(udim_tile_of_uv([uv[0] as f64, uv[1] as f64]));
            }
        };
        match layer {
            None => {
                for f in &self.faces {
                    scan(&f.uvs);
                }
            }
            Some(name) => {
                if let Some(data) = self.uv_layers.get(name) {
                    for face_uvs in data {
                        scan(face_uvs);
                    }
                }
            }
        }
        out
    }

    fn same_topology(&self, other: &PolyMesh) -> bool {
        self.verts.len() == other.verts.len()
            && self.faces.len() == other.faces.len()
            && self
                .faces
                .iter()
                .zip(other.faces.iter())
                .all(|(a, b)| a.verts == b.verts)
    }

    /// K-MAT4 Transfer UVs: copy `src`'s UV layout into a new layer
    /// `dst_name` on this mesh (which also becomes active).
    ///
    /// - Identical topology: direct per-corner copy from the source layer
    ///   storage (any named layer allowed).
    /// - Different topology: nearest-surface barycentric transfer over a
    ///   `MeshBvh` built from `src`'s active `Face::uvs` (`src_layer` must be
    ///   the active layer or `None`); corners whose nearest point is beyond
    ///   `max_dist` get `[0, 0]`.
    ///
    /// Returns the number of corners written.
    pub fn transfer_uv_layout(
        &mut self,
        src: &PolyMesh,
        src_layer: Option<&str>,
        dst_name: &str,
        max_dist: f64,
    ) -> Result<usize, String> {
        if dst_name.trim().is_empty() {
            return Err("[CHECK] transfer destination layer name is required".into());
        }
        if !max_dist.is_finite() || max_dist <= 0.0 {
            return Err(format!("[CHECK] transfer max_dist {max_dist} invalid"));
        }
        // Source corner UVs as per-face vecs.
        let src_face_uvs: Vec<Vec<[f32; 2]>> = match src_layer {
            None => src.faces.iter().map(|f| f.uvs.clone()).collect(),
            Some(name) => match src.uv_layers.get(name) {
                Some(data) => data.clone(),
                None => return Err(format!("[CHECK] source uv layer '{name}' not found")),
            },
        };
        if self.same_topology(src) {
            if src_face_uvs.len() != self.faces.len()
                || src_face_uvs
                    .iter()
                    .zip(self.faces.iter())
                    .any(|(su, df)| su.len() != df.verts.len())
            {
                return Err("[CHECK] transfer: source layer corner counts diverge".into());
            }
            let written: usize = src_face_uvs.iter().map(|v| v.len()).sum();
            self.uv_layers.insert(dst_name.to_string(), src_face_uvs.clone());
            self.load_layer_into_faces(&src_face_uvs);
            self.active_uv_layer = Some(dst_name.to_string());
            return Ok(written);
        }
        // Different topology: requires src active UVs (BVH carries Face::uvs).
        let src_is_active = src_layer.is_none() || src.active_uv_layer.as_deref() == src_layer;
        if !src_is_active {
            return Err(
                "[CHECK] cross-topology transfer requires the source active uv layer; \
                 call set_active_uv_layer first"
                    .into(),
            );
        }
        if src.faces.iter().any(|f| f.uvs.len() != f.verts.len()) {
            return Err("[CHECK] transfer: source mesh has incomplete UVs".into());
        }
        let bvh = MeshBvh::build(src);
        let mut data: Vec<Vec<[f32; 2]>> = Vec::with_capacity(self.faces.len());
        let mut written = 0usize;
        for f in &self.faces {
            let mut face_uvs = Vec::with_capacity(f.verts.len());
            for &gv in &f.verts {
                let p = self.verts[gv];
                match bvh.nearest_point(p, max_dist * max_dist) {
                    Some(cp) => {
                        let tri = bvh
                            .tri_by_id(cp.tri)
                            .ok_or_else(|| "[CHECK] transfer: BVH tri lookup failed".to_string())?;
                        let w0 = (1.0 - cp.bary[0] - cp.bary[1]).clamp(0.0, 1.0);
                        face_uvs.push([
                            tri.uvs[0][0] * w0 as f32
                                + tri.uvs[1][0] * cp.bary[0] as f32
                                + tri.uvs[2][0] * cp.bary[1] as f32,
                            tri.uvs[0][1] * w0 as f32
                                + tri.uvs[1][1] * cp.bary[0] as f32
                                + tri.uvs[2][1] * cp.bary[1] as f32,
                        ]);
                        written += 1;
                    }
                    None => face_uvs.push([0.0, 0.0]),
                }
            }
            data.push(face_uvs);
        }
        self.uv_layers.insert(dst_name.to_string(), data.clone());
        self.load_layer_into_faces(&data);
        self.active_uv_layer = Some(dst_name.to_string());
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_sphere;
    use crate::core::uv::unwrap_lscm;

    #[test]
    fn kmot_mat4_udim_tile_formula_oracles() {
        // Blender/Mari convention: 1001 + floor(u) + floor(v)*10.
        assert_eq!(udim_tile_of_uv([0.0, 0.0]), 1001);
        assert_eq!(udim_tile_of_uv([0.99, 0.99]), 1001);
        assert_eq!(udim_tile_of_uv([1.0, 0.0]), 1002);
        assert_eq!(udim_tile_of_uv([2.5, 1.2]), 1013);
        assert_eq!(udim_tile_of_uv([10.2, 3.9]), 1041);
        assert_eq!(udim_tile_origin(1001), (0, 0));
        assert_eq!(udim_tile_origin(1013), (2, 1));
        assert_eq!(udim_tile_origin(1041), (0, 4));
    }

    #[test]
    fn kmot_mat4_layers_roundtrip_and_transfer() {
        let mut mesh = make_sphere(1.0, 12, 9, 1);
        unwrap_lscm(&mut mesh, 66.0, 0.001).unwrap();
        let base_uvs: Vec<Vec<[f32; 2]>> = mesh.faces.iter().map(|f| f.uvs.clone()).collect();
        mesh.create_uv_layer("UV_Lightmap").unwrap();
        // Scribble the active set, store it as the lightmap layer.
        for f in mesh.faces.iter_mut() {
            for uv in f.uvs.iter_mut() {
                *uv = [uv[0] * 0.5, uv[1] * 0.5];
            }
        }
        mesh.create_uv_layer("UV_Decal").unwrap();
        mesh.set_active_uv_layer("UV_Lightmap").unwrap();
        assert_eq!(mesh.faces[0].uvs, base_uvs[0], "active load must restore stored layer");
        mesh.set_active_uv_layer("UV_Decal").unwrap();
        let halved = base_uvs[0].iter().map(|&[u, v]| [u * 0.5, v * 0.5]).collect::<Vec<_>>();
        assert_eq!(mesh.faces[0].uvs, halved);

        // Identical-topology transfer into a fresh layer.
        let mut dst = make_sphere(1.0, 12, 9, 1);
        let src_layer = mesh.uv_layer_data("UV_Decal").unwrap().clone();
        let written = dst.transfer_uv_layout(&mesh, Some("UV_Decal"), "UVMap", 10.0).unwrap();
        assert_eq!(written, src_layer.iter().map(|v| v.len()).sum::<usize>());
        assert_eq!(dst.uv_layer_names(), vec!["UVMap".to_string()]);
        assert_eq!(dst.active_uv_layer_name(), Some("UVMap"));

        // Cross-topology transfer from a coarser sphere onto a finer one.
        let mut coarse = make_sphere(1.0, 8, 6, 1);
        unwrap_lscm(&mut coarse, 66.0, 0.001).unwrap();
        let mut fine = make_sphere(1.0, 16, 12, 1);
        let written = fine.transfer_uv_layout(&coarse, None, "UVMap", 2.0).unwrap();
        assert!(written > 0, "cross-topology transfer must write corners");
        for f in &fine.faces {
            assert_eq!(f.uvs.len(), f.verts.len());
            assert!(f.uvs.iter().all(|uv| uv.iter().all(|c| c.is_finite())));
        }

        // Error paths are [CHECK].
        assert!(mesh.create_uv_layer("UV_Decal").unwrap_err().contains("[CHECK]"));
        assert!(mesh.set_active_uv_layer("nope").unwrap_err().contains("[CHECK]"));
        assert!(mesh.remove_uv_layer("nope").unwrap_err().contains("[CHECK]"));
    }
}
