
use crate::bvh::MeshBvh;
use crate::mesh::PolyMesh;
use std::collections::BTreeSet;

pub fn udim_tile_of_uv(uv: [f64; 2]) -> u32 {
    let tu = uv[0].floor() as i32;
    let tv = uv[1].floor() as i32;
    let id = 1001i32 + tu + tv * 10;
    id.max(0) as u32
}

pub fn udim_tile_origin(tile: u32) -> (i32, i32) {
    let d = tile as i32 - 1001;
    (d.rem_euclid(10), d.div_euclid(10))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UvTransferReport {
    pub written: usize,
    pub failed: usize,
    pub total: usize,
    pub first_failure: Option<(usize, usize)>,
}

impl UvTransferReport {
    pub fn is_complete(&self) -> bool {
        self.failed == 0
    }
}

impl PolyMesh {
    pub fn uv_layer_names(&self) -> Vec<String> {
        self.uv_layers.keys().cloned().collect()
    }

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

    pub fn store_active_uv_layer(&mut self) {
        if let Some(name) = self.active_uv_layer.clone() {
            let snap = self.snapshot_faces_uvs();
            self.uv_layers.insert(name, snap);
        }
    }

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

    pub fn set_active_uv_layer(&mut self, name: &str) -> Result<(), String> {
        if !self.uv_layers.contains_key(name) {
            return Err(format!("[CHECK] unknown uv layer '{name}'"));
        }
        if self.active_uv_layer.as_deref() == Some(name) {
            return Ok(());
        }
        self.store_active_uv_layer();
        let layer = self
            .uv_layers
            .get(name)
            .ok_or_else(|| format!("[CHECK] unknown uv layer '{name}'"))?
            .clone();
        self.load_layer_into_faces(&layer);
        self.active_uv_layer = Some(name.to_string());
        Ok(())
    }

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

    pub fn uv_layer_data(&self, name: &str) -> Option<&Vec<Vec<[f32; 2]>>> {
        self.uv_layers.get(name)
    }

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

    pub fn transfer_uv_layout(
        &mut self,
        src: &PolyMesh,
        src_layer: Option<&str>,
        dst_name: &str,
        max_dist: f64,
    ) -> Result<usize, String> {
        Ok(self.transfer_uv_layout_report(src, src_layer, dst_name, max_dist)?.written)
    }

    pub fn transfer_uv_layout_report(
        &mut self,
        src: &PolyMesh,
        src_layer: Option<&str>,
        dst_name: &str,
        max_dist: f64,
    ) -> Result<UvTransferReport, String> {
        if dst_name.trim().is_empty() {
            return Err("[CHECK] transfer destination layer name is required".into());
        }
        if !max_dist.is_finite() || max_dist <= 0.0 {
            return Err(format!("[CHECK] transfer max_dist {max_dist} invalid"));
        }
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
            return Ok(UvTransferReport {
                written,
                failed: 0,
                total: written,
                first_failure: None,
            });
        }
        if src.faces.iter().any(|f| f.uvs.len() != f.verts.len()) {
            return Err("[CHECK] transfer: source mesh has incomplete UVs".into());
        }
        if src_layer.is_some()
            && (src_face_uvs.len() != src.faces.len()
                || src_face_uvs
                    .iter()
                    .zip(src.faces.iter())
                    .any(|(su, sf)| su.len() != sf.verts.len()))
        {
            return Err("[CHECK] transfer: source layer corner counts diverge".into());
        }
        let pos_key = |p: crate::core::math::Vec3| -> (i64, i64, i64) {
            (p.x.to_bits() as i64, p.y.to_bits() as i64, p.z.to_bits() as i64)
        };
        let mut layer_override: std::collections::HashMap<(usize, (i64, i64, i64)), [f32; 2]> =
            std::collections::HashMap::new();
        if src_layer.is_some() {
            for (fi, sf) in src.faces.iter().enumerate() {
                for (ci, &gv) in sf.verts.iter().enumerate() {
                    layer_override.insert((fi, pos_key(src.verts[gv])), src_face_uvs[fi][ci]);
                }
            }
        }
        let bvh = MeshBvh::build(src);
        let mut data: Vec<Vec<[f32; 2]>> = Vec::with_capacity(self.faces.len());
        let mut written = 0usize;
        let mut failed = 0usize;
        let mut first_failure: Option<(usize, usize)> = None;
        for (fi, f) in self.faces.iter().enumerate() {
            let mut face_uvs = Vec::with_capacity(f.verts.len());
            for (ci, &gv) in f.verts.iter().enumerate() {
                let p = self.verts[gv];
                match bvh.nearest_point(p, max_dist * max_dist) {
                    Some(cp) => {
                        let tri = bvh
                            .tri_by_id(cp.tri)
                            .ok_or_else(|| "[CHECK] transfer: BVH tri lookup failed".to_string())?;
                        let tuv: [[f32; 2]; 3] = std::array::from_fn(|k| {
                            layer_override
                                .get(&(tri.face, pos_key(tri.verts[k])))
                                .copied()
                                .unwrap_or(tri.uvs[k])
                        });
                        let w0 = (1.0 - cp.bary[0] - cp.bary[1]).clamp(0.0, 1.0);
                        face_uvs.push([
                            tuv[0][0] * w0 as f32 + tuv[1][0] * cp.bary[0] as f32
                                + tuv[2][0] * cp.bary[1] as f32,
                            tuv[0][1] * w0 as f32 + tuv[1][1] * cp.bary[0] as f32
                                + tuv[2][1] * cp.bary[1] as f32,
                        ]);
                        written += 1;
                    }
                    None => {
                        face_uvs.push([0.0, 0.0]);
                        failed += 1;
                        if first_failure.is_none() {
                            first_failure = Some((fi, ci));
                        }
                    }
                }
            }
            data.push(face_uvs);
        }
        self.uv_layers.insert(dst_name.to_string(), data.clone());
        self.load_layer_into_faces(&data);
        self.active_uv_layer = Some(dst_name.to_string());
        Ok(UvTransferReport {
            written,
            failed,
            total: written + failed,
            first_failure,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_sphere;
    use crate::core::uv::unwrap_lscm;

    #[test]
    fn kmot_mat4_udim_tile_formula_oracles() {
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

        let mut dst = make_sphere(1.0, 12, 9, 1);
        let src_layer = mesh.uv_layer_data("UV_Decal").unwrap().clone();
        let written = dst.transfer_uv_layout(&mesh, Some("UV_Decal"), "UVMap", 10.0).unwrap();
        assert_eq!(written, src_layer.iter().map(|v| v.len()).sum::<usize>());
        assert_eq!(dst.uv_layer_names(), vec!["UVMap".to_string()]);
        assert_eq!(dst.active_uv_layer_name(), Some("UVMap"));

        let mut coarse = make_sphere(1.0, 8, 6, 1);
        unwrap_lscm(&mut coarse, 66.0, 0.001).unwrap();
        let mut fine = make_sphere(1.0, 16, 12, 1);
        let written = fine.transfer_uv_layout(&coarse, None, "UVMap", 2.0).unwrap();
        assert!(written > 0, "cross-topology transfer must write corners");
        for f in &fine.faces {
            assert_eq!(f.uvs.len(), f.verts.len());
            assert!(f.uvs.iter().all(|uv| uv.iter().all(|c| c.is_finite())));
        }

        assert!(mesh.create_uv_layer("UV_Decal").unwrap_err().contains("[CHECK]"));
        assert!(mesh.set_active_uv_layer("nope").unwrap_err().contains("[CHECK]"));
        assert!(mesh.remove_uv_layer("nope").unwrap_err().contains("[CHECK]"));
    }

    fn plane_mesh(cols: usize) -> PolyMesh {
        let mut m = PolyMesh::new();
        for i in 0..=cols {
            m.add_vert(crate::core::math::Vec3::new(i as f64 * 2.0 / cols as f64, 0.0, 0.0));
        }
        for i in 0..=cols {
            m.add_vert(crate::core::math::Vec3::new(i as f64 * 2.0 / cols as f64, 1.0, 0.0));
        }
        for c in 0..cols {
            let a = c;
            let b = c + 1;
            let d = (cols + 1) + c;
            let e = (cols + 1) + c + 1;
            let mut f = crate::mesh::Face::new(smallvec::smallvec![a, b, e, d], 1, 1);
            let u0 = c as f32 / cols as f32;
            let u1 = (c + 1) as f32 / cols as f32;
            f.uvs = vec![[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]];
            m.faces.push(f);
        }
        m
    }

    #[test]
    fn uv_transfer_report_explicit_nonactive_layer_and_failures() {
        let mut src = plane_mesh(2);
        for f in src.faces.iter_mut() {
            for uv in f.uvs.iter_mut() {
                uv[0] *= 2.0;
            }
        }
        src.create_uv_layer("B").unwrap();
        for f in src.faces.iter_mut() {
            for uv in f.uvs.iter_mut() {
                uv[0] *= 0.5;
            }
        }
        src.create_uv_layer("A").unwrap();
        src.set_active_uv_layer("A").unwrap();
        assert_eq!(src.active_uv_layer_name(), Some("A"));

        let mut dst = plane_mesh(4);
        let report = dst
            .transfer_uv_layout_report(&src, Some("B"), "UVMap", 1.0)
            .unwrap();
        assert!(report.is_complete(), "report: {report:?}");
        assert_eq!(report.total, 16);
        assert_eq!(src.active_uv_layer_name(), Some("A"), "src active layer untouched");
        let last_u = dst.faces[3].uvs[2][0];
        assert!((last_u - 2.0).abs() < 1e-5, "non-active layer B must drive transfer, got u={last_u}");

        let mut far = plane_mesh(1);
        far.verts[0] = crate::core::math::Vec3::new(100.0, 0.0, 0.0);
        let report = far
            .transfer_uv_layout_report(&src, Some("B"), "UVMap", 0.25)
            .unwrap();
        assert!(!report.is_complete(), "report: {report:?}");
        assert!(report.failed >= 1, "report: {report:?}");
        assert_eq!(report.first_failure, Some((0, 0)), "report: {report:?}");
        assert_eq!(report.written + report.failed, report.total);
        assert_eq!(far.faces[0].uvs[0], [0.0, 0.0], "only the failed corner is the placeholder");
    }
}
