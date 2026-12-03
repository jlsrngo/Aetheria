//! Clean-room signed-distance extrusion of a 2D polygon and guide segments.
use crate::cutout_slice::clear_enclosed_flat_holes;
use crate::mesh::{MeshData, Vertex};
use crate::sprite_clip::{detect_corner_key_rgb, soft_matte_key_frame, RgbaFrame};
use glam::{Vec2, Vec3};
use serde_json::json;

pub(crate) const MAX_GRID_POINTS: usize = 3_000_000;
pub(crate) const EDGES: [(usize, usize); 12] = [
    (0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7),
];
pub(crate) const CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0],
    [0, 0, 1], [1, 0, 1], [0, 1, 1], [1, 1, 1],
];

fn deserialize_vec2<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec2, D::Error> {
    <[f32; 2] as serde::Deserialize>::deserialize(deserializer).map(Vec2::from_array).map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GuideCurve {
    #[serde(deserialize_with = "deserialize_vec2")]
    pub start: Vec2,
    #[serde(deserialize_with = "deserialize_vec2")]
    pub end: Vec2,
    /// Full width in the same units as sketch coordinates.
    pub width: f32,
}

#[derive(Debug, Clone)]
pub struct ExtrudeOptions {
    /// Desired voxel edge length. Automatically increased to stay within `MAX_GRID_POINTS`.
    pub voxel_size: f32,
    pub depth: f32,
}
impl Default for ExtrudeOptions {
    fn default() -> Self { Self { voxel_size: 0.04, depth: 0.4 } }
}

/// Builds mesh from array-based sketch coordinates.
pub fn extrude_sketch_points(outline: &[[f32; 2]], guides: &[GuideCurve], options: &ExtrudeOptions) -> Result<MeshData, String> {
    let points = outline.iter().copied().map(Vec2::from_array).collect::<Vec<_>>();
    extrude_sketch(&points, guides, options)
}

/// Builds a watertight smooth mesh from a closed 2D outline and optional thick guide segments.
pub fn extrude_sketch(
    outline: &[Vec2], guides: &[GuideCurve], options: &ExtrudeOptions,
) -> Result<MeshData, String> {
    if outline.len() < 3 || outline.iter().any(|p| !p.is_finite())
        || guides.iter().any(|g| !g.start.is_finite() || !g.end.is_finite() || !g.width.is_finite() || g.width <= 0.0)
        || !options.depth.is_finite() || options.depth <= 0.0
        || !options.voxel_size.is_finite() || options.voxel_size <= 0.0 {
        return Err("outline, guides, depth, and voxel size must be finite and valid".into());
    }
    let mut min = outline[0];
    let mut max = outline[0];
    for p in outline.iter().chain(guides.iter().flat_map(|g| [&g.start, &g.end])) {
        min = min.min(*p); max = max.max(*p);
    }
    let margin = options.depth.max(options.voxel_size) * 0.75;
    min -= Vec2::splat(margin); max += Vec2::splat(margin);
    for g in guides { let r = Vec2::splat(g.width * 0.5 + margin); min = min.min(g.start.min(g.end) - r); max = max.max(g.start.max(g.end) + r); }
    let mut pitch = options.voxel_size;
    let dims = loop {
        let dims = [((max.x-min.x)/pitch).ceil() as usize + 1,
            ((max.y-min.y)/pitch).ceil() as usize + 1,
            (options.depth/pitch).ceil() as usize + 2];
        if dims.iter().product::<usize>() <= MAX_GRID_POINTS { break dims; }
        pitch *= (dims.iter().product::<usize>() as f64 / MAX_GRID_POINTS as f64).cbrt() as f32 * 1.001;
    };
    let origin = Vec3::new(min.x, min.y, -options.depth * 0.5 - pitch);
    let at = |x: usize, y: usize, z: usize| -> Vec3 { origin + Vec3::new(x as f32, y as f32, z as f32) * pitch };
    let index = |x: usize, y: usize, z: usize| (z*dims[1] + y)*dims[0] + x;
    let mut field = vec![0.0f32; dims.iter().product()];
    for z in 0..dims[2] { for y in 0..dims[1] { for x in 0..dims[0] {
        let p = at(x,y,z);
        let profile = guides.iter().fold(polygon_sdf(Vec2::new(p.x,p.y), outline), |d,g| d.min(capsule_sdf(Vec2::new(p.x,p.y),g)));
        let dz = p.z.abs() - options.depth*0.5;
        let outside = Vec2::new(profile.max(0.0), dz.max(0.0)).length();
        field[index(x,y,z)] = outside + profile.max(dz).min(0.0);
    }}}
    let sample = |x: usize,y: usize,z: usize| field[index(x,y,z)];
    let mut cell_map = vec![u32::MAX; (dims[0]-1)*(dims[1]-1)*(dims[2]-1)];
    let ci = |x:usize,y:usize,z:usize| (z*(dims[1]-1)+y)*(dims[0]-1)+x;
    let mut mesh = MeshData { vertices: Vec::new(), indices: Vec::new() };
    for z in 0..dims[2]-1 { for y in 0..dims[1]-1 { for x in 0..dims[0]-1 {
        let vals = CORNERS.map(|c| sample(x+c[0],y+c[1],z+c[2]));
        if vals.iter().all(|v| *v >= 0.0) || vals.iter().all(|v| *v < 0.0) { continue; }
        let mut pos = Vec3::ZERO; let mut count = 0.0;
        for &(a,b) in &EDGES { let (va,vb)=(vals[a],vals[b]); if (va<0.0)!=(vb<0.0) {
            let t=(va/(va-vb)).clamp(0.0,1.0); let ca=CORNERS[a]; let cb=CORNERS[b];
            pos += at(x+ca[0],y+ca[1],z+ca[2]).lerp(at(x+cb[0],y+cb[1],z+cb[2]),t); count+=1.0;
        }}
        pos /= count;
        let grad = Vec3::new(field_gradient(&sample,x,y,z,0,dims),field_gradient(&sample,x,y,z,1,dims),field_gradient(&sample,x,y,z,2,dims)).normalize_or_zero();
        let idx=mesh.vertices.len() as u32;
        mesh.vertices.push(Vertex { pos:pos.to_array(), normal:grad.to_array(), smooth_normal:grad.to_array(), uv:[0.0;2] });
        cell_map[ci(x,y,z)] = idx;
    }}}
    // Emit one quad around each sign-changing grid edge, winding faces toward increasing SDF.
    for axis in 0..3 {
        let lim=[dims[0]-1,dims[1]-1,dims[2]-1];
        for z in 0..dims[2] { for y in 0..dims[1] { for x in 0..dims[0] {
            let p=[x,y,z]; if p[axis]+1 >= dims[axis] { continue; }
            let mut q=p; q[axis]+=1;
            if (sample(x,y,z)<0.0)==(sample(q[0],q[1],q[2])<0.0) { continue; }
            let (a,b,c,d)=match axis {
                0 if y>0 && z>0 => ([x,y-1,z-1],[x,y,z-1],[x,y,z],[x,y-1,z]),
                1 if x>0 && z>0 => ([x-1,y,z-1],[x-1,y,z],[x,y,z],[x,y,z-1]),
                2 if x>0 && y>0 => ([x-1,y-1,z],[x,y-1,z],[x,y,z],[x-1,y,z]),
                _ => continue,
            };
            if [a,b,c,d].iter().any(|v| v[0]>=lim[0] || v[1]>=lim[1] || v[2]>=lim[2]) {continue;}
            let ids=[cell_map[ci(a[0],a[1],a[2])],cell_map[ci(b[0],b[1],b[2])],cell_map[ci(c[0],c[1],c[2])],cell_map[ci(d[0],d[1],d[2])]];
            if ids.contains(&u32::MAX) {continue;}
            let pa=Vec3::from_array(mesh.vertices[ids[0] as usize].pos); let pb=Vec3::from_array(mesh.vertices[ids[1] as usize].pos); let pc=Vec3::from_array(mesh.vertices[ids[2] as usize].pos);
            let edge=match axis { 0 => Vec3::X, 1 => Vec3::Y, _ => Vec3::Z } * (sample(q[0],q[1],q[2])-sample(x,y,z));
            let _ = (pa, pb, pc);
            emit_surface_nets_quad(&mut mesh, ids, edge);
        }}}
    }
    if mesh.indices.is_empty() { return Err("extrusion produced no surface".into()); }
    Ok(mesh)
}

/// Emits two triangles for a Naive Surface Nets quad `[a,b,c,d]`, orienting outward toward `edge`
/// using the full quad diagonal cross product `(c - a) x (d - b)` and splitting on the shorter diagonal.
pub(crate) fn emit_surface_nets_quad(mesh: &mut MeshData, ids: [u32; 4], edge: Vec3) {
    let pa = Vec3::from_array(mesh.vertices[ids[0] as usize].pos);
    let pb = Vec3::from_array(mesh.vertices[ids[1] as usize].pos);
    let pc = Vec3::from_array(mesh.vertices[ids[2] as usize].pos);
    let pd = Vec3::from_array(mesh.vertices[ids[3] as usize].pos);
    let order = if (pc - pa).cross(pd - pb).dot(edge) >= 0.0 {
        ids
    } else {
        [ids[3], ids[2], ids[1], ids[0]]
    };
    let o0 = Vec3::from_array(mesh.vertices[order[0] as usize].pos);
    let o1 = Vec3::from_array(mesh.vertices[order[1] as usize].pos);
    let o2 = Vec3::from_array(mesh.vertices[order[2] as usize].pos);
    let o3 = Vec3::from_array(mesh.vertices[order[3] as usize].pos);
    if o0.distance_squared(o2) <= o1.distance_squared(o3) {
        mesh.indices.extend_from_slice(&[order[0], order[1], order[2], order[0], order[2], order[3]]);
    } else {
        mesh.indices.extend_from_slice(&[order[0], order[1], order[3], order[1], order[2], order[3]]);
    }
}

/// Dilates opaque foreground RGB outward into transparent texels (`alpha <= 128`) and sets all texel
/// alphas to `255`, preventing white/empty border bleed on side faces and SDF boundary vertices.
pub(crate) fn dilate_opaque_rgb_solid(w: usize, h: usize, rgba: &mut [u8], passes: usize) {
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return;
    }
    let has_solid = rgba.chunks_exact(4).any(|px| px[3] >= 235);
    let alpha_cut = if has_solid { 235u8 } else { 128u8 };
    let mut filled = vec![false; w * h];
    for i in 0..w * h {
        filled[i] = rgba[i * 4 + 3] >= alpha_cut;
    }
    let mut next_rgb = rgba.to_vec();
    let mut next_filled = filled.clone();
    for _ in 0..passes {
        let mut changed = false;
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if filled[idx] {
                    continue;
                }
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                let mut cnt = 0u32;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            let nidx = (ny as usize) * w + (nx as usize);
                            if filled[nidx] {
                                sum_r += rgba[nidx * 4] as u32;
                                sum_g += rgba[nidx * 4 + 1] as u32;
                                sum_b += rgba[nidx * 4 + 2] as u32;
                                cnt += 1;
                            }
                        }
                    }
                }
                if cnt > 0 {
                    next_rgb[idx * 4] = (sum_r / cnt) as u8;
                    next_rgb[idx * 4 + 1] = (sum_g / cnt) as u8;
                    next_rgb[idx * 4 + 2] = (sum_b / cnt) as u8;
                    next_filled[idx] = true;
                    changed = true;
                }
            }
        }
        rgba.copy_from_slice(&next_rgb);
        filled.copy_from_slice(&next_filled);
        if !changed {
            break;
        }
    }
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 255;
    }
}

pub(crate) fn field_gradient(sample: &impl Fn(usize,usize,usize)->f32,x:usize,y:usize,z:usize,axis:usize,dims:[usize;3])->f32 {
    let p=[x,y,z]; if p[axis]==0 || p[axis]+1 >= dims[axis] { return 0.0; }
    let mut a=p; let mut b=p; a[axis]-=1; b[axis]+=1;
    // Boundary-safe caller grid uses at least one exterior sample; edge gradients are zeroed.
    (sample(b[0],b[1],b[2])-sample(a[0],a[1],a[2]))*0.5
}
fn polygon_sdf(p:Vec2, poly:&[Vec2])->f32 {
    let mut d=f32::INFINITY; let mut inside=false;
    for i in 0..poly.len() { let a=poly[i]; let b=poly[(i+1)%poly.len()];
        let ab=b-a; let t=((p-a).dot(ab)/ab.length_squared().max(1e-20)).clamp(0.0,1.0);
        d=d.min(p.distance(a+ab*t));
        if (a.y>p.y)!=(b.y>p.y) && p.x < (b.x-a.x)*(p.y-a.y)/(b.y-a.y)+a.x {inside=!inside;}
    }
    if inside {-d} else {d}
}
fn capsule_sdf(p:Vec2,g:&GuideCurve)->f32 {
    let ab=g.end-g.start; let t=((p-g.start).dot(ab)/ab.length_squared().max(1e-20)).clamp(0.0,1.0);
    p.distance(g.start+ab*t)-g.width*0.5
}

/// Encodes indexed positions, normals, and triangle indices as a binary glTF 2.0 GLB.
pub fn mesh_to_glb(mesh: &MeshData) -> Result<Vec<u8>, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() || mesh.indices.len() % 3 != 0
        || mesh.indices.iter().any(|i| *i as usize >= mesh.vertices.len()) {
        return Err("mesh must contain valid indexed triangles".into());
    }
    if mesh.vertices.iter().any(|v| v.pos.iter().chain(v.normal.iter()).any(|x| !x.is_finite())) {
        return Err("mesh positions and normals must be finite".into());
    }
    let vertex_count = mesh.vertices.len();
    let index_count = mesh.indices.len();
    let use_u16 = vertex_count <= u16::MAX as usize;
    let index_bytes = if use_u16 { 2usize } else { 4usize };
    let pos_len = vertex_count.checked_mul(12).ok_or("GLB too large")?;
    let index_len = index_count.checked_mul(index_bytes).ok_or("GLB too large")?;
    let bin_capacity = pos_len.checked_mul(2).and_then(|n| n.checked_add(index_len)).and_then(|n| n.checked_add(8)).ok_or("GLB too large")?;
    let mut bin = Vec::with_capacity(bin_capacity);
    for v in &mesh.vertices { for f in v.pos { bin.extend_from_slice(&f.to_le_bytes()); } }
    let norm_offset = bin.len();
    for v in &mesh.vertices {
        let normal = Vec3::from_array(v.normal).normalize_or_zero();
        for f in normal.to_array() { bin.extend_from_slice(&f.to_le_bytes()); }
    }
    let idx_offset = bin.len();
    if use_u16 { for i in &mesh.indices { bin.extend_from_slice(&(*i as u16).to_le_bytes()); } }
    else { for i in &mesh.indices { bin.extend_from_slice(&i.to_le_bytes()); } }
    while bin.len() % 4 != 0 { bin.push(0); }
    let min = mesh.vertices.iter().fold([f32::INFINITY; 3], |mut a, v| { for i in 0..3 { a[i] = a[i].min(v.pos[i]); } a });
    let max = mesh.vertices.iter().fold([f32::NEG_INFINITY; 3], |mut a, v| { for i in 0..3 { a[i] = a[i].max(v.pos[i]); } a });
    let component = if use_u16 { 5123 } else { 5125 };
    let doc = json!({"asset":{"version":"2.0","generator":"Aetheria clean-room sdf_extrude"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"indices":2}]}],"buffers":[{"byteLength":bin.len()}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":pos_len,"target":34962},{"buffer":0,"byteOffset":norm_offset,"byteLength":pos_len,"target":34962},{"buffer":0,"byteOffset":idx_offset,"byteLength":index_len,"target":34963}],"accessors":[{"bufferView":0,"componentType":5126,"count":vertex_count,"type":"VEC3","min":min,"max":max},{"bufferView":1,"componentType":5126,"count":vertex_count,"type":"VEC3"},{"bufferView":2,"componentType":component,"count":index_count,"type":"SCALAR"}]});
    let mut js = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while js.len() % 4 != 0 { js.push(b' '); }
    let total = 12usize.checked_add(8 + js.len()).and_then(|n| n.checked_add(8 + bin.len())).ok_or("GLB too large")?;
    let total_u32 = u32::try_from(total).map_err(|_| "GLB exceeds 4 GiB")?;
    let json_len = u32::try_from(js.len()).map_err(|_| "GLB exceeds 4 GiB")?;
    let bin_len = u32::try_from(bin.len()).map_err(|_| "GLB exceeds 4 GiB")?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF"); out.extend_from_slice(&2u32.to_le_bytes()); out.extend_from_slice(&total_u32.to_le_bytes());
    out.extend_from_slice(&json_len.to_le_bytes()); out.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); out.extend(js);
    out.extend_from_slice(&bin_len.to_le_bytes()); out.extend_from_slice(&0x004E4942u32.to_le_bytes()); out.extend(bin);
    Ok(out)
}

/// Exports GLB and StageSpec-compatible prop; caller persists GLB through isolated asset API,
/// uploads mesh under `mesh_key`, then includes returned prop in `StageSpec.props`.
pub fn export_stage_prop(
    mesh_key: u64,
    mesh: &MeshData,
    id: impl Into<String>,
    pos: [f32; 3],
    scale: f32,
    color: Option<String>,
) -> Result<(Vec<u8>, crate::schema::PropSpec), String> {
    Ok((mesh_to_glb(mesh)?, stage_prop(mesh_key, id, pos, scale, color)))
}

/// Creates StageSpec-compatible prop referencing mesh uploaded with `RigRenderer::upload_mesh`.
pub fn stage_prop(mesh_key: u64, id: impl Into<String>, pos: [f32; 3], scale: f32, color: Option<String>) -> crate::schema::PropSpec {
    crate::schema::PropSpec {
        id: id.into(),
        kind: format!("sdf_mesh:{mesh_key}"),
        pos,
        scale,
        color,
        ..Default::default()
    }
}

/// Computes fast two-pass Chamfer/Euclidean 2D signed distance in pixel units over foreground alpha (`> 128`).
pub(crate) fn compute_2d_alpha_sdf(w: usize, h: usize, rgba: &[u8]) -> (Vec<f32>, f32) {
    let n = w * h;
    let inf = 1e6f32;
    let mut dist_in = vec![inf; n];
    let mut dist_out = vec![inf; n];
    for i in 0..n {
        if rgba[i * 4 + 3] > 128 {
            dist_out[i] = 0.0;
        } else {
            dist_in[i] = 0.0;
        }
    }

    let relax = |dist: &mut Vec<f32>| {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let mut d = dist[i];
                if x > 0 {
                    d = d.min(dist[i - 1] + 1.0);
                    if y > 0 {
                        d = d.min(dist[i - w - 1] + 1.4142135);
                    }
                }
                if y > 0 {
                    d = d.min(dist[i - w] + 1.0);
                    if x + 1 < w {
                        d = d.min(dist[i - w + 1] + 1.4142135);
                    }
                }
                dist[i] = d;
            }
        }
        for y in (0..h).rev() {
            for x in (0..w).rev() {
                let i = y * w + x;
                let mut d = dist[i];
                if x + 1 < w {
                    d = d.min(dist[i + 1] + 1.0);
                    if y + 1 < h {
                        d = d.min(dist[i + w + 1] + 1.4142135);
                    }
                }
                if y + 1 < h {
                    d = d.min(dist[i + w] + 1.0);
                    if x > 0 {
                        d = d.min(dist[i + w - 1] + 1.4142135);
                    }
                }
                dist[i] = d;
            }
        }
    };

    relax(&mut dist_in);
    relax(&mut dist_out);

    let mut sdf = vec![0.0f32; n];
    let mut max_interior = 0.0f32;
    for i in 0..n {
        if rgba[i * 4 + 3] > 128 {
            sdf[i] = -dist_in[i];
            if dist_in[i] > max_interior {
                max_interior = dist_in[i];
            }
        } else {
            sdf[i] = dist_out[i];
        }
    }
    (sdf, max_interior.max(1.0))
}

pub(crate) fn bilinear_sample_sdf(sdf: &[f32], w: usize, h: usize, u: f32, v_top_down: f32) -> f32 {
    if u < 0.0 || u > 1.0 || v_top_down < 0.0 || v_top_down > 1.0 {
        let dx = if u < 0.0 { -u * w as f32 } else if u > 1.0 { (u - 1.0) * w as f32 } else { 0.0 };
        let dy = if v_top_down < 0.0 {
            -v_top_down * h as f32
        } else if v_top_down > 1.0 {
            (v_top_down - 1.0) * h as f32
        } else {
            0.0
        };
        return (dx * dx + dy * dy).sqrt().max(1.0);
    }
    let fx = (u * (w - 1) as f32).clamp(0.0, (w - 1) as f32);
    let fy = (v_top_down * (h - 1) as f32).clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let s00 = sdf[y0 * w + x0];
    let s10 = sdf[y0 * w + x1];
    let s01 = sdf[y1 * w + x0];
    let s11 = sdf[y1 * w + x1];
    let sx0 = s00 + (s10 - s00) * tx;
    let sx1 = s01 + (s11 - s01) * tx;
    sx0 + (sx1 - sx0) * ty
}

/// Keys solid opaque corner backgrounds cleanly when missing alpha and crops tightly around the foreground,
/// also returning horizontal crop origin `x0` for centerline projection alignment.
pub(crate) fn prepare_keyed_cropped_rgba_with_offset(
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<(u32, u32, u32, Vec<u8>), String> {
    if w < 4 || h < 4 || rgba.len() != (w as usize) * (h as usize) * 4 {
        return Err("Invalid source RGBA dimensions for foreground extraction".into());
    }
    let mut frame = RgbaFrame {
        width: w,
        height: h,
        rgba: rgba.to_vec(),
    };
    let wu = w as usize;
    let hu = h as usize;
    let corner_alphas = [
        frame.rgba[3],
        frame.rgba[(wu - 1) * 4 + 3],
        frame.rgba[((hu - 1) * wu) * 4 + 3],
        frame.rgba[((hu - 1) * wu + (wu - 1)) * 4 + 3],
    ];
    if corner_alphas.iter().all(|&a| a > 200) {
        let key = detect_corner_key_rgb(&frame);
        soft_matte_key_frame(&mut frame, key, 0.11);
        clear_enclosed_flat_holes(&mut frame, key, 0.11);
    }

    let mut min_x = wu;
    let mut min_y = hu;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    for y in 0..hu {
        for x in 0..wu {
            if frame.rgba[(y * wu + x) * 4 + 3] > 64 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return Err("No opaque foreground pixels found in source image".into());
    }

    let pad = 3usize;
    let x0 = min_x.saturating_sub(pad);
    let y0 = min_y.saturating_sub(pad);
    let x1 = (max_x + pad).min(wu - 1);
    let y1 = (max_y + pad).min(hu - 1);
    let cw = (x1 - x0 + 1) as u32;
    let ch = (y1 - y0 + 1) as u32;
    let mut crop_rgba = vec![0u8; (cw * ch * 4) as usize];
    for cy in 0..(ch as usize) {
        let src_start = ((y0 + cy) * wu + x0) * 4;
        let dst_start = cy * (cw as usize) * 4;
        crop_rgba[dst_start..dst_start + (cw as usize) * 4]
            .copy_from_slice(&frame.rgba[src_start..src_start + (cw as usize) * 4]);
    }
    Ok((cw, ch, x0 as u32, crop_rgba))
}

/// Keys solid opaque corner backgrounds cleanly when missing alpha and crops tightly around the foreground.
pub(crate) fn prepare_keyed_cropped_rgba(
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<(u32, u32, Vec<u8>), String> {
    let (cw, ch, _x0, crop) = prepare_keyed_cropped_rgba_with_offset(w, h, rgba)?;
    Ok((cw, ch, crop))
}

/// Chickxel-inspired 2D-to-3D `PixelModel.Round` reconstruction from a raster image:
/// keys opaque solid borders cleanly (if non-transparent), computes smoothed 2D alpha SDF + rounded depth bulge,
/// surfaces via Naive Surface Nets with planar UV coordinates, and returns `(MeshData, cropped_w, cropped_h, cropped_rgba)`.
pub fn extrude_rgba_image(
    w: u32,
    h: u32,
    rgba: &[u8],
    options: &ExtrudeOptions,
) -> Result<(MeshData, u32, u32, Vec<u8>), String> {
    if !options.depth.is_finite() || options.depth <= 0.0 || !options.voxel_size.is_finite() || options.voxel_size <= 0.0 {
        return Err("depth and voxel_size must be finite positive numbers".into());
    }
    let (cw, ch, mut crop_rgba) = prepare_keyed_cropped_rgba(w, h, rgba)?;

    let (sdf_px, max_in_px) = compute_2d_alpha_sdf(cw as usize, ch as usize, &crop_rgba);
    let world_h = 1.60f32;
    let px_to_m = world_h / (ch as f32).max(1.0);
    let world_w = (cw as f32) * px_to_m;
    let half_w = world_w * 0.5;
    let half_depth = (options.depth * 0.5).clamp(0.05, 0.45);
    let margin = half_depth.max(options.voxel_size) * 0.65;

    let min_pt = Vec2::new(-half_w - margin, -margin);
    let max_pt = Vec2::new(half_w + margin, world_h + margin);
    let mut pitch = options.voxel_size.clamp(0.015, 0.08);
    let dims = loop {
        let d = [
            ((max_pt.x - min_pt.x) / pitch).ceil() as usize + 1,
            ((max_pt.y - min_pt.y) / pitch).ceil() as usize + 1,
            ((half_depth * 2.0 + margin * 2.0) / pitch).ceil() as usize + 1,
        ];
        if d.iter().product::<usize>() <= MAX_GRID_POINTS {
            break d;
        }
        pitch *= (d.iter().product::<usize>() as f64 / MAX_GRID_POINTS as f64).cbrt() as f32 * 1.005;
    };

    let origin = Vec3::new(min_pt.x, min_pt.y, -half_depth - margin);
    let at = |x: usize, y: usize, z: usize| -> Vec3 {
        origin + Vec3::new(x as f32, y as f32, z as f32) * pitch
    };
    let index = |x: usize, y: usize, z: usize| (z * dims[1] + y) * dims[0] + x;
    let mut field = vec![0.0f32; dims.iter().product()];

    let bulge_rad_m = (max_in_px * px_to_m).max(0.04);
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let p = at(x, y, z);
                let u = (p.x + half_w) / world_w.max(1e-5);
                let v_top = 1.0 - (p.y / world_h);
                let d2d_m = bilinear_sample_sdf(&sdf_px, cw as usize, ch as usize, u, v_top) * px_to_m;
                let t_in = ((-d2d_m) / bulge_rad_m).clamp(0.0, 1.0);
                let local_half_z = half_depth * (0.28 + 0.72 * (2.0 * t_in - t_in * t_in).sqrt());
                let dz = p.z.abs() - local_half_z;
                let outside = Vec2::new(d2d_m.max(0.0), dz.max(0.0)).length();
                field[index(x, y, z)] = outside + d2d_m.max(dz).min(0.0);
            }
        }
    }

    let sample = |x: usize, y: usize, z: usize| field[index(x, y, z)];
    let mut cell_map = vec![u32::MAX; (dims[0] - 1) * (dims[1] - 1) * (dims[2] - 1)];
    let ci = |x: usize, y: usize, z: usize| (z * (dims[1] - 1) + y) * (dims[0] - 1) + x;
    let mut mesh = MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };

    for z in 0..dims[2] - 1 {
        for y in 0..dims[1] - 1 {
            for x in 0..dims[0] - 1 {
                let vals = CORNERS.map(|c| sample(x + c[0], y + c[1], z + c[2]));
                if vals.iter().all(|v| *v >= 0.0) || vals.iter().all(|v| *v < 0.0) {
                    continue;
                }
                let mut pos = Vec3::ZERO;
                let mut count: f32 = 0.0;
                for &(a, b) in &EDGES {
                    let (va, vb) = (vals[a], vals[b]);
                    if (va < 0.0) != (vb < 0.0) {
                        let t = (va / (va - vb)).clamp(0.0, 1.0);
                        let ca = CORNERS[a];
                        let cb = CORNERS[b];
                        pos += at(x + ca[0], y + ca[1], z + ca[2])
                            .lerp(at(x + cb[0], y + cb[1], z + cb[2]), t);
                        count += 1.0;
                    }
                }
                pos /= count.max(1.0);
                let grad = Vec3::new(
                    field_gradient(&sample, x, y, z, 0, dims),
                    field_gradient(&sample, x, y, z, 1, dims),
                    field_gradient(&sample, x, y, z, 2, dims),
                )
                .normalize_or_zero();
                let u = ((pos.x + half_w) / world_w.max(1e-5)).clamp(0.0, 1.0);
                let v = (1.0 - pos.y / world_h).clamp(0.0, 1.0);
                let idx = mesh.vertices.len() as u32;
                mesh.vertices.push(Vertex {
                    pos: pos.to_array(),
                    normal: grad.to_array(),
                    smooth_normal: grad.to_array(),
                    uv: [u, v],
                });
                cell_map[ci(x, y, z)] = idx;
            }
        }
    }

    for axis in 0..3 {
        let lim = [dims[0] - 1, dims[1] - 1, dims[2] - 1];
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let p = [x, y, z];
                    if p[axis] + 1 >= dims[axis] {
                        continue;
                    }
                    let mut q = p;
                    q[axis] += 1;
                    if (sample(x, y, z) < 0.0) == (sample(q[0], q[1], q[2]) < 0.0) {
                        continue;
                    }
                    let (a, b, c, d) = match axis {
                        0 if y > 0 && z > 0 => ([x, y - 1, z - 1], [x, y, z - 1], [x, y, z], [x, y - 1, z]),
                        1 if x > 0 && z > 0 => ([x - 1, y, z - 1], [x - 1, y, z], [x, y, z], [x, y, z - 1]),
                        2 if x > 0 && y > 0 => ([x - 1, y - 1, z], [x, y - 1, z], [x, y, z], [x - 1, y, z]),
                        _ => continue,
                    };
                    if [a, b, c, d]
                        .iter()
                        .any(|v| v[0] >= lim[0] || v[1] >= lim[1] || v[2] >= lim[2])
                    {
                        continue;
                    }
                    let ids = [
                        cell_map[ci(a[0], a[1], a[2])],
                        cell_map[ci(b[0], b[1], b[2])],
                        cell_map[ci(c[0], c[1], c[2])],
                        cell_map[ci(d[0], d[1], d[2])],
                    ];
                    if ids.contains(&u32::MAX) {
                        continue;
                    }
                    let edge = match axis {
                        0 => Vec3::X,
                        1 => Vec3::Y,
                        _ => Vec3::Z,
                    } * (sample(q[0], q[1], q[2]) - sample(x, y, z));
                    emit_surface_nets_quad(&mut mesh, ids, edge);
                }
            }
        }
    }

    if mesh.indices.is_empty() {
        return Err("Image SDF extrusion produced empty surface".into());
    }
    dilate_opaque_rgb_solid(cw as usize, ch as usize, &mut crop_rgba, 16);
    mesh.compute_welded_smooth_normals();
    Ok((mesh, cw, ch, crop_rgba))
}

/// Encodes a `MeshData` with planar UV coordinates and an embedded PNG RGBA texture as binary glTF 2.0 `.glb`.
pub fn mesh_to_textured_glb(
    mesh: &MeshData,
    tex_w: u32,
    tex_h: u32,
    tex_rgba: &[u8],
) -> Result<Vec<u8>, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() || mesh.indices.len() % 3 != 0 {
        return Err("mesh must contain valid indexed triangles".into());
    }
    let png_bytes = crate::encode_rgba_png(tex_w, tex_h, tex_rgba.to_vec())?;
    let vertex_count = mesh.vertices.len();
    let index_count = mesh.indices.len();
    let use_u16 = vertex_count <= u16::MAX as usize;
    let index_bytes = if use_u16 { 2usize } else { 4usize };
    let pos_len = vertex_count * 12;
    let uv_len = vertex_count * 8;
    let index_len = index_count * index_bytes;

    let mut bin = Vec::with_capacity(pos_len * 2 + uv_len + index_len + png_bytes.len() + 16);
    for v in &mesh.vertices {
        for f in v.pos {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let norm_offset = bin.len();
    for v in &mesh.vertices {
        let normal = Vec3::from_array(v.normal).normalize_or_zero();
        for f in normal.to_array() {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let uv_offset = bin.len();
    for v in &mesh.vertices {
        for f in v.uv {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let idx_offset = bin.len();
    if use_u16 {
        for i in &mesh.indices {
            bin.extend_from_slice(&(*i as u16).to_le_bytes());
        }
    } else {
        for i in &mesh.indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let img_offset = bin.len();
    let img_len = png_bytes.len();
    bin.extend_from_slice(&png_bytes);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let min = mesh.vertices.iter().fold([f32::INFINITY; 3], |mut a, v| {
        for i in 0..3 {
            a[i] = a[i].min(v.pos[i]);
        }
        a
    });
    let max = mesh.vertices.iter().fold([f32::NEG_INFINITY; 3], |mut a, v| {
        for i in 0..3 {
            a[i] = a[i].max(v.pos[i]);
        }
        a
    });
    let component = if use_u16 { 5123 } else { 5125 };
    let doc = json!({
        "asset": { "version": "2.0", "generator": "Aetheria clean-room PixelModel SDF extrude" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "materials": [{
            "doubleSided": true,
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.0,
                "roughnessFactor": 0.88
            }
        }],
        "textures": [{ "source": 0 }],
        "images": [{ "bufferView": 4, "mimeType": "image/png" }],
        "meshes": [{
            "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "material": 0
            }]
        }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": pos_len, "target": 34962 },
            { "buffer": 0, "byteOffset": norm_offset, "byteLength": pos_len, "target": 34962 },
            { "buffer": 0, "byteOffset": uv_offset, "byteLength": uv_len, "target": 34962 },
            { "buffer": 0, "byteOffset": idx_offset, "byteLength": index_len, "target": 34963 },
            { "buffer": 0, "byteOffset": img_offset, "byteLength": img_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": vertex_count, "type": "VEC3", "min": min, "max": max },
            { "bufferView": 1, "componentType": 5126, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": vertex_count, "type": "VEC2" },
            { "bufferView": 3, "componentType": component, "count": index_count, "type": "SCALAR" }
        ]
    });

    let mut js = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12usize + 8 + js.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend(js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend(bin);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polygon_extrudes_and_exports_valid_glb_header() {
        let poly=[Vec2::new(-0.5,-0.5),Vec2::new(0.5,-0.5),Vec2::new(0.5,0.5),Vec2::new(-0.5,0.5)];
        let mesh=extrude_sketch(&poly,&[],&ExtrudeOptions{voxel_size:0.15,depth:0.3}).unwrap();
        assert!(!mesh.vertices.is_empty() && mesh.indices.len()>=36 && mesh.indices.len()%3==0);
        assert!(mesh.vertices.iter().all(|v|v.normal.iter().all(|x|x.is_finite())));
        let glb=mesh_to_glb(&mesh).unwrap(); assert_eq!(&glb[..4],b"glTF"); assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,glb.len());
        let json_len=u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let doc = serde_json::from_slice::<serde_json::Value>(&glb[20..20+json_len]).unwrap();
        assert_eq!(doc["asset"]["version"], "2.0");
        assert_eq!(doc["accessors"][0]["count"], mesh.vertices.len());
        assert_eq!(doc["accessors"][2]["count"], mesh.indices.len());
        assert_eq!(doc["bufferViews"][1]["byteLength"], mesh.vertices.len() * 12);
        assert_eq!(doc["bufferViews"][2]["byteLength"], mesh.indices.len() * 2);
        assert_eq!(glb.len() % 4, 0);
    }
    #[test]
    fn invalid_outline_rejected() { assert!(extrude_sketch(&[],&[],&ExtrudeOptions::default()).is_err()); }

    #[test]
    fn image_extrudes_with_uv_and_embedded_png_texture() {
        let w = 24u32;
        let h = 32u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let p = ((y * w + x) * 4) as usize;
                let fg = x >= 6 && x < 18 && y >= 4 && y < 28;
                rgba[p..p + 4].copy_from_slice(if fg { &[215, 95, 85, 255] } else { &[255, 255, 255, 255] });
            }
        }
        let (mesh, cw, ch, crop) = extrude_rgba_image(w, h, &rgba, &ExtrudeOptions { voxel_size: 0.06, depth: 0.32 }).unwrap();
        assert!(!mesh.vertices.is_empty() && !mesh.indices.is_empty());
        assert!(mesh.vertices.iter().any(|v| v.uv[0] > 0.1 && v.uv[1] > 0.1));
        let glb = mesh_to_textured_glb(&mesh, cw, ch, &crop).unwrap();
        let loaded = crate::gltf_model::LoadedGltfModel::load_from_bytes(&glb, "test.glb").unwrap();
        assert_eq!(loaded.textures.len(), 1);
        assert_eq!(loaded.textures[0].width, cw);
        assert_eq!(loaded.textures[0].height, ch);
    }
}
