//! Clean-room signed-distance extrusion of a 2D polygon and guide segments.
use crate::mesh::{MeshData, Vertex};
use glam::{Vec2, Vec3};
use serde_json::json;

const MAX_GRID_POINTS: usize = 3_000_000;
const EDGES: [(usize, usize); 12] = [
    (0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7),
];
const CORNERS: [[usize; 3]; 8] = [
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
    let mut dims = [0usize; 3];
    loop {
        dims = [((max.x-min.x)/pitch).ceil() as usize + 1,
            ((max.y-min.y)/pitch).ceil() as usize + 1,
            (options.depth/pitch).ceil() as usize + 2];
        if dims.iter().product::<usize>() <= MAX_GRID_POINTS { break; }
        pitch *= (dims.iter().product::<usize>() as f64 / MAX_GRID_POINTS as f64).cbrt() as f32 * 1.001;
    }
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
            let order=if (pb-pa).cross(pc-pa).dot(edge)>=0.0 {ids} else {[ids[3],ids[2],ids[1],ids[0]]};
            mesh.indices.extend_from_slice(&[order[0],order[1],order[2],order[0],order[2],order[3]]);
        }}}
    }
    if mesh.indices.is_empty() { return Err("extrusion produced no surface".into()); }
    Ok(mesh)
}

fn field_gradient(sample: &impl Fn(usize,usize,usize)->f32,x:usize,y:usize,z:usize,axis:usize,dims:[usize;3])->f32 {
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
}
