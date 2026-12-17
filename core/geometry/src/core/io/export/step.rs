//! Faceted STEP (.step/.stp) export via analytic B-Rep STEP lifting.
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::units::Unit;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Export a PolyMesh to faceted ISO 10303-21 STEP (AP214) bytes (watertight planar-face solid;
/// no analytic cylindrical/NURBS surfaces).
pub fn write_step_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    write_step_bytes_with_unit(mesh, Unit::Meter)
}

/// STEP `#9` LENGTH_UNIT entity (plus helper entities `#14..#17` for non-SI units such as inches).
/// Metric units use `SI_UNIT` with an SI prefix; imperial units use `CONVERSION_BASED_UNIT`
/// defined against millimetres.
fn step_length_unit_entities(unit: Unit) -> String {
    let si = |prefix: &str| format!("#9=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT({prefix},.METRE.));\n");
    let imperial = |name: &str, mm: &str| {
        format!(
            "#9=(CONVERSION_BASED_UNIT('{name}',#14)LENGTH_UNIT()NAMED_UNIT(#15));\n\
             #14=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE({mm}),#16);\n\
             #15=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
             #16=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n"
        )
    };
    match unit {
        Unit::Meter => si("$"),
        Unit::Centimeter => si(".CENTI."),
        Unit::Millimeter => si(".MILLI."),
        Unit::Micrometer => si(".MICRO."),
        Unit::Inch => imperial("INCH", "25.4"),
        Unit::Foot => imperial("FOOT", "304.8"),
    }
}

fn step_escape_str(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\'' || c.is_control() { '_' } else { c })
        .collect()
}

/// Connected outer shells become solids; an inward shell belongs to the smallest
/// outer shell that contains it. The signed volume is computed about a local
/// origin so translating a small solid does not change its classification.
struct StepShell {
    faces: Vec<usize>,
    bounds: crate::math::Aabb,
    volume: f64,
    is_open: bool,
}

impl StepShell {
    fn new(mesh: &PolyMesh, faces: Vec<usize>) -> Self {
        let mut bounds = crate::math::Aabb::empty();
        let mut volume = 0.0;
        let mut edge_counts: std::collections::HashMap<(usize, usize), usize> =
            std::collections::HashMap::new();
        let origin = faces
            .iter()
            .find_map(|&fi| mesh.faces[fi].verts.first())
            .map_or(Vec3::ZERO, |&vi| mesh.verts[vi]);
        for &fi in &faces {
            let fv = &mesh.faces[fi].verts;
            for i in 0..fv.len() {
                let a = fv[i];
                let b = fv[(i + 1) % fv.len()];
                let key = if a <= b { (a, b) } else { (b, a) };
                *edge_counts.entry(key).or_insert(0) += 1;
            }
            for [a, b, c] in mesh.triangulate_face(fi) {
                let [a, b, c] = [a, b, c].map(|vi| mesh.verts[vi]);
                for p in [a, b, c] {
                    bounds.include(p);
                }
                volume += (a - origin).dot((b - origin).cross(c - origin)) / 6.0;
            }
        }
        let is_open = edge_counts.values().any(|&c| c != 2);
        Self {
            faces,
            bounds,
            volume,
            is_open,
        }
    }

    fn contains(&self, mesh: &PolyMesh, p: Vec3) -> bool {
        self.bounds
            .overlaps(&crate::math::Aabb { min: p, max: p }, 0.0)
            && crate::spatial::point_inside_triangles(
                self.faces
                    .iter()
                    .flat_map(|&fi| mesh.triangulate_face(fi))
                    .map(|indices| indices.map(|i| mesh.verts[i])),
                p,
            )
    }
}

fn extract_shell_submesh(mesh: &PolyMesh, face_indices: &[usize]) -> PolyMesh {
    let mut sub = PolyMesh::new();
    sub.materials = mesh.materials.clone();
    sub.surfaces = mesh.surfaces.clone();
    sub.smooth_angle_deg = mesh.smooth_angle_deg;
    sub.weighted_normals = mesh.weighted_normals;
    let mut vmap = std::collections::HashMap::new();
    for &fi in face_indices {
        let f = &mesh.faces[fi];
        let mut nf = f.clone();
        for vi in &mut nf.verts {
            let next_idx = sub.verts.len();
            let mapped = *vmap.entry(*vi).or_insert_with(|| {
                sub.verts.push(mesh.verts[*vi]);
                next_idx
            });
            *vi = mapped;
        }
        sub.faces.push(nf);
    }
    sub
}

fn append_step_solids(
    mesh: &PolyMesh,
    solid_name: &str,
    s: &mut String,
    next_id: &mut usize,
    allow_open: bool,
) -> Result<Vec<crate::step_brep::StepSolidInfo>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Ok(Vec::new());
    }
    let shells: Vec<_> = crate::boolean::connected_face_groups(mesh)
        .into_iter()
        .map(|faces| StepShell::new(mesh, faces))
        .collect();
    if shells.len() == 1 && !shells[0].is_open && shells[0].volume > 0.0 {
        if let Some(info) =
            crate::step_brep::append_analytic_step_solid(mesh, solid_name, s, next_id)
        {
            return Ok(vec![info]);
        }
    } else if shells.len() > 1 && shells.iter().all(|sh| !sh.is_open && sh.volume > 0.0) {
        let saved_len = s.len();
        let saved_id = *next_id;
        let mut lifted = Vec::with_capacity(shells.len());
        let mut all_ok = true;
        for sh in &shells {
            let sub = extract_shell_submesh(mesh, &sh.faces);
            if let Some(info) =
                crate::step_brep::append_analytic_step_solid(&sub, solid_name, s, next_id)
            {
                lifted.push(info);
            } else {
                all_ok = false;
                break;
            }
        }
        if all_ok && !lifted.is_empty() {
            return Ok(lifted);
        }
        s.truncate(saved_len);
        *next_id = saved_id;
    }
    let mut alloc = || {
        let id = *next_id;
        *next_id += 1;
        id
    };

    let mut vp_ids = Vec::with_capacity(mesh.verts.len());
    let mut cp_ids = Vec::with_capacity(mesh.verts.len());
    for v in &mesh.verts {
        let cpid = alloc();
        let vpid = alloc();
        s.push_str(&format!(
            "#{cpid}=CARTESIAN_POINT('',({:.8},{:.8},{:.8}));\n",
            v.x, v.y, v.z
        ));
        s.push_str(&format!("#{vpid}=VERTEX_POINT('',#{cpid});\n"));
        cp_ids.push(cpid);
        vp_ids.push(vpid);
    }

    let mut planar_faces: Vec<(usize, Vec<usize>, u16)> = Vec::with_capacity(mesh.faces.len());
    for (shell_id, shell) in shells.iter().enumerate() {
        for &fi in &shell.faces {
            let f = &mesh.faces[fi];
            let n = f.verts.len();
            if n < 3 {
                continue;
            }
            if n == 3 {
                planar_faces.push((shell_id, f.verts.to_vec(), f.mat_id));
                continue;
            }
            let fnrm = mesh.face_normal(fi);
            let p0 = mesh.verts[f.verts[0]];
            let max_dev = f.verts[1..]
                .iter()
                .map(|&vi| (mesh.verts[vi] - p0).dot(fnrm).abs())
                .fold(0.0_f64, f64::max);
            if fnrm.len_sq() >= 0.5 && max_dev <= 1e-6 {
                planar_faces.push((shell_id, f.verts.to_vec(), f.mat_id));
            } else {
                for [a, b, c] in mesh.triangulate_face(fi) {
                    planar_faces.push((shell_id, vec![a, b, c], f.mat_id));
                }
            }
        }
    }

    let mut edge_map: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
    for (_, fv, _) in &planar_faces {
        let n = fv.len();
        for i in 0..n {
            let u = fv[i];
            let v = fv[(i + 1) % n];
            if u == v {
                continue;
            }
            let key = if u < v { (u, v) } else { (v, u) };
            let diff = mesh.verts[key.1] - mesh.verts[key.0];
            if diff.len_sq() <= 1e-18 {
                continue;
            }
            edge_map.entry(key).or_insert_with(|| {
                let d = diff.normalized();
                let dir_id = alloc();
                let vec_id = alloc();
                let line_id = alloc();
                let ec_id = alloc();
                s.push_str(&format!(
                    "#{dir_id}=DIRECTION('',({:.8},{:.8},{:.8}));\n",
                    d.x, d.y, d.z
                ));
                s.push_str(&format!("#{vec_id}=VECTOR('',#{dir_id},1.0);\n"));
                s.push_str(&format!(
                    "#{line_id}=LINE('',#{},#{vec_id});\n",
                    cp_ids[key.0]
                ));
                s.push_str(&format!(
                    "#{ec_id}=EDGE_CURVE('',#{},#{},#{line_id},.T.);\n",
                    vp_ids[key.0], vp_ids[key.1]
                ));
                ec_id
            });
        }
    }

    let mut face_ids = vec![Vec::new(); shells.len()];
    let mut shell_face_mats: Vec<Vec<(usize, u16)>> = vec![Vec::new(); shells.len()];
    for (shell_id, fv, mat_id) in &mut planar_faces {
        // STEP voids reference an outward closed shell with reversed orientation.
        if !shells[*shell_id].is_open && shells[*shell_id].volume < 0.0 {
            fv.reverse();
        }
        let n = fv.len();
        if n < 3 {
            continue;
        }
        let v0 = mesh.verts[fv[0]];
        let mut nsum = Vec3::ZERO;
        for k in 1..(n - 1) {
            nsum += (mesh.verts[fv[k]] - v0).cross(mesh.verts[fv[k + 1]] - v0);
        }
        let fnrm = nsum.normalized();
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let mut ref_dir = None;
        for i in 0..n {
            let edge = mesh.verts[fv[(i + 1) % n]] - mesh.verts[fv[i]];
            let ortho = edge - fnrm * edge.dot(fnrm);
            if ortho.len_sq() > 1e-20 {
                ref_dir = Some(ortho.normalized());
                break;
            }
        }
        let ref_dir = ref_dir.unwrap_or_else(|| {
            let fallback = if fnrm.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
            fnrm.cross(fallback).normalized()
        });
        let mut oe_ids = Vec::with_capacity(n);
        for i in 0..n {
            let u = fv[i];
            let v = fv[(i + 1) % n];
            if u == v {
                continue;
            }
            let (key, same_sense) = if u < v {
                ((u, v), ".T.")
            } else {
                ((v, u), ".F.")
            };
            let Some(&ec_id) = edge_map.get(&key) else {
                continue;
            };
            let oe_id = alloc();
            s.push_str(&format!(
                "#{oe_id}=ORIENTED_EDGE('',*,*,#{ec_id},{same_sense});\n"
            ));
            oe_ids.push(oe_id);
        }
        if oe_ids.len() < 3 {
            continue;
        }
        let el_id = alloc();
        let oe_list: Vec<String> = oe_ids.iter().map(|id| format!("#{id}")).collect();
        s.push_str(&format!(
            "#{el_id}=EDGE_LOOP('',({}));\n",
            oe_list.join(",")
        ));
        let fb_id = alloc();
        s.push_str(&format!("#{fb_id}=FACE_OUTER_BOUND('',#{el_id},.T.);\n"));
        let n_dir = alloc();
        let r_dir = alloc();
        let ax_id = alloc();
        let pl_id = alloc();
        let af_id = alloc();
        s.push_str(&format!(
            "#{n_dir}=DIRECTION('',({:.8},{:.8},{:.8}));\n",
            fnrm.x, fnrm.y, fnrm.z
        ));
        s.push_str(&format!(
            "#{r_dir}=DIRECTION('',({:.8},{:.8},{:.8}));\n",
            ref_dir.x, ref_dir.y, ref_dir.z
        ));
        s.push_str(&format!(
            "#{ax_id}=AXIS2_PLACEMENT_3D('',#{},#{n_dir},#{r_dir});\n",
            cp_ids[fv[0]]
        ));
        s.push_str(&format!("#{pl_id}=PLANE('',#{ax_id});\n"));
        s.push_str(&format!(
            "#{af_id}=ADVANCED_FACE('',(#{fb_id}),#{pl_id},.T.);\n"
        ));
        face_ids[*shell_id].push(af_id);
        shell_face_mats[*shell_id].push((af_id, *mat_id));
    }

    let mut shell_ids = Vec::with_capacity(shells.len());
    for (i, faces) in face_ids.iter().enumerate() {
        if faces.is_empty() {
            return Err(format!("empty STEP shell in '{solid_name}'"));
        }
        let id = alloc();
        let refs: Vec<_> = faces.iter().map(|f| format!("#{f}")).collect();
        if shells[i].is_open {
            s.push_str(&format!("#{id}=OPEN_SHELL('',({}));\n", refs.join(",")));
        } else {
            s.push_str(&format!("#{id}=CLOSED_SHELL('',({}));\n", refs.join(",")));
        }
        shell_ids.push(id);
    }
    let mut voids = vec![Vec::new(); shells.len()];
    let mut void_mats: Vec<Vec<(usize, u16)>> = vec![Vec::new(); shells.len()];
    for (i, shell) in shells.iter().enumerate().filter(|(_, sh)| !sh.is_open && sh.volume < 0.0) {
        let sample = mesh.verts[mesh.faces[shell.faces[0]].verts[0]];
        let (owner, _) = shells
            .iter()
            .enumerate()
            .filter(|(_, outer)| !outer.is_open && outer.volume > 0.0 && outer.contains(mesh, sample))
            .min_by(|(_, a), (_, b)| a.volume.total_cmp(&b.volume))
            .ok_or_else(|| format!("orphan inward STEP shell in '{solid_name}'"))?;
        let id = alloc();
        s.push_str(&format!(
            "#{id}=ORIENTED_CLOSED_SHELL('',*,#{},.F.);\n",
            shell_ids[i]
        ));
        voids[owner].push(format!("#{id}"));
        void_mats[owner].extend_from_slice(&shell_face_mats[i]);
    }
    let name = step_escape_str(solid_name);
    let mut solids = Vec::new();
    if !allow_open && shells.iter().any(|sh| sh.is_open) {
        return Err(format!("open STEP shell in '{solid_name}' cannot form a closed solid"));
    }
    for (i, shell) in shells.iter().enumerate().filter(|(_, sh)| (allow_open && sh.is_open) || (!sh.is_open && sh.volume >= 0.0)) {
        if shell.is_open && allow_open {
            let id = alloc();
            let outer = shell_ids[i];
            s.push_str(&format!("#{id}=SHELL_BASED_SURFACE_MODEL('{name}',(#{outer}));\n"));
            let fm = std::mem::take(&mut shell_face_mats[i]);
            solids.push(crate::step_brep::StepSolidInfo {
                msb_id: id,
                face_mats: fm,
            });
            continue;
        }
        if shell.volume == 0.0 {
            return Err(format!("zero-volume STEP shell in '{solid_name}'"));
        }
        let id = alloc();
        let outer = shell_ids[i];
        if voids[i].is_empty() {
            s.push_str(&format!("#{id}=MANIFOLD_SOLID_BREP('{name}',#{outer});\n"));
        } else {
            s.push_str(&format!(
                "#{id}=BREP_WITH_VOIDS('{name}',#{outer},({}));\n",
                voids[i].join(",")
            ));
        }
        let mut fm = std::mem::take(&mut shell_face_mats[i]);
        fm.extend_from_slice(&void_mats[i]);
        solids.push(crate::step_brep::StepSolidInfo {
            msb_id: id,
            face_mats: fm,
        });
    }
    Ok(solids)
}

/// Emit ISO 10303-21 AP214 `COLOUR_RGB` / `STYLED_ITEM` /
/// `MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION` for all solids carrying materials.
fn emit_step_presentation_styles(
    solids: &[(crate::step_brep::StepSolidInfo, &PolyMesh)],
    s: &mut String,
    next_id: &mut usize,
) {
    let mut alloc = || {
        let id = *next_id;
        *next_id += 1;
        id
    };
    let mut style_cache: std::collections::BTreeMap<(String, i32, i32, i32), usize> =
        std::collections::BTreeMap::new();
    let mut styled_items: Vec<usize> = Vec::new();

    let mut get_psa =
        |name: &str, rgb: [f32; 3], s: &mut String, alloc: &mut dyn FnMut() -> usize| -> usize {
            let r = f64::from(rgb[0]).clamp(0.0, 1.0);
            let g = f64::from(rgb[1]).clamp(0.0, 1.0);
            let b = f64::from(rgb[2]).clamp(0.0, 1.0);
            let key = (
                step_escape_str(name),
                (r * 10000.0).round() as i32,
                (g * 10000.0).round() as i32,
                (b * 10000.0).round() as i32,
            );
            if let Some(&psa_id) = style_cache.get(&key) {
                return psa_id;
            }
            let col_id = alloc();
            let fasc_id = alloc();
            let fas_id = alloc();
            let ssfa_id = alloc();
            let sss_id = alloc();
            let ssu_id = alloc();
            let psa_id = alloc();
            s.push_str(&format!(
                "#{col_id}=COLOUR_RGB('{}',{:.6},{:.6},{:.6});\n",
                key.0, r, g, b
            ));
            s.push_str(&format!(
                "#{fasc_id}=FILL_AREA_STYLE_COLOUR('',#{col_id});\n"
            ));
            s.push_str(&format!("#{fas_id}=FILL_AREA_STYLE('',(#{fasc_id}));\n"));
            s.push_str(&format!("#{ssfa_id}=SURFACE_STYLE_FILL_AREA(#{fas_id});\n"));
            s.push_str(&format!("#{sss_id}=SURFACE_SIDE_STYLE('',(#{ssfa_id}));\n"));
            s.push_str(&format!(
                "#{ssu_id}=SURFACE_STYLE_USAGE(.BOTH.,#{sss_id});\n"
            ));
            s.push_str(&format!(
                "#{psa_id}=PRESENTATION_STYLE_ASSIGNMENT((#{ssu_id}));\n"
            ));
            style_cache.insert(key, psa_id);
            psa_id
        };

    for (info, mesh) in solids {
        if mesh.materials.is_empty() || info.face_mats.is_empty() {
            continue;
        }
        let first_mid = info.face_mats[0].1;
        let uniform = info.face_mats.iter().all(|&(_, m)| m == first_mid);
        if uniform {
            let mat = &mesh.materials[(first_mid as usize).min(mesh.materials.len() - 1)];
            let psa_id = get_psa(
                &mat.name,
                [mat.color[0], mat.color[1], mat.color[2]],
                s,
                &mut alloc,
            );
            let si_id = alloc();
            s.push_str(&format!(
                "#{si_id}=STYLED_ITEM('{}',(#{psa_id}),#{});\n",
                step_escape_str(&mat.name),
                info.msb_id
            ));
            styled_items.push(si_id);
        } else {
            for &(af_id, mid) in &info.face_mats {
                let mat = &mesh.materials[(mid as usize).min(mesh.materials.len() - 1)];
                let psa_id = get_psa(
                    &mat.name,
                    [mat.color[0], mat.color[1], mat.color[2]],
                    s,
                    &mut alloc,
                );
                let si_id = alloc();
                s.push_str(&format!(
                    "#{si_id}=STYLED_ITEM('{}',(#{psa_id}),#{af_id});\n",
                    step_escape_str(&mat.name),
                ));
                styled_items.push(si_id);
            }
        }
    }

    if !styled_items.is_empty() {
        let mdgpr_id = alloc();
        let list: Vec<String> = styled_items.iter().map(|id| format!("#{id}")).collect();
        s.push_str(&format!(
            "#{mdgpr_id}=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',({}),#13);\n",
            list.join(",")
        ));
    }
}

/// Export a multi-solid analytic B-Rep STEP (AP214) scene declaring `unit`.
///
/// Single-part exports emit one `ADVANCED_BREP_SHAPE_REPRESENTATION`; multi-part scenes emit a
/// true AP214 assembly hierarchy (`PRODUCT` + `NEXT_ASSEMBLY_USAGE_OCCURRENCE` per part). Any
/// part/face `mat(...)` colors are preserved via `COLOUR_RGB` / `STYLED_ITEM`.
pub fn write_scene_step_bytes_with_unit(
    parts: &[(&str, &PolyMesh)],
    unit: Unit,
) -> Result<Vec<u8>, String> {
    write_scene_step_bytes_inner(parts, unit, true)
}

/// Export a strictly closed manifold solid STEP (AP214) byte buffer declaring `unit`.
pub fn write_step_solid_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    write_scene_step_bytes_inner(&[("sculta_part", mesh)], unit, false)
}

fn write_scene_step_bytes_inner(
    parts: &[(&str, &PolyMesh)],
    unit: Unit,
    allow_open: bool,
) -> Result<Vec<u8>, String> {
    let non_empty: Vec<(&str, &PolyMesh)> = parts
        .iter()
        .copied()
        .filter(|(_, m)| !m.verts.is_empty() && !m.faces.is_empty())
        .collect();
    if non_empty.is_empty() {
        return Err("cannot export empty scene to STEP".into());
    }
    let est_v: usize = non_empty.iter().map(|(_, m)| m.verts.len()).sum();
    let est_f: usize = non_empty.iter().map(|(_, m)| m.faces.len()).sum();
    let is_assembly = non_empty.len() > 1;
    let rep_name = if is_assembly {
        "sculta_scene"
    } else {
        "sculta_part"
    };
    let mut s = String::with_capacity(est_v * 120 + est_f * 480 + 2048);
    s.push_str(&format!(
        "ISO-10303-21;\n\
         HEADER;\n\
         FILE_DESCRIPTION(('Sculta Pure-Rust Manifold Solid B-Rep'),'2;1');\n\
         FILE_NAME('{rep_name}.step','2026-12-03T00:00:00',('sculta'),('sculta-core 0.4'),'sculta-core','sculta','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\n\
         ENDSEC;\n\
         DATA;\n\
         #1=APPLICATION_CONTEXT('automotive design');\n\
         #2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);\n\
         #3=PRODUCT_CONTEXT('',#1,'mechanical');\n\
         #4=PRODUCT('{rep_name}','{rep_name}','',(#3));\n\
         #5=PRODUCT_DEFINITION_FORMATION('','',#4);\n\
         #6=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n\
         #7=PRODUCT_DEFINITION('design','',#5,#6);\n\
         #8=PRODUCT_DEFINITION_SHAPE('','',#7);\n"
    ));
    s.push_str(&step_length_unit_entities(unit));
    s.push_str(&format!(
        "#10=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #11=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
         #12=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({:.6E}),#9,'distance_accuracy_value','');\n\
         #13=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#12))GLOBAL_UNIT_ASSIGNED_CONTEXT((#9,#10,#11))REPRESENTATION_CONTEXT('Context3D','3D Context'));\n",
        1e-6 / unit.meters_per_unit()
    ));

    let mut next_id = 20usize;
    let mut emitted: Vec<(&str, Vec<crate::step_brep::StepSolidInfo>, &PolyMesh)> =
        Vec::with_capacity(non_empty.len());
    for &(name, mesh) in &non_empty {
        let infos = append_step_solids(mesh, name, &mut s, &mut next_id, allow_open)?;
        if !infos.is_empty() {
            emitted.push((name, infos, mesh));
        }
    }
    if emitted.is_empty() {
        return Err("cannot export empty scene to STEP".into());
    }

    let mut alloc = || {
        let id = next_id;
        next_id += 1;
        id
    };

    if emitted.len() == 1 {
        let rep_id = alloc();
        let sdr_id = alloc();
        let prpc_id = alloc();
        let item_refs: Vec<String> = emitted[0]
            .1
            .iter()
            .map(|info| format!("#{}", info.msb_id))
            .collect();
        s.push_str(&format!(
            "#{rep_id}=ADVANCED_BREP_SHAPE_REPRESENTATION('{rep_name}',({}),#13);\n",
            item_refs.join(",")
        ));
        s.push_str(&format!(
            "#{sdr_id}=SHAPE_DEFINITION_REPRESENTATION(#8,#{rep_id});\n"
        ));
        s.push_str(&format!(
            "#{prpc_id}=PRODUCT_RELATED_PRODUCT_CATEGORY('part','',(#4));\n"
        ));
    } else {
        // Multi-part AP214 assembly hierarchy with per-part PRODUCT + NEXT_ASSEMBLY_USAGE_OCCURRENCE.
        let orig_cp = alloc();
        let dir_z = alloc();
        let dir_x = alloc();
        let root_ax = alloc();
        let root_rep = alloc();
        let root_sdr = alloc();
        s.push_str(&format!(
            "#{orig_cp}=CARTESIAN_POINT('',(0.00000000,0.00000000,0.00000000));\n"
        ));
        s.push_str(&format!(
            "#{dir_z}=DIRECTION('',(0.00000000,0.00000000,1.00000000));\n"
        ));
        s.push_str(&format!(
            "#{dir_x}=DIRECTION('',(1.00000000,0.00000000,0.00000000));\n"
        ));
        s.push_str(&format!(
            "#{root_ax}=AXIS2_PLACEMENT_3D('world',#{orig_cp},#{dir_z},#{dir_x});\n"
        ));
        s.push_str(&format!(
            "#{root_rep}=SHAPE_REPRESENTATION('{rep_name}',(#{root_ax}),#13);\n"
        ));
        s.push_str(&format!(
            "#{root_sdr}=SHAPE_DEFINITION_REPRESENTATION(#8,#{root_rep});\n"
        ));

        let mut all_prod_ids = vec![4usize];
        for (part_name, infos, _) in &emitted {
            let esc = step_escape_str(part_name);
            let p_id = alloc();
            let pdf_id = alloc();
            let pd_id = alloc();
            let pds_id = alloc();
            let p_ax = alloc();
            let p_rep = alloc();
            let p_sdr = alloc();
            let idt_id = alloc();
            let srr_id = alloc();
            let nauo_id = alloc();
            let npds_id = alloc();
            let cdsr_id = alloc();
            all_prod_ids.push(p_id);
            s.push_str(&format!("#{p_id}=PRODUCT('{esc}','{esc}','',(#3));\n"));
            s.push_str(&format!(
                "#{pdf_id}=PRODUCT_DEFINITION_FORMATION('','',#{p_id});\n"
            ));
            s.push_str(&format!(
                "#{pd_id}=PRODUCT_DEFINITION('design','',#{pdf_id},#6);\n"
            ));
            s.push_str(&format!(
                "#{pds_id}=PRODUCT_DEFINITION_SHAPE('','',#{pd_id});\n"
            ));
            s.push_str(&format!(
                "#{p_ax}=AXIS2_PLACEMENT_3D('{esc}',#{orig_cp},#{dir_z},#{dir_x});\n"
            ));
            let mut rep_items: Vec<String> = infos
                .iter()
                .map(|info| format!("#{}", info.msb_id))
                .collect();
            rep_items.push(format!("#{p_ax}"));
            s.push_str(&format!(
                "#{p_rep}=ADVANCED_BREP_SHAPE_REPRESENTATION('{esc}',({}),#13);\n",
                rep_items.join(",")
            ));
            s.push_str(&format!(
                "#{p_sdr}=SHAPE_DEFINITION_REPRESENTATION(#{pds_id},#{p_rep});\n"
            ));
            s.push_str(&format!(
                "#{idt_id}=ITEM_DEFINED_TRANSFORMATION('','',#{root_ax},#{p_ax});\n"
            ));
            s.push_str(&format!(
                "#{srr_id}=(REPRESENTATION_RELATIONSHIP('','',#{p_rep},#{root_rep})REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{idt_id})SHAPE_REPRESENTATION_RELATIONSHIP());\n"
            ));
            s.push_str(&format!(
                "#{nauo_id}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('{esc}','{esc}','',#7,#{pd_id},$);\n"
            ));
            s.push_str(&format!(
                "#{npds_id}=PRODUCT_DEFINITION_SHAPE('','',#{nauo_id});\n"
            ));
            s.push_str(&format!(
                "#{cdsr_id}=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{srr_id},#{npds_id});\n"
            ));
        }
        let prpc_id = alloc();
        let prod_list: Vec<String> = all_prod_ids.iter().map(|id| format!("#{id}")).collect();
        s.push_str(&format!(
            "#{prpc_id}=PRODUCT_RELATED_PRODUCT_CATEGORY('part','',({}));\n",
            prod_list.join(",")
        ));
    }

    let style_inputs: Vec<(crate::step_brep::StepSolidInfo, &PolyMesh)> = emitted
        .into_iter()
        .flat_map(|(_, infos, mesh)| infos.into_iter().map(move |info| (info, mesh)))
        .collect();
    emit_step_presentation_styles(&style_inputs, &mut s, &mut next_id);

    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(s.into_bytes())
}

/// Export a PolyMesh to analytic B-Rep STEP (AP214), falling back to planar-face STEP on
/// untagged or non-manifold meshes. Coordinates are written in model units and the
/// geometric context declares `unit` as its length unit. The 1e-6 m distance accuracy is
/// converted into model units so it stays physically constant.
pub fn write_step_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("cannot export empty mesh to STEP".into());
    }
    write_scene_step_bytes_with_unit(&[("sculta_solid", mesh)], unit)
}

/// Export a PolyMesh to ISO 10303-21 STEP (AP214) analytic B-Rep manifold solid (`.step` / `.stp`).
pub fn write_step(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    write_step_with_unit(mesh, path, Unit::Meter)
}

/// Export a PolyMesh to an analytic B-Rep STEP file declaring `unit`.
pub fn write_step_with_unit(mesh: &PolyMesh, path: &Path, unit: Unit) -> Result<(), String> {
    let bytes = write_step_bytes_with_unit(mesh, unit)?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}
