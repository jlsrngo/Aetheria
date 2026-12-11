//! Wavefront OBJ import and export.
use crate::io::prelude::*;

/// Parse Wavefront `.obj` (supports `v`, `vt`, `o`/`g` named sub-parts, `f v`, `f v/vt`, `f v/vt/vn`, `f v//vn`, n-gon fan triangulation, negative indices).
pub fn parse_obj(src: &str, name: impl Into<String>) -> Result<Mesh, String> {
    let mut mesh = Mesh::new(name);
    let mut vts: Vec<Vec2> = Vec::new();
    let mut tri_uvs: Vec<[Vec2; 3]> = Vec::new();
    let mut all_have_uv = true;
    let mut part_names: Vec<String> = Vec::new();
    let mut part_idx_map: BTreeMap<String, u16> = BTreeMap::new();
    let mut cur_part: Option<u16> = None;
    let mut tri_parts: Vec<u16> = Vec::new();

    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut parts = t.split_whitespace();
        match parts.next() {
            Some("o") | Some("g") => {
                if let Some(pname) = parts.next() {
                    let pid = *part_idx_map.entry(pname.to_string()).or_insert_with(|| {
                        let id = part_names.len() as u16;
                        part_names.push(pname.to_string());
                        id
                    });
                    cur_part = Some(pid);
                }
            }
            Some("v") => {
                let x: f64 = parts
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid OBJ vertex x")?;
                let y: f64 = parts
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid OBJ vertex y")?;
                let z: f64 = parts
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid OBJ vertex z")?;
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    mesh.verts.push(Vec3::new(x, y, z));
                } else {
                    mesh.verts.push(Vec3::ZERO);
                }
            }
            Some("vt") => {
                let u: f64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let v: f64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                vts.push(Vec2::new(
                    if u.is_finite() { u } else { 0.0 },
                    if v.is_finite() { v } else { 0.0 },
                ));
            }
            Some("f") => {
                let mut idxs: Vec<(usize, Option<Vec2>)> = Vec::new();
                for tok in parts {
                    let mut segs = tok.split('/');
                    let v_str = segs.next().unwrap_or("");
                    let vt_str = segs.next().unwrap_or("");
                    if let Ok(vi) = v_str.parse::<isize>() {
                        let resolved = if vi < 0 {
                            mesh.verts.len() as isize + vi
                        } else {
                            vi - 1
                        };
                        if resolved >= 0 && (resolved as usize) < mesh.verts.len() {
                            let uv_opt = if !vt_str.is_empty() {
                                vt_str.parse::<isize>().ok().and_then(|ti| {
                                    let r = if ti < 0 {
                                        vts.len() as isize + ti
                                    } else {
                                        ti - 1
                                    };
                                    if r >= 0 {
                                        vts.get(r as usize).copied()
                                    } else {
                                        None
                                    }
                                })
                            } else {
                                None
                            };
                            idxs.push((resolved as usize, uv_opt));
                        }
                    }
                }
                if idxs.len() >= 3 {
                    let pid = cur_part.unwrap_or_else(|| {
                        if part_names.is_empty() {
                            part_names.push(mesh.name.clone());
                            part_idx_map.insert(mesh.name.clone(), 0);
                        }
                        0
                    });
                    for k in 1..(idxs.len() - 1) {
                        let a = idxs[0];
                        let b = idxs[k];
                        let c = idxs[k + 1];
                        mesh.tris.push([a.0, b.0, c.0]);
                        tri_parts.push(pid);
                        match (a.1, b.1, c.1) {
                            (Some(u0), Some(u1), Some(u2)) => tri_uvs.push([u0, u1, u2]),
                            _ => {
                                all_have_uv = false;
                                tri_uvs.push([Vec2::ZERO; 3]);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if mesh.tris.is_empty() {
        return Err("OBJ contained no triangles".into());
    }
    if all_have_uv && tri_uvs.len() == mesh.tris.len() {
        mesh.uvs = tri_uvs;
    }
    if part_names.len() > 1 && tri_parts.len() == mesh.tris.len() {
        mesh.part_names = part_names;
        mesh.tri_part = tri_parts;
    }
    Ok(mesh)
}

/// Export Wavefront `.obj` (with UVs, native quad+tri faces when `quadrify()` was run,
/// `o <part>` multi-part groups, and `usemtl` material groups when present).
pub fn export_obj(asset: &AssetState) -> String {
    let m = &asset.mesh;
    let mut s = String::with_capacity(m.verts.len() * 32 + m.tris.len() * 32);
    let _ = writeln!(
        s,
        "# Exported by hullyeah (pure-Rust headless mesh conditioner)"
    );
    let has_parts = m.used_part_count() > 1;
    if !has_parts {
        let _ = writeln!(s, "o {}", m.name);
    }
    for v in &m.verts {
        let _ = writeln!(s, "v {:.6} {:.6} {:.6}", v.x, v.y, v.z);
    }
    let has_mats = m.has_materials();
    let has_uvs = m.has_uvs();
    if has_uvs {
        for uv3 in &m.uvs {
            for uv in uv3 {
                let _ = writeln!(s, "vt {:.6} {:.6}", uv.x, uv.y);
            }
        }
    }

    let mut cur_mat: Option<u16> = None;
    let mut cur_part: Option<u16> = None;
    let emit_groups = |s: &mut String,
                       cur_part: &mut Option<u16>,
                       cur_mat: &mut Option<u16>,
                       part: Option<u16>,
                       mat: Option<u16>| {
        if has_parts {
            if let Some(pi) = part {
                if *cur_part != Some(pi) {
                    *cur_part = Some(pi);
                    let pname = m
                        .part_names
                        .get(pi as usize)
                        .map(|x| x.as_str())
                        .unwrap_or(&m.name);
                    let _ = writeln!(s, "o {pname}");
                }
            }
        }
        if has_mats {
            if let Some(mi) = mat {
                if *cur_mat != Some(mi) {
                    *cur_mat = Some(mi);
                    let mname = m
                        .materials
                        .get(mi as usize)
                        .map(|x| x.name.as_str())
                        .unwrap_or("asset_pbr");
                    let _ = writeln!(s, "usemtl {mname}");
                }
            }
        }
    };

    if let Some(qr) = asset
        .quad_report
        .as_deref()
        .filter(|q| q.source_tris == m.tris.len())
    {
        enum ObjPoly {
            Quad([usize; 4], [(usize, u8); 4], Option<u16>, Option<u16>),
            Tri(usize, Option<u16>, Option<u16>),
        }
        let mut polys: Vec<ObjPoly> = Vec::with_capacity(qr.total_faces());
        for q in &qr.quads {
            if has_uvs && !quad_uvs_continuous(m, q) {
                polys.push(ObjPoly::Tri(q.src_tris[0], q.mat, q.part));
                polys.push(ObjPoly::Tri(q.src_tris[1], q.mat, q.part));
            } else {
                polys.push(ObjPoly::Quad(q.verts, q.uv_corners, q.mat, q.part));
            }
        }
        for &ti in &qr.residual_tris {
            let mat = if has_mats { Some(m.tri_mat[ti]) } else { None };
            let part = if has_parts {
                Some(m.tri_part[ti])
            } else {
                None
            };
            polys.push(ObjPoly::Tri(ti, mat, part));
        }
        if has_parts || has_mats {
            polys.sort_by_key(|p| match p {
                ObjPoly::Quad(_, _, mat, part) | ObjPoly::Tri(_, mat, part) => (*part, *mat),
            });
        }
        for poly in polys {
            match poly {
                ObjPoly::Quad(v, uvc, mat, part) => {
                    emit_groups(&mut s, &mut cur_part, &mut cur_mat, part, mat);
                    if has_uvs {
                        let u0 = uvc[0].0 * 3 + uvc[0].1 as usize + 1;
                        let u1 = uvc[1].0 * 3 + uvc[1].1 as usize + 1;
                        let u2 = uvc[2].0 * 3 + uvc[2].1 as usize + 1;
                        let u3 = uvc[3].0 * 3 + uvc[3].1 as usize + 1;
                        let _ = writeln!(
                            s,
                            "f {}/{} {}/{} {}/{} {}/{}",
                            v[0] + 1,
                            u0,
                            v[1] + 1,
                            u1,
                            v[2] + 1,
                            u2,
                            v[3] + 1,
                            u3
                        );
                    } else {
                        let _ =
                            writeln!(s, "f {} {} {} {}", v[0] + 1, v[1] + 1, v[2] + 1, v[3] + 1);
                    }
                }
                ObjPoly::Tri(ti, mat, part) => {
                    emit_groups(&mut s, &mut cur_part, &mut cur_mat, part, mat);
                    let t = m.tris[ti];
                    if has_uvs {
                        let u0 = ti * 3 + 1;
                        let _ = writeln!(
                            s,
                            "f {}/{} {}/{} {}/{}",
                            t[0] + 1,
                            u0,
                            t[1] + 1,
                            u0 + 1,
                            t[2] + 1,
                            u0 + 2
                        );
                    } else {
                        let _ = writeln!(s, "f {} {} {}", t[0] + 1, t[1] + 1, t[2] + 1);
                    }
                }
            }
        }
        return s;
    }

    if has_uvs {
        for (ti, &t) in m.tris.iter().enumerate() {
            let part = if has_parts {
                Some(m.tri_part[ti])
            } else {
                None
            };
            let mat = if has_mats { Some(m.tri_mat[ti]) } else { None };
            emit_groups(&mut s, &mut cur_part, &mut cur_mat, part, mat);
            let u0 = ti * 3 + 1;
            let _ = writeln!(
                s,
                "f {}/{} {}/{} {}/{}",
                t[0] + 1,
                u0,
                t[1] + 1,
                u0 + 1,
                t[2] + 1,
                u0 + 2
            );
        }
    } else {
        for (ti, &t) in m.tris.iter().enumerate() {
            let part = if has_parts {
                Some(m.tri_part[ti])
            } else {
                None
            };
            let mat = if has_mats { Some(m.tri_mat[ti]) } else { None };
            emit_groups(&mut s, &mut cur_part, &mut cur_mat, part, mat);
            let _ = writeln!(s, "f {} {} {}", t[0] + 1, t[1] + 1, t[2] + 1);
        }
    }
    s
}
