//! Primitive generators: basic (`geometry::core::model::primitives::basic`, parity G42 split).

use super::*;

/// Axis-aligned box centered at the origin with dimensions (sx, sy, sz).
/// Invalid dimensions yield an empty mesh (legacy behavior preserved for
/// direct callers; prefer the checked variant for new code).
pub fn make_box(sx: f64, sy: f64, sz: f64, op_id: u32) -> PolyMesh {
    try_make_box(sx, sy, sz, op_id).unwrap_or_default()
}

/// Checked box constructor: invalid dimensions are an explicit error
/// instead of a silently empty mesh (audit A27 residual).
pub fn try_make_box(sx: f64, sy: f64, sz: f64, op_id: u32) -> Result<PolyMesh, String> {
    make_box_ex(sx, sy, sz, false, op_id)
}

/// Box variant with optional per-face unit UVs (Blender calc_uvs;
/// audit A27 residual). Each face gets a unit-square UV island in
/// corner order (orientation per face follows its vertex order).
pub fn make_box_ex(
    sx: f64,
    sy: f64,
    sz: f64,
    calc_uvs: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !sx.is_finite() || !sy.is_finite() || !sz.is_finite() || sx <= 1e-9 || sy <= 1e-9 || sz <= 1e-9 {
        return Err(format!(
            "[CHECK] box dimensions must be finite and > 0 (got {sx}, {sy}, {sz})"
        ));
    }
    let hx = sx * 0.5;
    let hy = sy * 0.5;
    let hz = sz * 0.5;
    let mut m = PolyMesh::new();
    let v = [
        m.add_vert(Vec3::new(-hx, -hy, -hz)), // 0
        m.add_vert(Vec3::new(hx, -hy, -hz)),  // 1
        m.add_vert(Vec3::new(hx, hy, -hz)),   // 2
        m.add_vert(Vec3::new(-hx, hy, -hz)),  // 3
        m.add_vert(Vec3::new(-hx, -hy, hz)),  // 4
        m.add_vert(Vec3::new(hx, -hy, hz)),   // 5
        m.add_vert(Vec3::new(hx, hy, hz)),    // 6
        m.add_vert(Vec3::new(-hx, hy, hz)),   // 7
    ];
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    let s_front = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, -hy, 0.0), -Vec3::Y));
    let s_back = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, hy, 0.0), Vec3::Y));
    let s_left = m.add_surface(AnalyticSurface::plane(Vec3::new(-hx, 0.0, 0.0), -Vec3::X));
    let s_right = m.add_surface(AnalyticSurface::plane(Vec3::new(hx, 0.0, 0.0), Vec3::X));
    let f_top = m.add_face(smallvec![v[4], v[5], v[6], v[7]], op_id, Some("top"));
    let f_bot = m.add_face(smallvec![v[0], v[3], v[2], v[1]], op_id, Some("bottom"));
    let f_front = m.add_face(smallvec![v[0], v[1], v[5], v[4]], op_id, Some("front"));
    let f_back = m.add_face(smallvec![v[2], v[3], v[7], v[6]], op_id, Some("back"));
    let f_left = m.add_face(smallvec![v[3], v[0], v[4], v[7]], op_id, Some("left"));
    let f_right = m.add_face(smallvec![v[1], v[2], v[6], v[5]], op_id, Some("right"));
    m.faces[f_top].surface = Some(SurfaceRef::new(s_top, true));
    m.faces[f_bot].surface = Some(SurfaceRef::new(s_bot, true));
    m.faces[f_front].surface = Some(SurfaceRef::new(s_front, true));
    m.faces[f_back].surface = Some(SurfaceRef::new(s_back, true));
    m.faces[f_left].surface = Some(SurfaceRef::new(s_left, true));
    m.faces[f_right].surface = Some(SurfaceRef::new(s_right, true));
    if calc_uvs {
        let unit = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let mut rows = Vec::with_capacity(m.faces.len());
        for f in &mut m.faces {
            f.uvs = (0..f.verts.len()).map(|c| unit[c % 4]).collect();
            rows.push(f.uvs.clone());
        }
        m.uv_layers.insert("UVMap".to_string(), rows);
        m.active_uv_layer = Some("UVMap".to_string());
    }
    Ok(m)
}

/// Checked cylinder constructor (audit A27): explicit `[CHECK]` error on invalid parameters.
pub fn try_make_cylinder(
    radius: f64,
    height: f64,
    segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_cone_ex(radius, radius, height, segs, true, false, false, op_id)
}

/// Cylinder variant with Blender `cap_ends`, `cap_tris`, and `calc_uvs` options (audit A27).
pub fn make_cylinder_ex(
    radius: f64,
    height: f64,
    segs: usize,
    cap_ends: bool,
    cap_tris: bool,
    calc_uvs: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_cone_ex(radius, radius, height, segs, cap_ends, cap_tris, calc_uvs, op_id)
}

/// Checked cone constructor (audit A27).
pub fn try_make_cone(
    r_bot: f64,
    r_top: f64,
    height: f64,
    segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_cone_ex(r_bot, r_top, height, segs, true, false, false, op_id)
}

/// Regular N-sided prism (or cylinder when segs is large) aligned with Z, centered at origin.
/// Vertices start at angle 0 (+X), so a 6-sided prism has X in [-r, r] and Y in [-0.866r, 0.866r].
pub fn make_cylinder(radius: f64, height: f64, segs: usize, op_id: u32) -> PolyMesh {
    make_cone(radius, radius, height, segs, op_id)
}

/// Cone or frustum aligned with Z, centered at origin (z in [-h/2, +h/2]).
/// Emit one cone/cylinder end cap over an oriented ring (audit A27):
/// a single n-gon, or a triangle fan around a new center vertex when
/// cap_tris is set (Blender cap_tris).
fn emit_cone_cap(
    m: &mut PolyMesh,
    ring: &[usize],
    z: f64,
    normal: Vec3,
    cap_tris: bool,
    calc_uvs: bool,
    cap_radius: f64,
    op_id: u32,
) {
    let sid = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z), normal));
    let sr = SurfaceRef::new(sid, true);
    let tag = if normal.z < 0.0 { "bottom" } else { "top" };
    let planar = |p: Vec3| -> [f32; 2] {
        let inv = if cap_radius > 1e-12 {
            0.5 / cap_radius as f32
        } else {
            0.0
        };
        [0.5 + p.x as f32 * inv, 0.5 + p.y as f32 * inv]
    };
    if cap_tris {
        let c = m.add_vert(Vec3::new(0.0, 0.0, z));
        let n = ring.len();
        for i in 0..n {
            let j = (i + 1) % n;
            let fi = m.add_face(smallvec![c, ring[i], ring[j]], op_id, Some(tag));
            m.faces[fi].surface = Some(sr);
            if calc_uvs {
                m.faces[fi].uvs = vec![
                    [0.5, 0.5],
                    planar(m.verts[ring[i]]),
                    planar(m.verts[ring[j]]),
                ];
            }
        }
    } else {
        let fi = m.add_face(smallvec::SmallVec::from_slice(ring), op_id, Some(tag));
        m.faces[fi].surface = Some(sr);
        if calc_uvs {
            m.faces[fi].uvs = ring.iter().map(|&vi| planar(m.verts[vi])).collect();
        }
    }
}

pub fn make_cone(r_bot: f64, r_top: f64, height: f64, segs: usize, op_id: u32) -> PolyMesh {
    make_cone_ex(r_bot, r_top, height, segs, true, false, false, op_id).unwrap_or_default()
}

/// Cone/frustum with Blender primitive cap options (audit A27 residual):
/// cap_ends emits end caps (default on in Blender), cap_tris fans caps
/// into triangles around a center vertex instead of single n-gons.
/// Invalid parameters are an explicit error, not a silently empty mesh.
pub fn make_cone_ex(
    r_bot: f64,
    r_top: f64,
    height: f64,
    segs: usize,
    cap_ends: bool,
    cap_tris: bool,
    calc_uvs: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if segs < 3 {
        return Err(format!(
            "[CHECK] cone segments must be >= 3 (got {segs})"
        ));
    }
    let hz = height * 0.5;
    let mut m = PolyMesh::new();

    if !height.is_finite()
        || height <= 1e-9
        || !r_bot.is_finite()
        || !r_top.is_finite()
        || r_bot < 0.0
        || r_top < 0.0
        || (r_top <= 1e-9 && r_bot <= 1e-9)
    {
        return Err(format!(
            "[CHECK] cone parameters must be finite with height > 0 and at least one radius > 0 (r_bot={r_bot}, r_top={r_top}, height={height})"
        ));
    }

    let tag_planar_face = |mesh: &mut PolyMesh, fi: usize| {
        let n = mesh.face_normal(fi);
        if n.len_sq() > 0.5 {
            let p0 = mesh.verts[mesh.faces[fi].verts[0]];
            let sid = mesh.add_surface(AnalyticSurface::plane(p0, n));
            mesh.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    };

    if r_top <= 1e-9 {
        let apex = m.add_vert(Vec3::new(0.0, 0.0, hz));
        let mut bot_ring = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            bot_ring.push(m.add_vert(Vec3::new(r_bot * a.cos(), r_bot * a.sin(), -hz)));
        }
        let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
            let semi = (r_bot / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, hz), -Vec3::Z, 0.0, semi)),
                true,
            ))
        } else {
            None
        };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fi = m.add_face(smallvec![bot_ring[i], bot_ring[j], apex], op_id, Some("side"));
            if let Some(sr) = side_surf {
                m.faces[fi].surface = Some(sr);
            } else {
                tag_planar_face(&mut m, fi);
            }
            if calc_uvs {
                m.faces[fi].uvs = vec![
                    [i as f32 / segs as f32, 0.0],
                    [(i + 1) as f32 / segs as f32, 0.0],
                    [(2 * i + 1) as f32 / (2.0 * segs as f32), 1.0],
                ];
            }
        }
        if cap_ends {
            let bot_rev: Vec<usize> = bot_ring.iter().rev().copied().collect();
            emit_cone_cap(&mut m, &bot_rev, -hz, -Vec3::Z, cap_tris, calc_uvs, r_bot, op_id);
        }
        if calc_uvs {
            let rows: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
            m.uv_layers.insert("UVMap".to_string(), rows);
            m.active_uv_layer = Some("UVMap".to_string());
        }
        return Ok(m);
    }

    if r_bot <= 1e-9 {
        let apex = m.add_vert(Vec3::new(0.0, 0.0, -hz));
        let mut top_ring = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            top_ring.push(m.add_vert(Vec3::new(r_top * a.cos(), r_top * a.sin(), hz)));
        }
        let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
            let semi = (r_top / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, -hz), Vec3::Z, 0.0, semi)),
                true,
            ))
        } else {
            None
        };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fi = m.add_face(smallvec![apex, top_ring[j], top_ring[i]], op_id, Some("side"));
            if let Some(sr) = side_surf {
                m.faces[fi].surface = Some(sr);
            } else {
                tag_planar_face(&mut m, fi);
            }
            if calc_uvs {
                m.faces[fi].uvs = vec![
                    [(2 * i + 1) as f32 / (2.0 * segs as f32), 0.0],
                    [(i + 1) as f32 / segs as f32, 1.0],
                    [i as f32 / segs as f32, 1.0],
                ];
            }
        }
        if cap_ends {
            emit_cone_cap(&mut m, &top_ring, hz, Vec3::Z, cap_tris, calc_uvs, r_top, op_id);
        }
        if calc_uvs {
            let rows: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
            m.uv_layers.insert("UVMap".to_string(), rows);
            m.active_uv_layer = Some("UVMap".to_string());
        }
        return Ok(m);
    }

    let mut bot_ring = Vec::with_capacity(segs);
    let mut top_ring = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c) = a.sin_cos();
        bot_ring.push(m.add_vert(Vec3::new(r_bot * c, r_bot * s, -hz)));
        top_ring.push(m.add_vert(Vec3::new(r_top * c, r_top * s, hz)));
    }
    let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
        if (r_top - r_bot).abs() <= 1e-12 {
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_bot)),
                true,
            ))
        } else if r_top > r_bot {
            let semi = ((r_top - r_bot) / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, -hz), Vec3::Z, r_bot, semi)),
                true,
            ))
        } else {
            let semi = ((r_bot - r_top) / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, hz), -Vec3::Z, r_top, semi)),
                true,
            ))
        }
    } else {
        None
    };
    for i in 0..segs {
        let j = (i + 1) % segs;
        let fi = m.add_face(
            smallvec![bot_ring[i], bot_ring[j], top_ring[j], top_ring[i]],
            op_id,
            Some("side"),
        );
        if let Some(sr) = side_surf {
            m.faces[fi].surface = Some(sr);
        } else {
            tag_planar_face(&mut m, fi);
        }
        if calc_uvs {
            let u0 = i as f32 / segs as f32;
            let u1 = (i + 1) as f32 / segs as f32;
            m.faces[fi].uvs = vec![[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]];
        }
    }
    if cap_ends {
        let bot_rev: Vec<usize> = bot_ring.iter().rev().copied().collect();
        emit_cone_cap(&mut m, &bot_rev, -hz, -Vec3::Z, cap_tris, calc_uvs, r_bot, op_id);
        emit_cone_cap(&mut m, &top_ring, hz, Vec3::Z, cap_tris, calc_uvs, r_top, op_id);
    }
    if calc_uvs {
        let rows: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
        m.uv_layers.insert("UVMap".to_string(), rows);
        m.active_uv_layer = Some("UVMap".to_string());
    }
    Ok(m)
}

/// UV sphere centered at origin.
pub fn make_sphere(radius: f64, u_segs: usize, v_segs: usize, op_id: u32) -> PolyMesh {
    try_make_sphere(radius, u_segs, v_segs, op_id).unwrap_or_default()
}

/// Checked UV-sphere constructor (audit A27 residual): invalid radius is
/// an explicit error instead of a silently empty mesh.
pub fn try_make_sphere(
    radius: f64,
    u_segs: usize,
    v_segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_sphere_ex(radius, u_segs, v_segs, false, op_id)
}

/// UV-sphere variant with optional spherical UVs (Blender calc_uvs).
/// The welded seam/poles share corner UVs (u jumps across the seam
/// faces, pole verts take u=0.5) — a full split-seam UV layout would
/// need duplicated seam vertices.
pub fn make_sphere_ex(
    radius: f64,
    u_segs: usize,
    v_segs: usize,
    calc_uvs: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !radius.is_finite() || radius <= 1e-9 {
        return Err(format!(
            "[CHECK] sphere radius must be finite and > 0 (got {radius})"
        ));
    }
    let u_segs = u_segs.clamp(3, 512);
    let v_segs = v_segs.clamp(2, 256);
    let mut m = PolyMesh::new();
    let south = m.add_vert(Vec3::new(0.0, 0.0, -radius));
    let north = m.add_vert(Vec3::new(0.0, 0.0, radius));
    let mut rings = Vec::with_capacity(v_segs - 1);
    for iv in 1..v_segs {
        let phi = -PI * 0.5 + PI * (iv as f64) / (v_segs as f64);
        let (sp, cp) = phi.sin_cos();
        let mut ring = Vec::with_capacity(u_segs);
        for iu in 0..u_segs {
            let th = 2.0 * PI * (iu as f64) / (u_segs as f64);
            let (st, ct) = th.sin_cos();
            ring.push(m.add_vert(Vec3::new(radius * cp * ct, radius * cp * st, radius * sp)));
        }
        rings.push(ring);
    }
    // South cap
    for iu in 0..u_segs {
        let j = (iu + 1) % u_segs;
        let fi = m.add_face(smallvec![south, rings[0][j], rings[0][iu]], op_id, Some("surface"));
        if calc_uvs {
            m.faces[fi].uvs = vec![
                [0.5, 0.0],
                [j as f32 / u_segs as f32, 1.0 / v_segs as f32],
                [iu as f32 / u_segs as f32, 1.0 / v_segs as f32],
            ];
        }
    }
    // Middle quads
    for ir in 0..(rings.len() - 1) {
        for iu in 0..u_segs {
            let j = (iu + 1) % u_segs;
            let fi = m.add_face(
                smallvec![rings[ir][iu], rings[ir][j], rings[ir + 1][j], rings[ir + 1][iu]],
                op_id,
                Some("surface"),
            );
            if calc_uvs {
                let v0 = (ir + 1) as f32 / v_segs as f32;
                let v1 = (ir + 2) as f32 / v_segs as f32;
                m.faces[fi].uvs = vec![
                    [iu as f32 / u_segs as f32, v0],
                    [j as f32 / u_segs as f32, v0],
                    [j as f32 / u_segs as f32, v1],
                    [iu as f32 / u_segs as f32, v1],
                ];
            }
        }
    }
    // North cap
    let last = rings.len() - 1;
    for iu in 0..u_segs {
        let j = (iu + 1) % u_segs;
        let fi = m.add_face(smallvec![north, rings[last][iu], rings[last][j]], op_id, Some("surface"));
        if calc_uvs {
            let v_last = (v_segs - 1) as f32 / v_segs as f32;
            m.faces[fi].uvs = vec![
                [0.5, 1.0],
                [iu as f32 / u_segs as f32, v_last],
                [j as f32 / u_segs as f32, v_last],
            ];
        }
    }
    if u_segs >= MIN_ANALYTIC_CURVED_SEGS && v_segs >= 8 {
        let sid = m.add_surface(AnalyticSurface::sphere(Vec3::ZERO, radius));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if calc_uvs {
        let rows: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
        m.uv_layers.insert("UVMap".to_string(), rows);
        m.active_uv_layer = Some("UVMap".to_string());
    }
    Ok(m)
}

/// Torus centered at origin lying in the XY plane.
pub fn make_torus(major_r: f64, minor_r: f64, major_segs: usize, minor_segs: usize, op_id: u32) -> PolyMesh {
    try_make_torus(major_r, minor_r, major_segs, minor_segs, op_id).unwrap_or_default()
}

/// Checked torus constructor (audit A27 residual): invalid radii are an
/// explicit error instead of a silently empty mesh.
pub fn try_make_torus(
    major_r: f64,
    minor_r: f64,
    major_segs: usize,
    minor_segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_torus_ex(major_r, minor_r, major_segs, minor_segs, false, op_id)
}

/// Torus variant with optional (major, minor) parametric UVs
/// (Blender calc_uvs; welded seams share corner UVs).
pub fn make_torus_ex(
    major_r: f64,
    minor_r: f64,
    major_segs: usize,
    minor_segs: usize,
    calc_uvs: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !major_r.is_finite() || !minor_r.is_finite() || major_r <= 1e-9 || minor_r <= 1e-9 {
        return Err(format!(
            "[CHECK] torus radii must be finite and > 0 (got major={major_r}, minor={minor_r})"
        ));
    }
    let major_segs = major_segs.clamp(3, 512);
    let minor_segs = minor_segs.clamp(3, 256);
    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(major_segs);
    for i in 0..major_segs {
        let u = 2.0 * PI * (i as f64) / (major_segs as f64);
        let (su, cu) = u.sin_cos();
        let mut ring = Vec::with_capacity(minor_segs);
        for j in 0..minor_segs {
            let v = 2.0 * PI * (j as f64) / (minor_segs as f64);
            let (sv, cv) = v.sin_cos();
            let r = major_r + minor_r * cv;
            ring.push(m.add_vert(Vec3::new(r * cu, r * su, minor_r * sv)));
        }
        rings.push(ring);
    }
    for i in 0..major_segs {
        let ni = (i + 1) % major_segs;
        for j in 0..minor_segs {
            let nj = (j + 1) % minor_segs;
            let fi = m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("surface"),
            );
            if calc_uvs {
                let u0 = i as f32 / major_segs as f32;
                let u1 = (i + 1) as f32 / major_segs as f32;
                let v0 = j as f32 / minor_segs as f32;
                let v1 = (j + 1) as f32 / minor_segs as f32;
                m.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
            }
        }
    }
    m.ensure_outward_winding();
    if major_segs >= MIN_ANALYTIC_CURVED_SEGS && minor_segs >= 12 && major_r > minor_r + 1e-9 {
        let sid = m.add_surface(AnalyticSurface::torus(Vec3::ZERO, Vec3::Z, major_r, minor_r));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if calc_uvs {
        let rows: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
        m.uv_layers.insert("UVMap".to_string(), rows);
        m.active_uv_layer = Some("UVMap".to_string());
    }
    Ok(m)
}

/// Revolve a 2D (radius, z) profile around the Z axis to form a watertight solid of revolution.
/// If the first or last point has radius > 0, it is automatically closed to the Z axis at that Z.
pub fn make_revolve(profile: &[(f64, f64)], segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    if profile.len() < 2 {
        return Err("revolve profile requires at least 2 (r, z) points".into());
    }
    if let Some((i, &(r, z))) = profile.iter().enumerate().find(|(_, p)| !p.0.is_finite() || !p.1.is_finite()) {
        return Err(format!("revolve: profile point {i} ({r}, {z}) is not finite"));
    }
    if let Some((i, &(r, z))) = profile.iter().enumerate().find(|(_, p)| p.0 < 0.0) {
        return Err(format!(
            "revolve: profile point {i} ({r}, {z}) has a negative radius; radii must be >= 0 (the profile is (r, z) on one side of the axis)"
        ));
    }
    let segs = segs.clamp(3, 128);
    // Clean consecutive duplicates and build explicit list starting/ending at r=0 if needed
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for &(r, z) in profile {
        let r = r.max(0.0);
        if let Some(&(pr, pz)) = pts.last() {
            if (pr - r).hypot(pz - z) < 1e-9 {
                continue;
            }
        }
        pts.push((r, z));
    }
    if pts.len() < 2 {
        return Err("revolve profile collapsed to fewer than 2 distinct points".into());
    }
    let last = *pts.last().expect("revolve profile has at least 2 points");
    let closed_loop = (pts[0].0 - last.0).hypot(pts[0].1 - last.1) < 1e-7;
    if closed_loop {
        pts.pop();
    } else {
        if pts[0].0 > 1e-7 {
            pts.insert(0, (0.0, pts[0].1));
        }
        if let Some(&(lr, lz)) = pts.last() {
            if lr > 1e-7 {
                pts.push((0.0, lz));
            }
        }
    }

    let mut m = PolyMesh::new();
    enum Ring {
        Pole(usize),
        Circle(Vec<usize>),
    }
    let mut rings = Vec::with_capacity(pts.len());
    for &(r, z) in &pts {
        if r <= 1e-7 {
            rings.push(Ring::Pole(m.add_vert(Vec3::new(0.0, 0.0, z))));
        } else {
            let mut ring = Vec::with_capacity(segs);
            for j in 0..segs {
                let a = 2.0 * PI * (j as f64) / (segs as f64);
                ring.push(m.add_vert(Vec3::new(r * a.cos(), r * a.sin(), z)));
            }
            rings.push(Ring::Circle(ring));
        }
    }

    let n = rings.len();
    let seg_count = if closed_loop { n } else { n - 1 };
    let mut band_faces: Vec<(usize, usize, Vec<usize>)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        let mut faces_i = Vec::with_capacity(segs);
        match (&rings[i], &rings[ni]) {
            (Ring::Pole(_), Ring::Pole(_)) => {}
            (Ring::Pole(p), Ring::Circle(c)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![*p, c[nj], c[j]], op_id, Some("cap")));
                }
            }
            (Ring::Circle(c), Ring::Pole(p)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![c[j], c[nj], *p], op_id, Some("cap")));
                }
            }
            (Ring::Circle(c0), Ring::Circle(c1)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![c0[j], c0[nj], c1[nj], c1[j]], op_id, Some("profile")));
                }
            }
        }
        if !faces_i.is_empty() {
            band_faces.push((i, ni, faces_i));
        }
    }
    m.ensure_outward_winding();
    if segs >= MIN_ANALYTIC_CURVED_SEGS {
        for (i, ni, fis) in band_faces {
            let (r0, z0) = pts[i];
            let (r1, z1) = pts[ni];
            let dz = z1 - z0;
            let dr = r1 - r0;
            let surf_opt = if dz.abs() <= 1e-9 {
                let n0 = m.face_normal(fis[0]);
                let nz = if n0.z >= 0.0 { Vec3::Z } else { -Vec3::Z };
                Some(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z0), nz))
            } else if dr.abs() <= 1e-9 && r0 > 1e-7 {
                Some(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r0))
            } else if dz.abs() > 1e-9 && dr.abs() > 1e-9 {
                let semi = (dr.abs() / dz.abs()).atan();
                if r1 > r0 {
                    let axis = if dz > 0.0 { Vec3::Z } else { -Vec3::Z };
                    Some(AnalyticSurface::cone(Vec3::new(0.0, 0.0, z0), axis, r0, semi))
                } else {
                    let axis = if dz > 0.0 { -Vec3::Z } else { Vec3::Z };
                    Some(AnalyticSurface::cone(Vec3::new(0.0, 0.0, z1), axis, r1, semi))
                }
            } else {
                None
            };
            if let Some(surf) = surf_opt {
                if surf.is_valid() {
                    let c0 = m.face_centroid(fis[0]);
                    let fn0 = m.face_normal(fis[0]);
                    let same_sense = fn0.dot(surf.unit_normal(c0)) >= 0.0;
                    let sid = m.add_surface(surf);
                    let sr = SurfaceRef::new(sid, same_sense);
                    for fi in fis {
                        m.faces[fi].surface = Some(sr);
                    }
                }
            }
        }
    }
    Ok(m)
}

