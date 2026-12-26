use super::*;

impl PolyMesh {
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
        if offset == 0 && face_offset == 0 {
            self.smooth_angle_deg = other.smooth_angle_deg;
            self.weighted_normals = other.weighted_normals;
        } else if let (Some(a), Some(b)) = (self.smooth_angle_deg, other.smooth_angle_deg) {
            self.smooth_angle_deg = Some(a.max(b));
            self.weighted_normals |= other.weighted_normals;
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
