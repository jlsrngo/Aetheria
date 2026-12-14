//! Lookdev settings, viewport brush, baked materials, and state hashing.
use super::prelude::*;
use super::*;

/// Extended brush parameters for interactive viewport sculpting
/// (`UnifiedScene::apply_viewport_brush_ex`).
#[derive(Debug, Clone, Copy)]
pub struct ViewportSculptOptions {
    pub falloff: geometry::core::deform::SculptFalloff,
    pub cavity_automask: f64,
    pub cavity_invert: bool,
    pub dyntopo_max_edge: Option<f64>,
    pub dir: [f32; 3],
}

impl Default for ViewportSculptOptions {
    fn default() -> Self {
        Self {
            falloff: geometry::core::deform::SculptFalloff::WendlandC2,
            cavity_automask: 0.0,
            cavity_invert: false,
            dyntopo_max_edge: None,
            dir: [0.0, 0.0, 0.0],
        }
    }
}

fn parse_viewport_sculpt_mode(name: &str) -> Result<geometry::core::deform::SculptMode, String> {
    use geometry::core::deform::SculptMode;
    match name.trim().to_ascii_lowercase().as_str() {
        "inflate" => Ok(SculptMode::Inflate),
        "grab" => Ok(SculptMode::Grab),
        "pinch" => Ok(SculptMode::Pinch),
        "flatten" => Ok(SculptMode::Flatten),
        "crease" => Ok(SculptMode::Crease),
        "smooth" => Ok(SculptMode::Smooth),
        "clay_strips" | "claystrips" => Ok(SculptMode::ClayStrips),
        "layer" => Ok(SculptMode::Layer),
        "cloth_fold" | "clothfold" => Ok(SculptMode::ClothFold),
        "multiplane_scrape" | "multiplanescrape" | "scrape" => Ok(SculptMode::MultiplaneScrape),
        "snake_hook" | "snakehook" => Ok(SculptMode::SnakeHook),
        "thumb" => Ok(SculptMode::Thumb),
        "pose" => Ok(SculptMode::Pose),
        "slide_relax" | "sliderelax" => Ok(SculptMode::SlideRelax),
        "draw_sharp" | "drawsharp" => Ok(SculptMode::DrawSharp),
        "rotate" => Ok(SculptMode::Rotate),
        "boundary" => Ok(SculptMode::Boundary),
        "fill" => Ok(SculptMode::Fill),
        "draw" => Ok(SculptMode::Draw),
        "elastic_deform" | "elasticdeform" => Ok(SculptMode::ElasticDeform),
        "nudge" => Ok(SculptMode::Nudge),
        "mask" => Ok(SculptMode::Mask),
        "face_sets" | "facesets" => Ok(SculptMode::FaceSets),
        "clay" => Ok(SculptMode::Clay),
        "clay_thumb" | "claythumb" => Ok(SculptMode::ClayThumb),
        "topology_rake" | "topologyrake" => Ok(SculptMode::TopologyRake),
        "draw_vector_displacement" | "vector_displacement" => Ok(SculptMode::DrawVectorDisplacement),
        "enhance_details" | "enhancedetails" => Ok(SculptMode::EnhanceDetails),
        "multires_displacement_eraser" => Ok(SculptMode::MultiresDisplacementEraser),
        "multires_displacement_smear" => Ok(SculptMode::MultiresDisplacementSmear),
        "scene_project" | "sceneproject" => Ok(SculptMode::SceneProject),
        "smooth_mask" | "smoothmask" => Ok(SculptMode::SmoothMask),
        "surface_smooth" | "surfacesmooth" => Ok(SculptMode::SurfaceSmooth),
        "topology_slide" | "topologyslide" => Ok(SculptMode::TopologySlide),
        other => Err(format!("[CHECK] Unknown sculpt brush '{other}'")),
    }
}

impl UnifiedScene {
    /// Applies `NprV3Settings` (multi-light Point/Spot, IBL, PCSS, SSAO, Bloom, DoF, AgX) and selects `RenderProfile::NprV3`.
    pub fn set_lookdev_settings(&mut self, settings: NprV3Settings) {
        self.render_profile = Some(RenderProfile::NprV3);
        self.npr_v3_settings = Some(settings);
        self.datablocks.invalidate_frames();
    }

    /// Applies an interactive viewport brush (`sculpt`, `weight_paint`, or `texture_paint`)
    /// at a Studio Y-up 3D hit point directly on the authoritative Rust scene data.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_viewport_brush(
        &mut self,
        entity_id: &str,
        mode: &str,
        hit_point_yup: [f32; 3],
        radius: f32,
        strength: f32,
        color: Option<[f32; 3]>,
        sculpt_kind: Option<&str>,
        bone_name: Option<&str>,
    ) -> Result<(), String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] apply_viewport_brush: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        // Convert Studio Y-up [x, y, z] -> Forma Z-up [x, -z, y]
        let center_zup = geometry::core::math::Vec3::new(
            hit_point_yup[0] as f64,
            -(hit_point_yup[2] as f64),
            hit_point_yup[1] as f64,
        );
        let rad = (radius as f64).clamp(0.01, 2.0);
        let strn = (strength as f64).clamp(0.01, 1.0);

        match mode.trim().to_ascii_lowercase().as_str() {
            "sculpt" => self.apply_viewport_brush_ex(
                entity_id,
                mode,
                hit_point_yup,
                radius,
                strength,
                color,
                sculpt_kind,
                bone_name,
                ViewportSculptOptions::default(),
            ),
            "weight_paint" => {
                let poly = self.effective_poly_part(entity_id)?;
                let rig = self
                    .rig
                    .as_mut()
                    .ok_or_else(|| "[CHECK] weight_paint: scene has no RigSystem".to_string())?;
                let binding = rig.bindings.get_mut(&forma_part).ok_or_else(|| {
                    format!("[CHECK] weight_paint: entity '{entity_id}' has no skin binding")
                })?;
                if binding.bone_names.is_empty() {
                    return Err("[CHECK] weight_paint: binding has no bones".to_string());
                }
                let target_bone_idx = if let Some(bname) = bone_name {
                    if let Some(pos) = binding.bone_names.iter().position(|b| b == bname) {
                        pos
                    } else if rig.skeleton.bones.contains_key(bname) {
                        binding.bone_names.push(bname.to_string());
                        binding.bone_names.len() - 1
                    } else {
                        return Err(format!("[CHECK] weight_paint: bone '{bname}' not found in skeleton"));
                    }
                } else {
                    // Choose nearest bound bone centroid in Forma Z-up
                    let hp = glam::Vec3::new(
                        center_zup.x as f32,
                        center_zup.y as f32,
                        center_zup.z as f32,
                    );
                    binding
                        .bone_names
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            let da = rig
                                .skeleton
                                .bones
                                .get(*a)
                                .map(|bn| ((bn.head + bn.tail) * 0.5).distance_squared(hp))
                                .unwrap_or(f32::MAX);
                            let db = rig
                                .skeleton
                                .bones
                                .get(*b)
                                .map(|bn| ((bn.head + bn.tail) * 0.5).distance_squared(hp))
                                .unwrap_or(f32::MAX);
                            da.total_cmp(&db)
                        })
                        .map(|(i, _)| i)
                        .unwrap_or(0)
                };
                for (vi, v) in poly.verts.iter().enumerate() {
                    let dist = (*v - center_zup).len();
                    if dist >= rad || vi >= binding.vertex_weights.len() {
                        continue;
                    }
                    let u = dist / rad;
                    let falloff = ((1.0 - u).powi(2) * (1.0 + 2.0 * u) * strn * 0.5) as f32;
                    let vw = &mut binding.vertex_weights[vi];
                    let mut existing_slot = None;
                    for slot in 0..4 {
                        if vw.bones[slot] == target_bone_idx && vw.weights[slot] > 0.0 {
                            existing_slot = Some(slot);
                            break;
                        }
                    }
                    let slot = existing_slot.unwrap_or_else(|| {
                        let mut min_i = 0usize;
                        for s in 1..4 {
                            if vw.weights[s] < vw.weights[min_i] {
                                min_i = s;
                            }
                        }
                        vw.bones[min_i] = target_bone_idx;
                        min_i
                    });
                    vw.weights[slot] = (vw.weights[slot] + falloff).clamp(0.0, 1.0);
                    let sum: f32 = vw.weights.iter().sum();
                    if sum > 1e-6 {
                        for w in &mut vw.weights {
                            *w /= sum;
                        }
                    }
                }
                self.depsgraph.mark_rig_dirty();
                self.depsgraph.mark_part_rig_clean(entity_id);
                self.datablocks.invalidate_frames();
                Ok(())
            }
            "texture_paint" => {
                let base_poly = self.session.get_poly_part(&forma_part)?;
                let base_missing_uvs = base_poly.faces.is_empty()
                    || base_poly
                        .faces
                        .iter()
                        .any(|f| f.uvs.is_empty() || f.uvs.len() != f.verts.len());
                if base_missing_uvs {
                    let mut unwrapped = (*base_poly).clone();
                    let _ = geometry::core::uv::unwrap_lscm(&mut unwrapped, 45.0, 0.015);
                    self.session.set_poly_part(&forma_part, unwrapped)?;
                }
                let mut poly = (*self.effective_poly_part(entity_id)?).clone();
                let eff_missing_uvs = poly.faces.is_empty()
                    || poly
                        .faces
                        .iter()
                        .any(|f| f.uvs.is_empty() || f.uvs.len() != f.verts.len());
                if eff_missing_uvs {
                    let _ = geometry::core::uv::unwrap_lscm(&mut poly, 45.0, 0.015);
                }
                if !self.baked_materials.contains_key(entity_id) && self.material_system.is_some() {
                    let _ = self.bake_materials();
                }
                let rgb = color.unwrap_or([0.92, 0.28, 0.24]);
                let brush_rgba = [
                    (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    255u8,
                ];
                let (mut maps, toon_ov) = self
                    .baked_materials
                    .get(entity_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        let base = poly
                            .materials
                            .first()
                            .map(|m| m.color)
                            .unwrap_or([0.8, 0.8, 0.8, 1.0]);
                        let w = 256u32;
                        let h = 256u32;
                        let mut albedo_px = Vec::with_capacity((w * h * 4) as usize);
                        let mut norm_px = Vec::with_capacity((w * h * 4) as usize);
                        let mut orm_px = Vec::with_capacity((w * h * 4) as usize);
                        for _ in 0..(w * h) {
                            albedo_px.extend_from_slice(&[
                                (base[0].clamp(0.0, 1.0) * 255.0) as u8,
                                (base[1].clamp(0.0, 1.0) * 255.0) as u8,
                                (base[2].clamp(0.0, 1.0) * 255.0) as u8,
                                255,
                            ]);
                            norm_px.extend_from_slice(&[128, 128, 255, 255]);
                            orm_px.extend_from_slice(&[255, 140, 12, 255]);
                        }
                        (
                            BakedMaterialMaps {
                                albedo: material::TextureRgba {
                                    width: w,
                                    height: h,
                                    pixels: albedo_px,
                                },
                                normal: material::TextureRgba {
                                    width: w,
                                    height: h,
                                    pixels: norm_px,
                                },
                                orm: material::TextureRgba {
                                    width: w,
                                    height: h,
                                    pixels: orm_px,
                                },
                                emissive: None,
                                height_map: None,
                                ao_map: None,
                                opacity_map: None,
                                thickness_map: None,
                                bent_normal: None,
                                position_map: None,
                                id_map: None,
                                width: w,
                                height: h,
                                target_texels_per_meter: 512.0,
                                corner_tangents: Vec::new(),
                                surface_lobes: None,
                            },
                            None,
                        )
                    });

                let w = maps.albedo.width as usize;
                let h = maps.albedo.height as usize;
                if w > 0 && h > 0 {
                    let texel_rad = ((rad * 180.0).round() as isize).clamp(2, 48);
                    let alpha = strn.clamp(0.05, 1.0) as f32;
                    for f in &poly.faces {
                        if f.verts.is_empty() || f.uvs.len() != f.verts.len() {
                            continue;
                        }
                        let mut centroid = geometry::core::math::Vec3::ZERO;
                        for &vi in &f.verts {
                            if let Some(vp) = poly.verts.get(vi) {
                                centroid = centroid + *vp;
                            }
                        }
                        centroid = centroid * (1.0 / f.verts.len() as f64);
                        let dist = (centroid - center_zup).len();
                        if dist > rad {
                            continue;
                        }
                        let falloff =
                            (((1.0 - dist / rad).powi(2)) as f32 * alpha).clamp(0.0, 1.0);
                        let mut uv_c = [0.0f64; 2];
                        for uv in &f.uvs {
                            uv_c[0] += uv[0] as f64;
                            uv_c[1] += uv[1] as f64;
                        }
                        uv_c[0] /= f.uvs.len() as f64;
                        uv_c[1] /= f.uvs.len() as f64;
                        let cx = (uv_c[0].rem_euclid(1.0) * w as f64) as isize;
                        let cy = ((1.0 - uv_c[1].rem_euclid(1.0)) * h as f64) as isize;
                        for dy in -texel_rad..=texel_rad {
                            let py = cy + dy;
                            if py < 0 || py >= h as isize {
                                continue;
                            }
                            for dx in -texel_rad..=texel_rad {
                                let px = cx + dx;
                                if px < 0 || px >= w as isize {
                                    continue;
                                }
                                let r2 = (dx * dx + dy * dy) as f32 / (texel_rad * texel_rad) as f32;
                                if r2 > 1.0 {
                                    continue;
                                }
                                let a = falloff * (1.0 - r2);
                                let idx = ((py as usize) * w + (px as usize)) * 4;
                                for c in 0..3 {
                                    let dst = maps.albedo.pixels[idx + c] as f32;
                                    let src = brush_rgba[c] as f32;
                                    maps.albedo.pixels[idx + c] =
                                        (dst + (src - dst) * a).round().clamp(0.0, 255.0) as u8;
                                }
                            }
                        }
                    }
                }
                self.depsgraph.mark_material_dirty();
                self.set_part_baked_material(entity_id, maps, toon_ov);
                Ok(())
            }
            other => Err(format!(
                "[CHECK] Unknown viewport brush mode '{other}'. Use sculpt | weight_paint | texture_paint."
            )),
        }
    }

    /// Extended interactive viewport brush with explicit `SculptFalloff`,
    /// cavity automasking, directional grab vector, optional local dyntopo
    /// retessellation, and all 34 `SculptMode` brushes.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_viewport_brush_ex(
        &mut self,
        entity_id: &str,
        mode: &str,
        hit_point_yup: [f32; 3],
        radius: f32,
        strength: f32,
        color: Option<[f32; 3]>,
        sculpt_kind: Option<&str>,
        bone_name: Option<&str>,
        opts: ViewportSculptOptions,
    ) -> Result<(), String> {
        if !mode.trim().eq_ignore_ascii_case("sculpt") {
            return self.apply_viewport_brush(
                entity_id,
                mode,
                hit_point_yup,
                radius,
                strength,
                color,
                sculpt_kind,
                bone_name,
            );
        }
        let (forma_part, current_rev) = {
            let ent = self.entities.get(entity_id).ok_or_else(|| {
                format!("[CHECK] apply_viewport_brush_ex: unknown entity '{entity_id}'")
            })?;
            (ent.forma_part.clone(), ent.mesh_revision)
        };
        let center_zup = geometry::core::math::Vec3::new(
            hit_point_yup[0] as f64,
            -(hit_point_yup[2] as f64),
            hit_point_yup[1] as f64,
        );
        let dir_zup = geometry::core::math::Vec3::new(
            opts.dir[0] as f64,
            -(opts.dir[2] as f64),
            opts.dir[1] as f64,
        );
        let rad = (radius as f64).clamp(0.01, 2.0);
        let strn = (strength as f64).clamp(0.01, 1.0);
        let sm = parse_viewport_sculpt_mode(sculpt_kind.unwrap_or("inflate"))?;
        let op_id = (current_rev as u32).saturating_add(7);
        let disp = if matches!(sm, geometry::core::deform::SculptMode::Smooth) {
            (strn * 3.0).ceil()
        } else {
            strn * 0.035
        };
        let params = geometry::core::deform::SculptParams {
            falloff: opts.falloff,
            mask: None,
            restrict_seed: None,
            cavity_automask: opts.cavity_automask,
            cavity_invert: opts.cavity_invert,
            ..Default::default()
        };
        let sculpted = if let Some(max_edge_length) = opts.dyntopo_max_edge {
            self.sculpt_sessions.remove(entity_id);
            let base_arc = self.session.get_poly_part(&forma_part)?;
            let settings = geometry::core::dyntopo::DyntopoSettings {
                max_edge_length: max_edge_length.max(1e-4),
                voxel_size: (max_edge_length * 0.7).max(1e-4),
            };
            let (retess, _changed) = geometry::core::dyntopo::dyntopo_retessellate_local(
                &base_arc,
                center_zup,
                rad,
                &settings,
                op_id,
            )?;
            geometry::core::deform::deform_sculpt_ex(
                &retess, sm, center_zup, rad, disp, dir_zup, 0, params, op_id,
            )?
        } else {
            let needs_rebuild = self
                .sculpt_sessions
                .get(entity_id)
                .map(|(rev, _)| *rev != current_rev)
                .unwrap_or(true);
            if needs_rebuild {
                let base_arc = self.session.get_poly_part(&forma_part)?;
                let session =
                    geometry::core::deform::SculptSession::new((*base_arc).clone(), 0.0);
                self.sculpt_sessions
                    .insert(entity_id.to_string(), (current_rev, session));
            }
            // Audit B4: localized dabs return a vertex delta and update the
            // Forma store in place (no full PolyMesh clone per dab);
            // wholesale modes keep the full-clone path below.
            let mut wholesale: Option<geometry::core::PolyMesh> = None;
            let mut delta: Option<Vec<(usize, geometry::core::math::Vec3)>> = None;
            {
                let (_, session) = self
                    .sculpt_sessions
                    .get_mut(entity_id)
                    .ok_or_else(|| "[CHECK] missing sculpt session entry".to_string())?;
                let (_moved, d) =
                    session.apply_dab_delta(sm, center_zup, rad, disp, dir_zup, params, op_id)?;
                match d {
                    Some(deltas) => delta = Some(deltas),
                    None => wholesale = Some(session.mesh().clone()),
                }
            }
            if let Some(deltas) = delta {
                self.session.update_poly_verts(&forma_part, &deltas)?;
                let arc = self.session.get_poly_part(&forma_part)?;
                let new_hash = mesh_deterministic_hash(&arc);
                let new_bounds = poly_bbox(&arc);
                let has_uvs = poly_has_uvs(&arc);
                if let Some(ent) = self.entities.get_mut(entity_id) {
                    ent.mesh_revision = ent.mesh_revision.saturating_add(1);
                    ent.bounds = new_bounds;
                }
                let _changed = self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
                if has_uvs {
                    self.depsgraph.mark_part_uv_clean(entity_id, new_hash, false);
                }
                self.datablocks.invalidate_entity_materials(entity_id);
                self.datablocks.invalidate_frames();
                if let (Some(new_rev), Some((cached_rev, _))) = (
                    self.entities.get(entity_id).map(|e| e.mesh_revision),
                    self.sculpt_sessions.get_mut(entity_id),
                ) {
                    *cached_rev = new_rev;
                }
                return Ok(());
            }
            wholesale.expect("delta-or-wholesale sculpt result")
        };
        let _ = self.update_part_geometry(entity_id, sculpted)?;
        if opts.dyntopo_max_edge.is_none() {
            if let (Some(new_rev), Some((cached_rev, _))) = (
                self.entities.get(entity_id).map(|e| e.mesh_revision),
                self.sculpt_sessions.get_mut(entity_id),
            ) {
                *cached_rev = new_rev;
            }
        }
        Ok(())
    }

    /// Landmark-guided quad retopology for an entity's authoritative Forma mesh.
    /// Converts Studio Y-up curve polylines into Forma Z-up before invoking `hullyeah_quadrify_with_landmarks_forma`.
    pub fn retopologize_entity_with_landmarks(
        &mut self,
        entity_id: &str,
        landmark_curves_yup: &[Vec<[f32; 3]>],
        max_angle_deg: f64,
        retopo: bool,
    ) -> Result<usize, String> {
        let (forma_part, rev) = {
            let ent = self.entities.get(entity_id).ok_or_else(|| {
                format!("[CHECK] retopologize_entity_with_landmarks: unknown entity '{entity_id}'")
            })?;
            (ent.forma_part.clone(), ent.mesh_revision)
        };
        let poly = self.session.get_poly_part(&forma_part)?;
        let curves_zup: Vec<Vec<geometry::core::math::Vec3>> = landmark_curves_yup
            .iter()
            .map(|c| {
                c.iter()
                    .map(|p| {
                        geometry::core::math::Vec3::new(p[0] as f64, -(p[2] as f64), p[1] as f64)
                    })
                    .collect()
            })
            .collect();
        let (quad_mesh, report) =
            crate::bridges::hullyeah_bridge::hullyeah_quadrify_with_landmarks_forma(
                &poly,
                &curves_zup,
                max_angle_deg,
                retopo,
                (rev as u32).saturating_add(11),
            )?;
        self.sculpt_sessions.remove(entity_id);
        let _ = self.update_part_geometry(entity_id, quad_mesh)?;
        Ok(report.quads.len())
    }

    /// Extracts one or more face-set IDs from `source_entity_id` and registers the result
    /// as a standalone Studio entity `target_entity_id`. Returns the extracted face count.
    pub fn extract_entity_face_set_as_part(
        &mut self,
        source_entity_id: &str,
        target_entity_id: &str,
        set_ids: &[u32],
    ) -> Result<usize, String> {
        let extracted = self.extract_entity_face_set(source_entity_id, set_ids)?;
        let face_count = extracted.faces.len();
        self.insert_fx_poly_part(target_entity_id, "extracted_face_set", extracted)?;
        Ok(face_count)
    }

    /// Extracts one or more connected face sets from an entity's authoritative
    /// Forma mesh (`geometry::core::deform::extract_face_sets`).
    pub fn extract_entity_face_set(
        &self,
        entity_id: &str,
        set_ids: &[u32],
    ) -> Result<geometry::core::PolyMesh, String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| {
                format!("[CHECK] extract_entity_face_set: unknown entity '{entity_id}'")
            })?
            .forma_part
            .clone();
        let poly = self.session.get_poly_part(&forma_part)?;
        geometry::core::deform::extract_face_sets(&poly, set_ids)
    }

    /// Updates editable per-bone keyframes and invalidates ONLY Pose/Frame evaluation
    /// (never touching Geometry, UV, Rig bindings, or baked Materials).
    pub fn set_bone_keyframes(&mut self, keyframes: Vec<BoneKeyframe>) {
        self.bone_keyframes = keyframes;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Stores a freshly baked per-entity material into both `baked_materials` and the shared
    /// `DatablockStore`, marking ONLY that entity's material node clean.
    pub fn set_part_baked_material(
        &mut self,
        entity_id: &str,
        maps: BakedMaterialMaps,
        toon_override: Option<ToonOverride>,
    ) {
        if self.entities.contains_key(entity_id) {
            if let Ok(poly) = self.effective_poly_part(entity_id) {
                let geom_hash = mesh_deterministic_hash(&poly);
                let key = MaterialDatablockKey {
                    entity_id: entity_id.to_string(),
                    geom_hash,
                    mat_rev: self.depsgraph.revisions().mat_rev,
                    style_hash: self.compute_style_bake_hash(),
                };
                self.datablocks.insert_material(
                    key,
                    Arc::new(BakedMaterialDatablock {
                        maps: maps.clone(),
                        toon_override,
                    }),
                );
                self.depsgraph
                    .mark_part_material_clean(entity_id, geom_hash);
            }
        }
        self.baked_materials
            .insert(entity_id.to_string(), (maps, toon_override));
    }

    pub(crate) fn compute_style_bake_hash(&self) -> u64 {
        let mut h = DeterministicHasher::new();
        if let Some(ref fl) = self.face_look {
            h.write_u64(1);
            let encoded = serde_json::to_string(fl).unwrap_or_default();
            h.write_str(&encoded);
        } else {
            h.write_u64(0);
        }
        h.finish()
    }

    pub(crate) fn compute_frame_state_hash(&self) -> u64 {
        let mut h = DeterministicHasher::new();
        let rev = self.depsgraph.revisions();
        h.write_u64(rev.geom_rev);
        h.write_u64(rev.rig_rev);
        h.write_u64(rev.pose_rev);
        h.write_u64(self.entities.len() as u64);
        for ent in self.entities.values() {
            h.write_u64(ent.mesh_revision);
        }
        h.write_u64(self.bone_keyframes.len() as u64);
        for kf in &self.bone_keyframes {
            h.write_str(&kf.bone);
            h.write_f32(kf.time_s);
            for r in kf.rotation_deg {
                h.write_f32(r);
            }
            if let Some(p) = kf.position_offset {
                h.write_u64(1);
                for v in p {
                    h.write_f32(v);
                }
            } else {
                h.write_u64(0);
            }
            if let Some(ref e) = kf.ease {
                h.write_str(e);
            }
        }
        if let Some(ref ch) = self.jolt_character {
            h.write_u64(1);
            h.write_f32(ch.position.x);
            h.write_f32(ch.position.y);
            h.write_f32(ch.position.z);
            h.write_f32(ch.foot_y());
            h.write_u64(match ch.ground_state {
                GroundState::OnGround => 1,
                GroundState::OnSteepGround => 2,
                GroundState::InAir => 3,
            });
        } else {
            h.write_u64(0);
        }
        if let (Some(ref rag), Some(ref jw)) = (&self.jolt_ragdoll, &self.jolt_world) {
            h.write_u64(1);
            for (bname, &bid) in &rag.bone_bodies {
                h.write_str(bname);
                if let Some(body) = jw.bodies.get(&bid) {
                    h.write_f32(body.position.x);
                    h.write_f32(body.position.y);
                    h.write_f32(body.position.z);
                    h.write_f32(body.rotation.x);
                    h.write_f32(body.rotation.y);
                    h.write_f32(body.rotation.z);
                    h.write_f32(body.rotation.w);
                }
            }
        } else {
            h.write_u64(0);
        }
        h.write_f32(self.last_cloth_time_s);
        h.write_u64(self.active_cloths.len() as u64);
        for (cid, sb) in &self.active_cloths {
            h.write_str(cid);
            h.write_u64(sb.positions.len() as u64);
            if let Some(first) = sb.positions.first() {
                h.write_f32(first[0]);
                h.write_f32(first[1]);
                h.write_f32(first[2]);
            }
            if let Some(last) = sb.positions.last() {
                h.write_f32(last[0]);
                h.write_f32(last[1]);
                h.write_f32(last[2]);
            }
        }
        h.write_u64(self.modifier_stacks.len() as u64);
        for (eid, stack) in &self.modifier_stacks {
            h.write_str(eid);
            h.write_u64(stack.modifiers.len() as u64);
            for m in &stack.modifiers {
                h.write_str(&m.id);
                h.write_u64(u64::from(m.enabled));
                if let Ok(kind_json) = serde_json::to_string(&m.kind) {
                    h.write_str(&kind_json);
                }
            }
        }
        if let Some(ref rig) = self.rig {
            h.write_u64(rig.shape_keys.len() as u64);
            for (part, bank) in &rig.shape_keys {
                h.write_str(part);
                h.write_u64(bank.targets.len() as u64);
                for (tname, tgt) in &bank.targets {
                    h.write_str(tname);
                    h.write_f32(tgt.weight);
                }
                h.write_u64(bank.pose_drivers.len() as u64);
            }
        } else {
            h.write_u64(0);
        }
        h.write_u64(self.lipsync_rms_track.len() as u64);
        h.write_f32(self.lipsync_smile_bias);
        for &(lt, lr) in &self.lipsync_rms_track {
            h.write_f32(lt);
            h.write_f32(lr);
        }
        h.finish()
    }
}
