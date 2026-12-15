//! Pure-Rust FBX (`.fbx` binary v7100–v7700 and ASCII) mesh importer.
//!
//! Parses `Geometry` `"Mesh"` nodes (`Vertices`, `PolygonVertexIndex`,
//! `LayerElementUV` `UV`/`UVIndex`), applies connected `Model` local
//! TRS transforms (`Lcl Translation`/`Lcl Rotation`/`Lcl Scaling`), and
//! constructs clean welded [`PolyMesh`] geometry with UVs and material slots.
//!
//! [`read_fbx_rigged_bytes_with_limits`] additionally returns the rig
//! side-channel (GEO-03): `LimbNode` bones with local TRS, parent links
//! and bind-pose/TransformLink matrices, Skin/Cluster deformer weights
//! remapped onto the welded mesh vertices, and `AnimationCurve` keyframes
//! (times converted from FBX KTime ticks at 46186158000/second) resolved
//! through their `OP` connections to `Lcl Translation/Rotation/Scaling`
//! channels. Blendshape deformers are not interpreted.

use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, PolyMesh};
use crate::nodes::io_formats::inflate_zlib_limited;
use smallvec::SmallVec;
use std::collections::HashMap;

const FBX_BINARY_MAGIC: &[u8; 21] = b"Kaydara FBX Binary  \x00";

#[derive(Debug, Clone)]
#[expect(
    dead_code,
    reason = "Binary FBX property parser decodes all FBX record tag types even when mesh importer reads array/scalar/string values"
)]
enum FbxProp {
    I16(i16),
    Bool(bool),
    I32(i32),
    F32(f32),
    F64(f64),
    I64(i64),
    Str(String),
    F64Arr(Vec<f64>),
    I32Arr(Vec<i32>),
    I64Arr(Vec<i64>),
}

#[derive(Debug, Clone)]
struct FbxNode {
    name: String,
    props: Vec<FbxProp>,
    children: Vec<FbxNode>,
}

fn read_u16_le(b: &[u8], pos: &mut usize) -> Result<u16, String> {
    let s = b.get(*pos..*pos + 2).ok_or("FBX unexpected EOF (u16)")?;
    *pos += 2;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(b: &[u8], pos: &mut usize) -> Result<u32, String> {
    let s = b.get(*pos..*pos + 4).ok_or("FBX unexpected EOF (u32)")?;
    *pos += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(b: &[u8], pos: &mut usize) -> Result<u64, String> {
    let s = b.get(*pos..*pos + 8).ok_or("FBX unexpected EOF (u64)")?;
    *pos += 8;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

/// Hard cap for one decompressed FBX array payload (audit F29).
const MAX_FBX_ARRAY_BYTES: usize = 256 * 1024 * 1024;

fn read_array_raw(b: &[u8], pos: &mut usize, elem_size: usize) -> Result<(usize, Vec<u8>), String> {
    let count = read_u32_le(b, pos)? as usize;
    let encoding = read_u32_le(b, pos)?;
    let comp_len = read_u32_le(b, pos)? as usize;
    let slice = b.get(*pos..*pos + comp_len).ok_or("FBX array EOF")?;
    *pos += comp_len;
    // Audit F29: bound decompression by the declared element payload
    // (and an absolute cap) instead of inflating unboundedly first.
    let expected = count.checked_mul(elem_size).ok_or("FBX array overflow")?;
    if expected > MAX_FBX_ARRAY_BYTES {
        return Err("FBX array payload exceeds 256MB safety cap".into());
    }
    let raw = if encoding == 0 {
        slice.to_vec()
    } else if encoding == 1 {
        inflate_zlib_limited(slice, expected).map_err(|e| format!("FBX zlib array: {e}"))?
    } else {
        return Err(format!("FBX unsupported array encoding {encoding}"));
    };
    if raw.len() < expected {
        return Err("FBX array payload smaller than expected element count".into());
    }
    // Audit EF-N6: uncompressed payloads must match the declared size
    // exactly; trailing garbage indicates a corrupt length field.
    if encoding == 0 && raw.len() != expected {
        return Err("FBX array payload length does not match declared element count".into());
    }
    Ok((count, raw))
}

fn read_fbx_prop(b: &[u8], pos: &mut usize) -> Result<FbxProp, String> {
    let ty = *b.get(*pos).ok_or("FBX EOF at prop type")? as char;
    *pos += 1;
    match ty {
        'Y' => Ok(FbxProp::I16(read_u16_le(b, pos)? as i16)),
        'C' => {
            let v = *b.get(*pos).ok_or("FBX EOF bool")? != 0;
            *pos += 1;
            Ok(FbxProp::Bool(v))
        }
        'I' => Ok(FbxProp::I32(read_u32_le(b, pos)? as i32)),
        'F' => Ok(FbxProp::F32(f32::from_bits(read_u32_le(b, pos)?))),
        'D' => Ok(FbxProp::F64(f64::from_bits(read_u64_le(b, pos)?))),
        'L' => Ok(FbxProp::I64(read_u64_le(b, pos)? as i64)),
        'S' | 'R' => {
            let len = read_u32_le(b, pos)? as usize;
            let s = b.get(*pos..*pos + len).ok_or("FBX string/raw EOF")?;
            *pos += len;
            Ok(FbxProp::Str(String::from_utf8_lossy(s).into_owned()))
        }
        'f' => {
            let (cnt, raw) = read_array_raw(b, pos, 4)?;
            let v = raw.chunks_exact(4).take(cnt)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64)
                .collect();
            Ok(FbxProp::F64Arr(v))
        }
        'd' => {
            let (cnt, raw) = read_array_raw(b, pos, 8)?;
            let v = raw.chunks_exact(8).take(cnt)
                .map(|c| f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
                .collect();
            Ok(FbxProp::F64Arr(v))
        }
        'i' => {
            let (cnt, raw) = read_array_raw(b, pos, 4)?;
            let v = raw.chunks_exact(4).take(cnt)
                .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            Ok(FbxProp::I32Arr(v))
        }
        'l' => {
            let (cnt, raw) = read_array_raw(b, pos, 8)?;
            let v = raw.chunks_exact(8).take(cnt)
                .map(|c| i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
                .collect();
            Ok(FbxProp::I64Arr(v))
        }
        'b' => {
            let (cnt, raw) = read_array_raw(b, pos, 1)?;
            Ok(FbxProp::I32Arr(raw.into_iter().take(cnt).map(|v| v as i32).collect()))
        }
        other => Err(format!("FBX unknown property type '{other}'")),
    }
}

/// Maximum FBX node nesting depth (audit F29: recursive parser guard).
const MAX_FBX_NODE_DEPTH: usize = 128;

fn read_fbx_node(b: &[u8], pos: &mut usize, v7500: bool, depth: usize) -> Result<Option<FbxNode>, String> {
    if depth > MAX_FBX_NODE_DEPTH {
        return Err(format!("FBX node nesting exceeds depth limit ({MAX_FBX_NODE_DEPTH})"));
    }
    let sentinel_len = if v7500 { 25usize } else { 13usize };
    if *pos + sentinel_len > b.len() {
        return Err("FBX truncated node header".into());
    }
    let (end_offset, num_props, _prop_list_len) = if v7500 {
        (
            read_u64_le(b, pos)? as usize,
            read_u64_le(b, pos)? as usize,
            read_u64_le(b, pos)? as usize,
        )
    } else {
        (
            read_u32_le(b, pos)? as usize,
            read_u32_le(b, pos)? as usize,
            read_u32_le(b, pos)? as usize,
        )
    };
    let name_len = *b.get(*pos).ok_or("FBX node name len EOF")? as usize;
    *pos += 1;
    if end_offset == 0 && name_len == 0 {
        return Ok(None);
    }
    let name_bytes = b.get(*pos..*pos + name_len).ok_or("FBX node name EOF")?;
    *pos += name_len;
    let name = String::from_utf8_lossy(name_bytes).into_owned();
    let mut props = Vec::with_capacity(num_props.min(64));
    for _ in 0..num_props {
        props.push(read_fbx_prop(b, pos)?);
    }
    let mut children = Vec::new();
    if *pos < end_offset {
        if end_offset > b.len() {
            return Err("FBX node end_offset exceeds input".into());
        }
        while *pos + sentinel_len <= end_offset {
            match read_fbx_node(b, pos, v7500, depth + 1)? {
                Some(child) => children.push(child),
                None => break,
            }
        }
        *pos = end_offset;
    }
    Ok(Some(FbxNode { name, props, children }))
}

struct ParsedFbxGeom {
    id: i64,
    verts: Vec<Vec3>,
    poly_idx: Vec<i32>,
    uvs: Vec<[f32; 2]>,
    uv_idx: Vec<i32>,
    uv_by_vert: bool,
    normals: Vec<Vec3>,
    norm_idx: Vec<i32>,
    norm_by_vert: bool,
    mat_indices: Vec<i32>,
}

/// One `LimbNode` bone from an FBX rig (GEO-03).
#[derive(Debug, Clone)]
pub struct FbxBone {
    pub id: i64,
    pub name: String,
    /// Parent bone id via the model hierarchy; `None` for roots whose
    /// FBX parent is not itself a bone.
    pub parent_id: Option<i64>,
    pub translation: [f64; 3],
    pub rotation_deg: [f64; 3],
    pub scale: [f64; 3],
    /// Bind-pose world matrix (row-major 4x4, FBX space) from the
    /// `BindPose` object, falling back to the cluster `TransformLink`.
    pub bind_world: Option<[f64; 16]>,
}

/// One skin weight after remapping onto the welded import mesh.
#[derive(Debug, Clone, Copy)]
pub struct FbxSkinWeight {
    /// Index into `FbxRiggedMesh::mesh.verts`.
    pub vertex: usize,
    pub bone_id: i64,
    pub weight: f64,
}

/// One FBX `AnimationCurve` resolved to a model property channel.
#[derive(Debug, Clone)]
pub struct FbxAnimCurve {
    /// FBX `Model` id the curve drives.
    pub target_id: i64,
    /// `Lcl Translation` / `Lcl Rotation` / `Lcl Scaling` (or other
    /// property named by the `OP` connection).
    pub property: String,
    /// `d|X` / `d|Y` / `d|Z`.
    pub channel: String,
    pub times_sec: Vec<f64>,
    pub values: Vec<f64>,
}

/// Mesh plus rig side-channel from [`read_fbx_rigged_bytes_with_limits`].
#[derive(Debug, Clone)]
pub struct FbxRiggedMesh {
    pub mesh: PolyMesh,
    pub bones: Vec<FbxBone>,
    pub skin_weights: Vec<FbxSkinWeight>,
    pub animations: Vec<FbxAnimCurve>,
}

struct ParsedFbxModel {
    id: i64,
    name: String,
    subtype: String,
    trs: ([f64; 3], [f64; 3], [f64; 3]),
}

struct ParsedFbxCluster {
    bone_id: i64,
    indexes: Vec<i64>,
    weights: Vec<f64>,
    transform_link: Option<[f64; 16]>,
}

struct ParsedFbxConn {
    kind: String,
    child: i64,
    parent: i64,
    property: Option<String>,
}

/// Declared FBX axis system (GlobalSettings): which file axis is
/// Coord/Front/Up (0=X, 1=Y, 2=Z) with signs. Converts file space to
/// engine Z-up (audit F1). Absent declaration = identity (legacy files).
#[derive(Clone, Copy)]
struct FbxAxisDecl {
    coord: i32,
    coord_sign: f64,
    front: i32,
    front_sign: f64,
    up: i32,
    up_sign: f64,
}

impl FbxAxisDecl {
    fn new(
        coord: i32,
        coord_sign: f64,
        front: i32,
        front_sign: f64,
        up: i32,
        up_sign: f64,
    ) -> Option<Self> {
        let axes = [coord, front, up];
        if axes.iter().any(|a| !(0..=2).contains(a)) {
            return None;
        }
        if coord == front || coord == up || front == up {
            return None;
        }
        if [coord_sign, front_sign, up_sign].iter().any(|s| s.abs() != 1.0) {
            return None;
        }
        Some(Self { coord, coord_sign, front, front_sign, up, up_sign })
    }

    fn convert(&self, v: Vec3) -> Vec3 {
        let c = [v.x, v.y, v.z];
        Vec3::new(
            self.coord_sign * c[self.coord as usize],
            self.front_sign * c[self.front as usize],
            self.up_sign * c[self.up as usize],
        )
    }

    fn det_sign(&self) -> f64 {
        let p = [self.coord, self.front, self.up];
        let mut inversions = 0i32;
        for a in 0..3 {
            for b in a + 1..3 {
                if p[a] > p[b] {
                    inversions += 1;
                }
            }
        }
        let perm = if inversions % 2 == 0 { 1.0 } else { -1.0 };
        perm * self.coord_sign * self.front_sign * self.up_sign
    }
}

struct ParsedFbxScene {
    geoms: Vec<(ParsedFbxGeom, ([f64; 3], [f64; 3], [f64; 3]))>,
    bones: Vec<FbxBone>,
    /// Skin clusters keyed by index into `geoms`.
    clusters_by_geom: HashMap<usize, Vec<ParsedFbxCluster>>,
    curves: Vec<FbxAnimCurve>,
    axis: Option<FbxAxisDecl>,
}

const FBX_KTIME_TICKS_PER_SEC: f64 = 46186158000.0;

fn fbx_mat16(values: &[f64]) -> Option<[f64; 16]> {
    if values.len() != 16 || values.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let mut m = [0.0f64; 16];
    m.copy_from_slice(values);
    Some(m)
}

/// Resolve bones / skin clusters / animation curves from the raw FBX
/// object and connection tables shared by the binary and ASCII paths.
/// `geom_index_by_id` maps a geometry object id to its position in
/// `ParsedFbxScene::geoms`. Unresolvable rig fragments are skipped so a
/// plain mesh import never regresses on rig-only oddities.
fn resolve_fbx_rig(
    models: &[ParsedFbxModel],
    deformers: &HashMap<i64, (String, String)>, // id -> (name, subtype)
    clusters_raw: &HashMap<i64, ParsedFbxCluster>,
    bind_matrices: &HashMap<i64, [f64; 16]>,
    curve_data: &HashMap<i64, (Vec<f64>, Vec<f64>)>, // id -> (times_sec, values)
    conns: &[ParsedFbxConn],
    geom_index_by_id: &HashMap<i64, usize>,
) -> (Vec<FbxBone>, HashMap<usize, Vec<ParsedFbxCluster>>, Vec<FbxAnimCurve>) {
    let model_by_id: HashMap<i64, &ParsedFbxModel> =
        models.iter().map(|m| (m.id, m)).collect();
    let is_bone = |id: i64| {
        model_by_id
            .get(&id)
            .map(|m| m.subtype == "LimbNode")
            .unwrap_or(false)
    };

    // Skin deformer id -> geometry index, via OO skin -> geometry.
    let mut skin_geom: HashMap<i64, usize> = HashMap::new();
    for c in conns.iter().filter(|c| c.kind == "OO") {
        if let Some((_, subtype)) = deformers.get(&c.child) {
            if subtype == "Skin" {
                if let Some(&gi) = geom_index_by_id.get(&c.parent) {
                    skin_geom.insert(c.child, gi);
                }
            }
        }
    }

    let mut clusters_by_geom: HashMap<usize, Vec<ParsedFbxCluster>> = HashMap::new();
    let mut cluster_bone: HashMap<i64, i64> = HashMap::new();
    for (cluster_id, raw) in clusters_raw {
        // Bone link: OO connection between the cluster and a LimbNode
        // model, in either direction (exporters differ).
        let bone_id = conns.iter().find_map(|c| {
            if c.kind != "OO" {
                return None;
            }
            if c.child == *cluster_id && is_bone(c.parent) {
                Some(c.parent)
            } else if c.parent == *cluster_id && is_bone(c.child) {
                Some(c.child)
            } else {
                None
            }
        });
        // Skin link: OO connection between the cluster and a Skin deformer.
        let geom_idx = conns.iter().find_map(|c| {
            if c.kind != "OO" {
                return None;
            }
            let other = if c.child == *cluster_id {
                Some(c.parent)
            } else if c.parent == *cluster_id {
                Some(c.child)
            } else {
                None
            }?;
            skin_geom.get(&other).copied()
        });
        if let (Some(bone_id), Some(geom_idx)) = (bone_id, geom_idx) {
            cluster_bone.insert(*cluster_id, bone_id);
            clusters_by_geom.entry(geom_idx).or_default().push(ParsedFbxCluster {
                bone_id,
                indexes: raw.indexes.clone(),
                weights: raw.weights.clone(),
                transform_link: raw.transform_link,
            });
        }
    }

    let mut bones: Vec<FbxBone> = Vec::new();
    for m in models.iter().filter(|m| m.subtype == "LimbNode") {
        let parent_id = conns.iter().find_map(|c| {
            if c.kind == "OO" && c.child == m.id && is_bone(c.parent) {
                Some(c.parent)
            } else {
                None
            }
        });
        let mut bind_world = bind_matrices.get(&m.id).copied();
        if bind_world.is_none() {
            // Fall back to this bone's cluster TransformLink.
            for (cid, bid) in &cluster_bone {
                if *bid == m.id {
                    if let Some(raw) = clusters_raw.get(cid) {
                        bind_world = raw.transform_link;
                    }
                    break;
                }
            }
        }
        bones.push(FbxBone {
            id: m.id,
            name: m.name.clone(),
            parent_id,
            translation: m.trs.0,
            rotation_deg: m.trs.1,
            scale: m.trs.2,
            bind_world,
        });
    }

    // Animation curves: OP curve -> curve-node ("d|X"…) and
    // OP curve-node -> model ("Lcl Translation"…).
    let mut node_target: HashMap<i64, (i64, String)> = HashMap::new();
    let mut curve_channel: HashMap<i64, (i64, String)> = HashMap::new();
    for c in conns.iter().filter(|c| c.kind == "OP") {
        let Some(property) = &c.property else { continue };
        if model_by_id.contains_key(&c.parent) {
            node_target.insert(c.child, (c.parent, property.clone()));
        } else if property.starts_with("d|") {
            curve_channel.insert(c.child, (c.parent, property.clone()));
        }
    }
    let mut curves: Vec<FbxAnimCurve> = Vec::new();
    for c in conns.iter().filter(|c| c.kind == "OP") {
        let Some((times, values)) = curve_data.get(&c.child) else { continue };
        let Some((node_id, channel)) = curve_channel.get(&c.child) else { continue };
        if *node_id != c.parent {
            continue;
        }
        let Some((target_id, property)) = node_target.get(&c.parent) else { continue };
        if times.len() != values.len() || times.is_empty() {
            continue;
        }
        curves.push(FbxAnimCurve {
            target_id: *target_id,
            property: property.clone(),
            channel: channel.clone(),
            times_sec: times.clone(),
            values: values.clone(),
        });
    }

    (bones, clusters_by_geom, curves)
}

fn prop_f64(p: &FbxProp) -> Option<f64> {
    match *p {
        FbxProp::F64(v) => Some(v),
        FbxProp::F32(v) => Some(v as f64),
        FbxProp::I32(v) => Some(v as f64),
        FbxProp::I64(v) => Some(v as f64),
        FbxProp::I16(v) => Some(v as f64),
        _ => None,
    }
}

fn prop_ints(p: &FbxProp) -> Option<Vec<i64>> {
    match p {
        FbxProp::I32Arr(v) => Some(v.iter().map(|&x| x as i64).collect()),
        FbxProp::I64Arr(v) => Some(v.clone()),
        _ => None,
    }
}

fn prop_ints_i32(p: &FbxProp) -> Option<Vec<i32>> {
    prop_ints(p).map(|v| v.into_iter().map(|x| x as i32).collect())
}

fn prop_id(p: &FbxProp) -> Option<i64> {
    match *p {
        FbxProp::I64(id) => Some(id),
        FbxProp::I32(id) => Some(id as i64),
        _ => None,
    }
}

/// FBX object names are stored as `"<name>\0\x01<Class>"`; the display
/// name is the part before the NUL separator.
fn fbx_display_name(raw: &str) -> String {
    raw.split('\0').next().unwrap_or(raw).trim().to_string()
}

fn fbx_prop_str(p: Option<&FbxProp>) -> Option<String> {
    match p {
        Some(FbxProp::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn extract_binary_fbx(bytes: &[u8]) -> Result<ParsedFbxScene, String> {
    if bytes.len() < 27 {
        return Err("FBX binary file too short".into());
    }
    let version = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
    let v7500 = version >= 7500;
    let mut pos = 27usize;
    let mut roots = Vec::new();
    while pos + if v7500 { 25 } else { 13 } <= bytes.len() {
        match read_fbx_node(bytes, &mut pos, v7500, 0)? {
            Some(node) => roots.push(node),
            None => break,
        }
    }

    let mut geoms = Vec::new();
    let mut model_trs: HashMap<i64, ([f64; 3], [f64; 3], [f64; 3])> = HashMap::new();
    let mut geom_to_model: HashMap<i64, i64> = HashMap::new();
    let mut models: Vec<ParsedFbxModel> = Vec::new();
    let mut deformers: HashMap<i64, (String, String)> = HashMap::new();
    let mut clusters_raw: HashMap<i64, ParsedFbxCluster> = HashMap::new();
    let mut bind_matrices: HashMap<i64, [f64; 16]> = HashMap::new();
    let mut curve_data: HashMap<i64, (Vec<f64>, Vec<f64>)> = HashMap::new();
    let mut conns: Vec<ParsedFbxConn> = Vec::new();
    // Declared axis system pieces (audit F1); signs default +1.
    let (mut ax_coord, mut ax_front, mut ax_up): (Option<i32>, Option<i32>, Option<i32>) =
        (None, None, None);
    let (mut ax_cs, mut ax_fs, mut ax_us) = (1.0f64, 1.0f64, 1.0f64);

    for root in &roots {
        if root.name == "Objects" {
            for obj in &root.children {
                if obj.name == "Geometry" {
                    let is_mesh = obj.props.iter().any(|p| matches!(p, FbxProp::Str(s) if s == "Mesh"));
                    if !is_mesh {
                        continue;
                    }
                    let id = obj.props.first().and_then(|p| match p {
                        FbxProp::I64(id) => Some(*id),
                        FbxProp::I32(id) => Some(*id as i64),
                        _ => None,
                    }).unwrap_or(0);
                    let mut verts = Vec::new();
                    let mut poly_idx = Vec::new();
                    let mut uvs = Vec::new();
                    let mut uv_idx = Vec::new();
                    let mut uv_by_vert = false;
                    let mut normals: Vec<Vec3> = Vec::new();
                    let mut norm_idx: Vec<i32> = Vec::new();
                    let mut norm_by_vert = false;
                    let mut mat_indices = Vec::new();
                    for child in &obj.children {
                        if child.name == "Vertices" {
                            if let Some(FbxProp::F64Arr(arr)) = child.props.first() {
                                for c in arr.chunks_exact(3) {
                                    if !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite() {
                                        return Err("FBX contains non-finite vertex coordinate".into());
                                    }
                                    verts.push(Vec3::new(c[0], c[1], c[2]));
                                }
                            }
                        } else if child.name == "PolygonVertexIndex" {
                            if let Some(p0) = child.props.first() {
                                if let Some(arr) = prop_ints_i32(p0) {
                                    poly_idx = arr;
                                }
                            }
                        } else if child.name == "LayerElementUV" && uvs.is_empty() {
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            uv_by_vert = s == "ByVertice" || s == "ByVertex";
                                        }
                                    }
                                    "UV" => {
                                        if let Some(FbxProp::F64Arr(arr)) = sub.props.first() {
                                            uvs = arr.chunks_exact(2)
                                                .map(|c| [c[0] as f32, c[1] as f32])
                                                .collect();
                                        }
                                    }
                                    "UVIndex" => {
                                        if let Some(p0) = sub.props.first() {
                                            if let Some(arr) = prop_ints_i32(p0) {
                                                uv_idx = arr;
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        } else if child.name == "LayerElementNormal" && normals.is_empty() {
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            norm_by_vert = s == "ByVertice" || s == "ByVertex";
                                        }
                                    }
                                    "Normals" => {
                                        if let Some(FbxProp::F64Arr(arr)) = sub.props.first() {
                                            // Audit EF-N1: a non-finite normal must error —
                                            // dropping it would shift every NormalsIndex
                                            // mapping after it (verts already Err above).
                                            for c in arr.chunks_exact(3) {
                                                if !c.iter().all(|v| v.is_finite()) {
                                                    return Err("FBX contains non-finite normal".into());
                                                }
                                                normals.push(Vec3::new(c[0], c[1], c[2]));
                                            }
                                        }
                                    }
                                    "NormalsIndex" => {
                                        if let Some(p0) = sub.props.first() {
                                            if let Some(arr) = prop_ints_i32(p0) {
                                                norm_idx = arr;
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        } else if child.name == "LayerElementMaterial" {
                            for sub in &child.children {
                                if sub.name == "Materials" {
                                    if let Some(p0) = sub.props.first() {
                                        if let Some(arr) = prop_ints_i32(p0) {
                                            mat_indices = arr;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !verts.is_empty() && !poly_idx.is_empty() {
                        geoms.push(ParsedFbxGeom { id, verts, poly_idx, uvs, uv_idx, uv_by_vert, normals, norm_idx, norm_by_vert, mat_indices });
                    }
                } else if obj.name == "Model" {
                    let id = obj.props.first().and_then(|p| match p {
                        FbxProp::I64(id) => Some(*id),
                        FbxProp::I32(id) => Some(*id as i64),
                        _ => None,
                    }).unwrap_or(0);
                    let mut trs = ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
                    for sub in &obj.children {
                        if sub.name == "Properties70" {
                            for p70 in &sub.children {
                                if p70.name != "P" || p70.props.len() < 7 {
                                    continue;
                                }
                                let (Some(x), Some(y), Some(z)) = (
                                    prop_f64(&p70.props[4]),
                                    prop_f64(&p70.props[5]),
                                    prop_f64(&p70.props[6]),
                                ) else {
                                    continue;
                                };
                                match p70.props.first() {
                                    Some(FbxProp::Str(s)) if s == "Lcl Translation" => trs.0 = [x, y, z],
                                    Some(FbxProp::Str(s)) if s == "Lcl Rotation" => trs.1 = [x, y, z],
                                    Some(FbxProp::Str(s)) if s == "Lcl Scaling" => trs.2 = [x, y, z],
                                    _ => {}
                                }
                            }
                        }
                    }
                    model_trs.insert(id, trs);
                    let raw_name = fbx_prop_str(obj.props.get(1)).unwrap_or_default();
                    let subtype = fbx_prop_str(obj.props.get(2)).unwrap_or_default();
                    models.push(ParsedFbxModel {
                        id,
                        name: fbx_display_name(&raw_name),
                        subtype,
                        trs,
                    });
                } else if obj.name == "Pose" {
                    let subtype = fbx_prop_str(obj.props.get(2)).unwrap_or_default();
                    if subtype == "BindPose" {
                        for sub in &obj.children {
                            if sub.name != "PoseNode" {
                                continue;
                            }
                            let mut node_id: Option<i64> = None;
                            let mut matrix: Option<[f64; 16]> = None;
                            for psub in &sub.children {
                                match psub.name.as_str() {
                                    "Node" => {
                                        node_id = psub.props.first().and_then(prop_id);
                                    }
                                    "Matrix" => {
                                        if let Some(FbxProp::F64Arr(arr)) = psub.props.first() {
                                            matrix = fbx_mat16(arr);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if let (Some(node_id), Some(matrix)) = (node_id, matrix) {
                                bind_matrices.insert(node_id, matrix);
                            }
                        }
                    }
                } else if obj.name == "Deformer" {
                    let id = obj.props.first().and_then(prop_id).unwrap_or(0);
                    let raw_name = fbx_prop_str(obj.props.get(1)).unwrap_or_default();
                    let subtype = fbx_prop_str(obj.props.get(2)).unwrap_or_default();
                    deformers
                        .insert(id, (fbx_display_name(&raw_name), subtype.clone()));
                    if subtype == "Cluster" {
                        let mut indexes: Vec<i64> = Vec::new();
                        let mut weights: Vec<f64> = Vec::new();
                        let mut transform_link: Option<[f64; 16]> = None;
                        for child in &obj.children {
                            match child.name.as_str() {
                                "Indexes" => {
                                    if let Some(p0) = child.props.first() {
                                        if let Some(v) = prop_ints(p0) {
                                            indexes = v;
                                        }
                                    }
                                }
                                "Weights" => {
                                    if let Some(FbxProp::F64Arr(arr)) = child.props.first() {
                                        weights = arr.clone();
                                    }
                                }
                                "TransformLink" => {
                                    if let Some(FbxProp::F64Arr(arr)) = child.props.first() {
                                        transform_link = fbx_mat16(arr);
                                    }
                                }
                                _ => {}
                            }
                        }
                        clusters_raw.insert(
                            id,
                            ParsedFbxCluster {
                                bone_id: 0,
                                indexes,
                                weights,
                                transform_link,
                            },
                        );
                    }
                } else if obj.name == "AnimationCurve" {
                    let id = obj.props.first().and_then(prop_id).unwrap_or(0);
                    let mut times_raw: Vec<i64> = Vec::new();
                    let mut values: Vec<f64> = Vec::new();
                    for child in &obj.children {
                        match child.name.as_str() {
                            "KeyTime" => {
                                if let Some(p0) = child.props.first() {
                                    if let Some(v) = prop_ints(p0) {
                                        times_raw = v;
                                    }
                                }
                            }
                            "KeyValueFloat" => {
                                if let Some(FbxProp::F64Arr(arr)) = child.props.first() {
                                    values = arr.clone();
                                }
                            }
                            _ => {}
                        }
                    }
                    if !times_raw.is_empty() && !values.is_empty() {
                        let times_sec: Vec<f64> = times_raw
                            .iter()
                            .map(|&t| t as f64 / FBX_KTIME_TICKS_PER_SEC)
                            .collect();
                        curve_data.insert(id, (times_sec, values));
                    }
                }
            }
        } else if root.name == "GlobalSettings" {
            for sub in &root.children {
                if sub.name == "Properties70" {
                    for p in &sub.children {
                        if p.name != "P" {
                            continue;
                        }
                        let val = p.props.get(4).and_then(prop_f64);
                        match fbx_prop_str(p.props.first()).as_deref() {
                            Some("CoordAxis") => ax_coord = val.map(|v| v as i32),
                            Some("FrontAxis") => ax_front = val.map(|v| v as i32),
                            Some("UpAxis") => ax_up = val.map(|v| v as i32),
                            Some("CoordAxisSign") => ax_cs = val.unwrap_or(1.0),
                            Some("FrontAxisSign") => ax_fs = val.unwrap_or(1.0),
                            Some("UpAxisSign") => ax_us = val.unwrap_or(1.0),
                            _ => {}
                        }
                    }
                }
            }
        } else if root.name == "Connections" {
            for c in &root.children {
                if c.name == "C" && c.props.len() >= 3 {
                    let kind = fbx_prop_str(c.props.first());
                    let child = c.props.get(1).and_then(prop_id);
                    let parent = c.props.get(2).and_then(prop_id);
                    if let (Some(kind), Some(child), Some(parent)) = (kind, child, parent) {
                        if kind == "OO" {
                            geom_to_model.insert(child, parent);
                        }
                        conns.push(ParsedFbxConn {
                            kind,
                            child,
                            parent,
                            property: fbx_prop_str(c.props.get(3)),
                        });
                    }
                }
            }
        }
    }

    let geoms: Vec<(ParsedFbxGeom, ([f64; 3], [f64; 3], [f64; 3]))> = geoms
        .into_iter()
        .map(|g| {
            let trs = geom_to_model
                .get(&g.id)
                .and_then(|mid| model_trs.get(mid).copied())
                .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
            (g, trs)
        })
        .collect();
    let geom_index_by_id: HashMap<i64, usize> = geoms
        .iter()
        .enumerate()
        .map(|(i, (g, _))| (g.id, i))
        .collect();
    let (bones, clusters_by_geom, curves) = resolve_fbx_rig(
        &models,
        &deformers,
        &clusters_raw,
        &bind_matrices,
        &curve_data,
        &conns,
        &geom_index_by_id,
    );
    let axis = match (ax_coord, ax_front, ax_up) {
        (Some(c), Some(f), Some(u)) => FbxAxisDecl::new(c, ax_cs, f, ax_fs, u, ax_us),
        _ => None,
    };
    Ok(ParsedFbxScene {
        geoms,
        bones,
        clusters_by_geom,
        curves,
        axis,
    })
}

fn parse_ascii_numbers<T: std::str::FromStr>(text: &str) -> Vec<T> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<T>().ok())
        .collect()
}

fn find_block_payload<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    let idx = block.find(key)?;
    let brace = block[idx..].find('{')? + idx;
    let mut depth = 0usize;
    for (off, ch) in block[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let inner = &block[brace + 1..brace + off];
                    return Some(inner.find("a:").map(|ai| &inner[ai + 2..]).unwrap_or(inner));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_ascii_lcl(body: &str, prop: &str) -> Option<[f64; 3]> {
    let needle = format!("\"{prop}\"");
    let mut search = 0usize;
    while let Some(rel) = body[search..].find(&needle) {
        let start = search + rel;
        let line_end = body[start..].find('\n').map(|i| start + i).unwrap_or(body.len());
        let line = &body[start..line_end];
        let nums: Vec<f64> = line
            .split(',')
            .filter_map(|t| t.trim().parse::<f64>().ok())
            .collect();
        if nums.len() >= 3 {
            let v = [nums[nums.len() - 3], nums[nums.len() - 2], nums[nums.len() - 1]];
            if v.iter().all(|n| n.is_finite()) {
                return Some(v);
            }
        }
        search = start + needle.len();
    }
    None
}

/// Last integer token on the Properties70 line naming `name` (audit F1
/// ASCII axis parsing): `P: "UpAxis", "int", "Integer", "", 1`.
fn ascii_prop_int(block: &str, name: &str) -> Option<i32> {
    let needle = format!("\"{name}\"");
    for line in block.lines() {
        if line.contains(&needle) {
            for tok in line
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .rev()
            {
                if let Ok(v) = tok.trim_matches('"').parse::<i32>() {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn ascii_header_id(header: &str, keyword: &str) -> Option<i64> {
    let rest = header.split(keyword).nth(1)?;
    let num: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    num.parse::<i64>().ok()
}

fn ascii_header_quoted(header: &str) -> Vec<String> {
    header
        .split('"')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, s)| s.to_string())
        .collect()
}

fn ascii_brace_end(text: &str, brace: usize) -> usize {
    let mut depth = 0usize;
    for (off, ch) in text[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return brace + off + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Scan top-level-ish `Keyword: <header> { <body> }` blocks, returning
/// (header, body-including-braces) pairs in file order.
fn ascii_scan_blocks<'a>(text: &'a str, keyword: &str) -> Vec<(String, &'a str)> {
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = text[search..].find(keyword) {
        let start = search + rel;
        let Some(brace_rel) = text[start..].find('{') else { break };
        let brace = start + brace_rel;
        let end = ascii_brace_end(text, brace);
        out.push((text[start..brace].to_string(), &text[brace..end]));
        search = end;
    }
    out
}

fn extract_ascii_fbx(text: &str) -> Result<ParsedFbxScene, String> {
    let mut out = Vec::new();
    // ASCII FBX geometry->model matching uses the shared name suffix
    // after "::"; header ids are still captured for rig resolution.
    let mut model_trs_by_name: HashMap<String, ([f64; 3], [f64; 3], [f64; 3])> = HashMap::new();
    let mut models: Vec<ParsedFbxModel> = Vec::new();
    {
        let mut search = 0usize;
        while let Some(rel) = text[search..].find("Model:") {
            let start = search + rel;
            let Some(brace_rel) = text[start..].find('{') else { break };
            let brace = start + brace_rel;
            let header = &text[start..brace];
            let mut depth = 0usize;
            let mut end = text.len();
            for (off, ch) in text[brace..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = brace + off + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            search = end;
            let Some(name) = header.split("::").nth(1).and_then(|s| s.split('"').next()) else {
                continue;
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let body = &text[brace..end];
            let mut trs = ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
            if let Some(v) = parse_ascii_lcl(body, "Lcl Translation") {
                trs.0 = v;
            }
            if let Some(v) = parse_ascii_lcl(body, "Lcl Rotation") {
                trs.1 = v;
            }
            if let Some(v) = parse_ascii_lcl(body, "Lcl Scaling") {
                trs.2 = v;
            }
            let subtype = ascii_header_quoted(header)
                .last()
                .cloned()
                .unwrap_or_default();
            if let Some(id) = ascii_header_id(header, "Model:") {
                models.push(ParsedFbxModel {
                    id,
                    name: name.clone(),
                    subtype,
                    trs,
                });
            }
            model_trs_by_name.insert(name, trs);
        }
    }
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("Geometry:") {
        let start = search_from + rel;
        let Some(brace_rel) = text[start..].find('{') else { break };
        let brace = start + brace_rel;
        let header = &text[start..brace];
        let mut depth = 0usize;
        let mut end = text.len();
        for (off, ch) in text[brace..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = brace + off + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        search_from = end;
        if !header.contains("\"Mesh\"") {
            continue;
        }
        let body = &text[brace..end];
        let mut verts = Vec::new();
        if let Some(vp) = find_block_payload(body, "Vertices:") {
            let nums: Vec<f64> = parse_ascii_numbers(vp);
            for c in nums.chunks_exact(3) {
                if !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite() {
                    return Err("FBX ASCII contains non-finite vertex".into());
                }
                verts.push(Vec3::new(c[0], c[1], c[2]));
            }
        }
        let poly_idx: Vec<i32> = find_block_payload(body, "PolygonVertexIndex:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();
        let mut uvs = Vec::new();
        let mut uv_idx = Vec::new();
        let mut uv_by_vert = false;
        let mut normals: Vec<Vec3> = Vec::new();
        let mut norm_idx: Vec<i32> = Vec::new();
        let mut norm_by_vert = false;
        if let Some(uv_blk) = body.find("LayerElementUV:").and_then(|u| {
            let b0 = body[u..].find('{')? + u;
            Some(&body[b0..])
        }) {
            uv_by_vert = uv_blk.contains("\"ByVertice\"") || uv_blk.contains("\"ByVertex\"");
            if let Some(u_pay) = find_block_payload(uv_blk, "UV:") {
                let nums: Vec<f64> = parse_ascii_numbers(u_pay);
                uvs = nums.chunks_exact(2).map(|c| [c[0] as f32, c[1] as f32]).collect();
            }
            if let Some(ui_pay) = find_block_payload(uv_blk, "UVIndex:") {
                uv_idx = parse_ascii_numbers(ui_pay);
            }
        }
        if let Some(n_blk) = body.find("LayerElementNormal:").and_then(|u| {
            let b0 = body[u..].find('{')? + u;
            Some(&body[b0..])
        }) {
            norm_by_vert = n_blk.contains("\"ByVertice\"") || n_blk.contains("\"ByVertex\"");
            if let Some(n_pay) = find_block_payload(n_blk, "Normals:") {
                let nums: Vec<f64> = parse_ascii_numbers(n_pay);
                // Audit EF-N1: same rule as the binary path — a non-finite
                // normal errors instead of shifting NormalsIndex mapping.
                for c in nums.chunks_exact(3) {
                    if !c.iter().all(|v| v.is_finite()) {
                        return Err("FBX ASCII contains non-finite normal".into());
                    }
                    normals.push(Vec3::new(c[0], c[1], c[2]));
                }
            }
            if let Some(ni_pay) = find_block_payload(n_blk, "NormalsIndex:") {
                norm_idx = parse_ascii_numbers(ni_pay);
            }
        }
        if !verts.is_empty() && !poly_idx.is_empty() {
            let geom_name = header
                .split("::")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let trs = model_trs_by_name
                .get(&geom_name)
                .copied()
                .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
            let geom_id = ascii_header_id(header, "Geometry:").unwrap_or(0);
            out.push((
                ParsedFbxGeom {
                    id: geom_id,
                    verts,
                    poly_idx,
                    uvs,
                    uv_idx,
                    uv_by_vert,
                    normals,
                    norm_idx,
                    norm_by_vert,
                    mat_indices: Vec::new(),
                },
                trs,
            ));
        }
    }
    // --- Rig side-channel (GEO-03): deformers, bind pose, curves, conns ---
    let mut deformers: HashMap<i64, (String, String)> = HashMap::new();
    let mut clusters_raw: HashMap<i64, ParsedFbxCluster> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "Deformer:") {
        let Some(id) = ascii_header_id(&header, "Deformer:") else { continue };
        let quoted = ascii_header_quoted(&header);
        let subtype = quoted.last().cloned().unwrap_or_default();
        let dname = quoted
            .first()
            .map(|q| {
                q.split("::")
                    .nth(1)
                    .unwrap_or(q.as_str())
                    .trim()
                    .to_string()
            })
            .unwrap_or_default();
        deformers.insert(id, (dname, subtype.clone()));
        if subtype == "Cluster" {
            let indexes: Vec<i64> = find_block_payload(body, "Indexes:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            let weights: Vec<f64> = find_block_payload(body, "Weights:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            let transform_link = find_block_payload(body, "TransformLink:")
                .and_then(|p| fbx_mat16(&parse_ascii_numbers::<f64>(p)));
            clusters_raw.insert(
                id,
                ParsedFbxCluster {
                    bone_id: 0,
                    indexes,
                    weights,
                    transform_link,
                },
            );
        }
    }
    let mut bind_matrices: HashMap<i64, [f64; 16]> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "Pose:") {
        if !header.contains("BindPose") {
            continue;
        }
        for (_ph, pbody) in ascii_scan_blocks(body, "PoseNode:") {
            let Some(node_line) = pbody
                .lines()
                .find(|l| l.trim_start().starts_with("Node:"))
            else {
                continue;
            };
            let Some(node_id) = node_line
                .trim_start()
                .strip_prefix("Node:")
                .and_then(|r| r.trim().split(',').next())
                .and_then(|n| n.trim().parse::<i64>().ok())
            else {
                continue;
            };
            if let Some(payload) = find_block_payload(pbody, "Matrix:") {
                if let Some(m) = fbx_mat16(&parse_ascii_numbers::<f64>(payload)) {
                    bind_matrices.insert(node_id, m);
                }
            }
        }
    }
    let mut curve_data: HashMap<i64, (Vec<f64>, Vec<f64>)> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "AnimationCurve:") {
        let Some(id) = ascii_header_id(&header, "AnimationCurve:") else { continue };
        let times_raw: Vec<i64> = find_block_payload(body, "KeyTime:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();
        let values: Vec<f64> = find_block_payload(body, "KeyValueFloat:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();
        if !times_raw.is_empty() && !values.is_empty() {
            let times_sec: Vec<f64> = times_raw
                .iter()
                .map(|&t| t as f64 / FBX_KTIME_TICKS_PER_SEC)
                .collect();
            curve_data.insert(id, (times_sec, values));
        }
    }
    let mut conns: Vec<ParsedFbxConn> = Vec::new();
    for (_header, body) in ascii_scan_blocks(text, "Connections:") {
        for line in body.lines() {
            let trimmed = line.trim();
            let Some(rest) = trimmed.strip_prefix("C:") else { continue };
            let parts: Vec<String> = rest
                .split(',')
                .map(|p| p.trim().trim_matches('"').trim().to_string())
                .collect();
            if parts.len() < 3 {
                continue;
            }
            let (Ok(child), Ok(parent)) = (
                parts[1].parse::<i64>(),
                parts[2].parse::<i64>(),
            ) else {
                continue;
            };
            conns.push(ParsedFbxConn {
                kind: parts[0].clone(),
                child,
                parent,
                property: parts.get(3).cloned(),
            });
        }
    }
    let geom_index_by_id: HashMap<i64, usize> = out
        .iter()
        .enumerate()
        .map(|(i, (g, _))| (g.id, i))
        .collect();
    let (bones, clusters_by_geom, curves) = resolve_fbx_rig(
        &models,
        &deformers,
        &clusters_raw,
        &bind_matrices,
        &curve_data,
        &conns,
        &geom_index_by_id,
    );
    // Audit F1: declared axis system from GlobalSettings (ASCII scrape).
    let axis = ascii_scan_blocks(text, "GlobalSettings:")
        .first()
        .and_then(|(_h, body)| {
            let coord = ascii_prop_int(body, "CoordAxis")?;
            let front = ascii_prop_int(body, "FrontAxis")?;
            let up = ascii_prop_int(body, "UpAxis")?;
            FbxAxisDecl::new(
                coord,
                ascii_prop_int(body, "CoordAxisSign").unwrap_or(1) as f64,
                front,
                ascii_prop_int(body, "FrontAxisSign").unwrap_or(1) as f64,
                up,
                ascii_prop_int(body, "UpAxisSign").unwrap_or(1) as f64,
            )
        });
    Ok(ParsedFbxScene {
        geoms: out,
        bones,
        clusters_by_geom,
        curves,
        axis,
    })
}

/// Writes an ASCII FBX 7.4 scene (single Mesh geometry + identity Model)
/// readable by this crate's ASCII importer and standard FBX parsers
/// (GEO-03 export side). Normals come from `vertex_normals` when aligned,
/// else accumulated face normals; a UV layer is emitted only when every
/// face carries per-corner UVs; material slots are emitted when used.
pub fn write_fbx_ascii_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] FBX export: empty mesh".into());
    }
    let normals: Vec<Vec3> =
        if mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty() {
            mesh.vertex_normals
                .iter()
                .map(|&n| if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::Z })
                .collect()
        } else {
            let mut acc = vec![Vec3::ZERO; mesh.verts.len()];
            for fi in 0..mesh.faces.len() {
                let n = mesh.face_normal(fi);
                for &vi in &mesh.faces[fi].verts {
                    if vi < acc.len() {
                        acc[vi] = acc[vi] + n;
                    }
                }
            }
            acc.iter()
                .map(|&n| if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::Z })
                .collect()
        };
    let all_uv = mesh.faces.iter().all(|f| f.uvs.len() == f.verts.len());
    let any_mat = mesh.materials.len() > 1 || mesh.faces.iter().any(|f| f.mat_id > 0);

    let fmt = |v: f64| -> String { format!("{v}") };
    let mut s = String::new();
    s.push_str("; FBX 7.4.0 project file\n");
    s.push_str("FBXHeaderExtension:  {\n    FBXHeaderVersion: 1003\n    FBXVersion: 7400\n}\n");
    s.push_str("GlobalSettings:  {\n    Version: 1000\n    Properties70:  {\n");
    // Audit F1: declare the Z-up frame we actually write raw coordinates in.
    s.push_str("        P: \"UpAxis\", \"int\", \"Integer\", \"\", 2\n");
    s.push_str("        P: \"UpAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"FrontAxis\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"FrontAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"CoordAxis\", \"int\", \"Integer\", \"\", 0\n");
    s.push_str("        P: \"CoordAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"UnitScaleFactor\", \"double\", \"Number\", \"\", 1\n");
    s.push_str("    }\n}\n");
    s.push_str("Documents:  {\n    Count: 1\n    Document: 3900000, \"Unnamed\", \"Scene\" {\n        RootNode: 0\n    }\n}\n");
    s.push_str("References:  {\n}\n");
    s.push_str("Objects:  {\n");

    // Geometry
    s.push_str("    Geometry: 3900100, \"Geometry::Mesh\", \"Mesh\" {\n");
    let vert_nums: Vec<String> = mesh
        .verts
        .iter()
        .flat_map(|v| [fmt(v.x), fmt(v.y), fmt(v.z)])
        .collect();
    s.push_str(&format!(
        "        Vertices: *{} {{ a: {} }}\n",
        vert_nums.len(),
        vert_nums.join(",")
    ));
    let mut poly_vals: Vec<String> = Vec::new();
    for f in &mesh.faces {
        let n = f.verts.len();
        for (i, &vi) in f.verts.iter().enumerate() {
            poly_vals.push(if i + 1 == n {
                (-(vi as i64) - 1).to_string()
            } else {
                vi.to_string()
            });
        }
    }
    s.push_str(&format!(
        "        PolygonVertexIndex: *{} {{ a: {} }}\n",
        poly_vals.len(),
        poly_vals.join(",")
    ));
    s.push_str("        LayerElementNormal: 0 {\n");
    s.push_str("            Version: 101\n            Name: \"\"\n");
    s.push_str("            MappingInformationType: \"ByVertice\"\n");
    s.push_str("            ReferenceInformationType: \"Direct\"\n");
    let norm_nums: Vec<String> = normals
        .iter()
        .flat_map(|n| [fmt(n.x), fmt(n.y), fmt(n.z)])
        .collect();
    s.push_str(&format!(
        "            Normals: *{} {{ a: {} }}\n",
        norm_nums.len(),
        norm_nums.join(",")
    ));
    s.push_str("        }\n");
    if all_uv {
        s.push_str("        LayerElementUV: 0 {\n");
        s.push_str("            Version: 101\n            Name: \"\"\n");
        s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        let mut uv_nums: Vec<String> = Vec::new();
        let mut uv_idx: Vec<String> = Vec::new();
        for f in &mesh.faces {
            for uv in &f.uvs {
                uv_idx.push(uv_nums.len().to_string());
                uv_nums.push(fmt(uv[0] as f64));
                uv_nums.push(fmt(uv[1] as f64));
            }
        }
        s.push_str(&format!(
            "            UV: *{} {{ a: {} }}\n",
            uv_nums.len(),
            uv_nums.join(",")
        ));
        s.push_str(&format!(
            "            UVIndex: *{} {{ a: {} }}\n",
            uv_idx.len(),
            uv_idx.join(",")
        ));
        s.push_str("        }\n");
    }
    if any_mat {
        let mat_vals: Vec<String> = mesh.faces.iter().map(|f| f.mat_id.to_string()).collect();
        s.push_str("        LayerElementMaterial: 0 {\n");
        s.push_str("            Version: 101\n            Name: \"\"\n");
        s.push_str("            MappingInformationType: \"ByPolygon\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        s.push_str(&format!(
            "            Materials: *{} {{ a: {} }}\n",
            mat_vals.len(),
            mat_vals.join(",")
        ));
        s.push_str("        }\n");
    }
    s.push_str("    }\n");

    // Model (identity local TRS)
    s.push_str("    Model: 3900200, \"Model::Mesh\", \"Mesh\" {\n");
    s.push_str("        Version: 232\n");
    s.push_str("        Properties70:  {\n");
    s.push_str("            P: \"Lcl Translation\", \"Lcl Translation\", \"\", \"A\", 0, 0, 0\n");
    s.push_str("            P: \"Lcl Rotation\", \"Lcl Rotation\", \"\", \"A\", 0, 0, 0\n");
    s.push_str("            P: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\", 1, 1, 1\n");
    s.push_str("        }\n");
    s.push_str("        Shading: 1\n");
    s.push_str("        Culling: \"CullingOff\"\n");
    s.push_str("    }\n");

    // Material nodes (only when material slots are used)
    let mut used_mats: Vec<u16> = Vec::new();
    if any_mat {
        for f in &mesh.faces {
            if !used_mats.contains(&f.mat_id) {
                used_mats.push(f.mat_id);
            }
        }
        for &mid in &used_mats {
            let raw_name = mesh
                .materials
                .get(mid as usize)
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Material_{mid}"));
            let safe: String = raw_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                .collect();
            let node_id = 3900300i64 + mid as i64;
            s.push_str(&format!(
                "    Material: {node_id}, \"Material::{safe}\", \"\" {{\n        Version: 102\n    }}\n"
            ));
        }
    }
    s.push_str("}\n");

    // Connections
    s.push_str("Connections:  {\n");
    s.push_str("    C: \"OO\", 3900100, 3900200\n");
    s.push_str("    C: \"OO\", 3900200, 0\n");
    if any_mat {
        for &mid in &used_mats {
            s.push_str(&format!("    C: \"OO\", {}, 3900200\n", 3900300i64 + mid as i64));
        }
    }
    s.push_str("}\n");
    s.push_str("Takes:  {\n    Current: \"\"\n}\n");
    Ok(s.into_bytes())
}

fn extract_fbx_scene(bytes: &[u8], max_bytes: usize) -> Result<ParsedFbxScene, String> {
    if bytes.len() > max_bytes {
        return Err(format!("FBX exceeds max size ({max_bytes} bytes)"));
    }
    if bytes.starts_with(FBX_BINARY_MAGIC) {
        extract_binary_fbx(bytes)
    } else {
        let text = std::str::from_utf8(bytes).map_err(|e| format!("FBX ASCII invalid UTF-8: {e}"))?;
        extract_ascii_fbx(text)
    }
}

/// Build the welded mesh from parsed geometries, also returning the
/// original-vertex -> welded-vertex map per geometry (for skin weights).
fn build_fbx_mesh(
    geoms: Vec<(ParsedFbxGeom, ([f64; 3], [f64; 3], [f64; 3]))>,
    max_faces: usize,
    axis: Option<FbxAxisDecl>,
) -> Result<(PolyMesh, Vec<Vec<Option<usize>>>), String> {
    if geoms.is_empty() {
        return Err("FBX contained no mesh geometry".into());
    }
    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    let mut vert_maps: Vec<Vec<Option<usize>>> = Vec::with_capacity(geoms.len());
    for (geom, (t, r_deg, s)) in geoms {
        let mut bb = Aabb::empty();
        let shift = Vec3::new(t[0], t[1], t[2]);
        let scl = Vec3::new(s[0], s[1], s[2]);
        let (rx, ry, rz) = (
            r_deg[0].to_radians(),
            r_deg[1].to_radians(),
            r_deg[2].to_radians(),
        );
        let (sx, cx) = (rx.sin(), rx.cos());
        let (sy, cy) = (ry.sin(), ry.cos());
        let (sz, cz) = (rz.sin(), rz.cos());
        let shifted: Vec<Vec3> = geom.verts.iter().map(|&v| {
            // FBX local TRS: p' = T + Rz*Ry*Rx * (S ∘ p) (XYZ Euler order).
            let mut p = Vec3::new(v.x * scl.x, v.y * scl.y, v.z * scl.z);
            p = Vec3::new(p.x, p.y * cx - p.z * sx, p.y * sx + p.z * cx);
            p = Vec3::new(p.x * cy + p.z * sy, p.y, -p.x * sy + p.z * cy);
            p = Vec3::new(p.x * cz - p.y * sz, p.x * sz + p.y * cz, p.z);
            let p = p + shift;
            // Audit F1: declared file axes -> engine Z-up, after model TRS.
            let p = axis.map(|a| a.convert(p)).unwrap_or(p);
            bb.include(p);
            p
        }).collect();
        let extent = bb.size().len();
        let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
            (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
        } else {
            1e5
        };
        let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(shifted.len());
        let mut vert_map: Vec<Option<usize>> = vec![None; shifted.len()];
        let mut cur_verts: SmallVec<[usize; 4]> = SmallVec::new();
        let mut cur_uvs: Vec<[f32; 2]> = Vec::new();
        let mut cur_cns: Vec<Vec3> = Vec::new();
        let mut face_idx = 0usize;

        for (pvi, &raw_i) in geom.poly_idx.iter().enumerate() {
            let is_end = raw_i < 0;
            let vi = if is_end { (!raw_i) as usize } else { raw_i as usize };
            if vi >= shifted.len() {
                return Err(format!("FBX vertex index {vi} out of range"));
            }
            let p = shifted[vi];
            let key = (
                (p.x * quant).round() as i64,
                (p.y * quant).round() as i64,
                (p.z * quant).round() as i64,
            );
            let mapped = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
            if vert_map[vi].is_none() {
                vert_map[vi] = Some(mapped);
            }
            let corner_uv = if !geom.uvs.is_empty() {
                let ui = if geom.uv_by_vert {
                    vi
                } else if !geom.uv_idx.is_empty() {
                    geom.uv_idx.get(pvi).copied().unwrap_or(-1).max(0) as usize
                } else {
                    pvi
                };
                geom.uvs.get(ui).copied()
            } else {
                None
            };
            let corner_normal = if !geom.normals.is_empty() {
                let ni = if geom.norm_by_vert {
                    vi
                } else if !geom.norm_idx.is_empty() {
                    geom.norm_idx.get(pvi).copied().unwrap_or(-1).max(0) as usize
                } else {
                    pvi
                };
                geom.normals.get(ni).copied().map(|n| {
                    // Normal matrix for TRS: R * (n / S), translation-free.
                    let mut q = Vec3::new(
                        n.x / if scl.x != 0.0 { scl.x } else { 1.0 },
                        n.y / if scl.y != 0.0 { scl.y } else { 1.0 },
                        n.z / if scl.z != 0.0 { scl.z } else { 1.0 },
                    );
                    q = Vec3::new(q.x, q.y * cx - q.z * sx, q.y * sx + q.z * cx);
                    q = Vec3::new(q.x * cy + q.z * sy, q.y, -q.x * sy + q.z * cy);
                    q = Vec3::new(q.x * cz - q.y * sz, q.x * sz + q.y * cz, q.z);
                    axis.map(|a| a.convert(q)).unwrap_or(q)
                })
            } else {
                None
            };
            if let Some(n) = corner_normal {
                if normal_acc.len() <= mapped {
                    normal_acc.resize(mapped + 1, Vec3::ZERO);
                    normal_cnt.resize(mapped + 1, 0);
                }
                normal_acc[mapped] = normal_acc[mapped] + n;
                normal_cnt[mapped] += 1;
            }
            if cur_verts.last().copied() != Some(mapped) {
                cur_verts.push(mapped);
                if let Some(uv) = corner_uv {
                    cur_uvs.push(uv);
                }
                if let Some(n) = corner_normal {
                    cur_cns.push(if n.len_sq() > 1e-18 { n.normalized() } else { n });
                }
            }
            if is_end {
                if cur_verts.len() >= 3 && cur_verts.first() == cur_verts.last() {
                    cur_verts.pop();
                    cur_uvs.pop();
                    cur_cns.pop();
                }
                if cur_verts.len() >= 3 {
                    if mesh.faces.len() >= max_faces {
                        return Err(format!("FBX exceeds max face budget ({max_faces})"));
                    }
                    let mut f = Face::new(std::mem::take(&mut cur_verts), mesh.alloc_lineage(), 0)
                        .with_tag("imported");
                    if cur_uvs.len() == f.verts.len() {
                        f.uvs = std::mem::take(&mut cur_uvs);
                    }
                    // Audit F6: per-corner split normals verbatim.
                    if cur_cns.len() == f.verts.len() {
                        f.corner_normals = std::mem::take(&mut cur_cns);
                    }
                    if let Some(&mid) = geom.mat_indices.get(face_idx) {
                        f.mat_id = mid.max(0) as u16;
                    }
                    mesh.faces.push(f);
                }
                cur_verts.clear();
                cur_uvs.clear();
                cur_cns.clear();
                face_idx += 1;
            }
        }
        vert_maps.push(vert_map);
    }
    if normal_cnt.iter().any(|&c| c > 0) {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                let a = normal_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if mesh.faces.is_empty() {
        return Err("FBX contained no valid polygon faces".into());
    }
    // Audit F1: a negative-determinant axis declaration reflects the
    // geometry; restore winding orientation before the volume check.
    if axis.is_some_and(|a| a.det_sign() < 0.0) {
        mesh.flip_winding();
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok((mesh, vert_maps))
}

/// Import a binary (v7100–v7700) or ASCII `.fbx` mesh with size and face budgets.
pub fn read_fbx_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    let scene = extract_fbx_scene(bytes, max_bytes)?;
    Ok(build_fbx_mesh(scene.geoms, max_faces, scene.axis)?.0)
}

/// Import a binary or ASCII `.fbx` with its rig side-channel (GEO-03):
/// the welded mesh plus `LimbNode` bones, skin weights remapped onto the
/// welded vertices, and animation curves resolved through `OP`
/// connections. Files without deformers yield empty rig vectors.
pub fn read_fbx_rigged_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<FbxRiggedMesh, String> {
    let scene = extract_fbx_scene(bytes, max_bytes)?;
    let ParsedFbxScene {
        geoms,
        bones,
        clusters_by_geom,
        curves,
        axis,
    } = scene;
    let (mesh, vert_maps) = build_fbx_mesh(geoms, max_faces, axis)?;
    let mut skin_weights: Vec<FbxSkinWeight> = Vec::new();
    // Deterministic order: geometry index, then cluster, then index list.
    let mut geom_keys: Vec<usize> = clusters_by_geom.keys().copied().collect();
    geom_keys.sort_unstable();
    for gi in geom_keys {
        let Some(vert_map) = vert_maps.get(gi) else { continue };
        for cluster in &clusters_by_geom[&gi] {
            for (k, &raw_idx) in cluster.indexes.iter().enumerate() {
                let Some(&weight) = cluster.weights.get(k) else { continue };
                if !weight.is_finite() || weight == 0.0 {
                    continue;
                }
                let Ok(vi) = usize::try_from(raw_idx) else { continue };
                let Some(Some(vertex)) = vert_map.get(vi).copied() else {
                    continue;
                };
                skin_weights.push(FbxSkinWeight {
                    vertex,
                    bone_id: cluster.bone_id,
                    weight,
                });
            }
        }
    }
    Ok(FbxRiggedMesh {
        mesh,
        bones,
        skin_weights,
        animations: curves,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_fbx_node<F: FnOnce(&mut Vec<u8>)>(
        buf: &mut Vec<u8>,
        name: &str,
        props: &[(&str, &[u8])],
        children: Option<F>,
    ) {
        let header_pos = buf.len();
        buf.extend_from_slice(&[0u8; 13]);
        buf[header_pos + 12] = name.len() as u8;
        buf.extend_from_slice(name.as_bytes());
        let prop_start = buf.len();
        for (ty, payload) in props {
            buf.push(ty.as_bytes()[0]);
            buf.extend_from_slice(payload);
        }
        let prop_len = (buf.len() - prop_start) as u32;
        if let Some(f) = children {
            f(buf);
            buf.extend_from_slice(&[0u8; 13]);
        }
        let end_off = buf.len() as u32;
        buf[header_pos..header_pos + 4].copy_from_slice(&end_off.to_le_bytes());
        buf[header_pos + 4..header_pos + 8].copy_from_slice(&(props.len() as u32).to_le_bytes());
        buf[header_pos + 8..header_pos + 12].copy_from_slice(&prop_len.to_le_bytes());
    }

    fn fbx_arr_header(cnt: usize, raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(cnt as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(raw);
        out
    }

    #[test]
    fn fbx_ascii_and_binary_importers_preserve_topology_and_uvs() {
        let ascii = br#"; FBX 7.4.0 project file
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0, 2,0,0, 2,2,0, 0,2,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
        LayerElementUV: 0 {
            MappingInformationType: "ByPolygonVertex"
            UV: *8 { a: 0,0, 1,0, 1,1, 0,1 }
            UVIndex: *4 { a: 0,1,2,3 }
        }
    }
}
"#;
        let m_ascii = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        assert_eq!(m_ascii.faces.len(), 1);
        assert_eq!(m_ascii.faces[0].uvs, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);

        // Minimal v7400 binary FBX quad written with absolute file offsets
        let mut verts_raw = Vec::new();
        for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            verts_raw.extend_from_slice(&f.to_le_bytes());
        }
        let mut idx_raw = Vec::new();
        for i in [0i32, 1, 2, -4] {
            idx_raw.extend_from_slice(&i.to_le_bytes());
        }
        let v_arr = fbx_arr_header(12, &verts_raw);
        let i_arr = fbx_arr_header(4, &idx_raw);
        let mut s_prop = Vec::new();
        s_prop.extend_from_slice(&4u32.to_le_bytes());
        s_prop.extend_from_slice(b"Mesh");

        let mut bin = Vec::new();
        bin.extend_from_slice(FBX_BINARY_MAGIC);
        bin.extend_from_slice(&[0x1A, 0x00]);
        bin.extend_from_slice(&7400u32.to_le_bytes());
        write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
            write_fbx_node(
                b,
                "Geometry",
                &[("L", &42i64.to_le_bytes()), ("S", &s_prop)],
                Some(|gb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                    write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                }),
            );
        }));
        bin.extend_from_slice(&[0u8; 13]);

        let m_bin = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_eq!(m_bin.verts.len(), 4);
        assert_eq!(m_bin.faces.len(), 1);
    }

    #[test]
    fn fbx_ascii_nonfinite_normal_errors() {
        // Audit EF-N1 regression: a NaN normal component must error
        // instead of dropping the triple and shifting NormalsIndex mapping.
        let ascii = br#"; FBX 7.4.0 project file
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
        LayerElementNormal: 0 {
            MappingInformationType: "ByVertice"
            Normals: *12 { a: nan,0,0, 0,0,1, 0,0,1, 0,0,1 }
        }
    }
}
"#;
        assert!(read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).is_err());
    }

    fn s_payload(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out
    }

    fn assert_quad_at(m: &PolyMesh, expected: [[f64; 3]; 4]) {
        assert_eq!(m.faces.len(), 1);
        assert_eq!(m.verts.len(), 4);
        for e in expected {
            assert!(
                m.verts
                    .iter()
                    .any(|v| (v.x - e[0]).abs() < 1e-9 && (v.y - e[1]).abs() < 1e-9 && (v.z - e[2]).abs() < 1e-9),
                "missing transformed vertex {e:?} in {:?}",
                m.verts
            );
        }
    }

    #[test]
    fn fbx_binary_model_trs_transforms_geometry() {
        // Quad (0,0,0)(1,0,0)(1,1,0)(0,1,0) with Model TRS
        // T=(10,20,30) R=(0,0,90) S=(2,1,1): p' = T + Rz90 * (S ∘ p).
        let expected = [
            [10.0, 20.0, 30.0],
            [10.0, 22.0, 30.0],
            [9.0, 22.0, 30.0],
            [9.0, 20.0, 30.0],
        ];
        let mut verts_raw = Vec::new();
        for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            verts_raw.extend_from_slice(&f.to_le_bytes());
        }
        let mut idx_raw = Vec::new();
        for i in [0i32, 1, 2, -4] {
            idx_raw.extend_from_slice(&i.to_le_bytes());
        }
        let v_arr = fbx_arr_header(12, &verts_raw);
        let i_arr = fbx_arr_header(4, &idx_raw);
        let s_mesh = s_payload("Mesh");
        let d = |v: f64| v.to_le_bytes();
        let p_trans = s_payload("Lcl Translation");
        let p_rot = s_payload("Lcl Rotation");
        let p_scale = s_payload("Lcl Scaling");
        let s_a = s_payload("A");
        let s_empty = s_payload("");

        let mut bin = Vec::new();
        bin.extend_from_slice(FBX_BINARY_MAGIC);
        bin.extend_from_slice(&[0x1A, 0x00]);
        bin.extend_from_slice(&7400u32.to_le_bytes());
        write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
            write_fbx_node(
                b,
                "Geometry",
                &[("L", &42i64.to_le_bytes()), ("S", &s_mesh)],
                Some(|gb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                    write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                }),
            );
            write_fbx_node(
                b,
                "Model",
                &[("L", &7i64.to_le_bytes()), ("S", &s_mesh)],
                Some(|mb: &mut Vec<u8>| {
                    write_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                        let none_f: Option<fn(&mut Vec<u8>)> = None;
                        write_fbx_node(
                            pb,
                            "P",
                            &[
                                ("S", &p_trans),
                                ("S", &p_trans),
                                ("S", &s_empty),
                                ("S", &s_a),
                                ("D", &d(10.0)),
                                ("D", &d(20.0)),
                                ("D", &d(30.0)),
                            ],
                            none_f,
                        );
                        write_fbx_node(
                            pb,
                            "P",
                            &[
                                ("S", &p_rot),
                                ("S", &p_rot),
                                ("S", &s_empty),
                                ("S", &s_a),
                                ("D", &d(0.0)),
                                ("D", &d(0.0)),
                                ("D", &d(90.0)),
                            ],
                            none_f,
                        );
                        write_fbx_node(
                            pb,
                            "P",
                            &[
                                ("S", &p_scale),
                                ("S", &p_scale),
                                ("S", &s_empty),
                                ("S", &s_a),
                                ("D", &d(2.0)),
                                ("D", &d(1.0)),
                                ("D", &d(1.0)),
                            ],
                            none_f,
                        );
                    }));
                }),
            );
        }));
        let s_oo = s_payload("OO");
        write_fbx_node(
            &mut bin,
            "Connections",
            &[],
            Some(|cb: &mut Vec<u8>| {
                let none_f: Option<fn(&mut Vec<u8>)> = None;
                write_fbx_node(
                    cb,
                    "C",
                    &[("S", &s_oo), ("L", &42i64.to_le_bytes()), ("L", &7i64.to_le_bytes())],
                    none_f,
                );
            }),
        );
        bin.extend_from_slice(&[0u8; 13]);

        let m = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_quad_at(&m, expected);
    }

    #[test]
    fn fbx_ascii_declared_yup_axes_convert_to_zup() {
        // Audit F1 regression: GlobalSettings declares Y-up (UpAxis=1,
        // FrontAxis=2 sign -1, CoordAxis=0); the file-space XZ quad at
        // y=2 must land in the engine XY... Z-up vertical plane z=2.
        let ascii = br#"; FBX 7.4.0 project file
GlobalSettings:  {
    Properties70:  {
        P: "UpAxis", "int", "Integer", "", 1
        P: "UpAxisSign", "int", "Integer", "", 1
        P: "FrontAxis", "int", "Integer", "", 2
        P: "FrontAxisSign", "int", "Integer", "", -1
        P: "CoordAxis", "int", "Integer", "", 0
        P: "CoordAxisSign", "int", "Integer", "", 1
    }
}
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,2,0, 2,2,0, 2,2,1, 0,2,1 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    }
    Model: 2002, "Model::Quad", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 0, 0, 0
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 0
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 1, 1, 1
        }
    }
}
"#;
        let m = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        let bb = m.aabb();
        let size = bb.size();
        assert!(
            (size.x - 2.0).abs() < 1e-9 && (size.y - 1.0).abs() < 1e-9 && size.z.abs() < 1e-9,
            "F1: Y-up quad must convert to Z-up plane, aabb size {size:?}"
        );
        assert!(
            m.verts.iter().all(|v| (v.z - 2.0).abs() < 1e-9),
            "F1: all verts must sit at engine z=2, got {:?}",
            m.verts
        );
    }

    #[test]
    fn fbx_ascii_model_trs_transforms_geometry() {
        let ascii = br#"; FBX 7.4.0 project file
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    }
    Model: 2002, "Model::Quad", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 10, 20, 30
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 90
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 2, 1, 1
        }
    }
}
"#;
        let m = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        assert_quad_at(
            &m,
            [
                [10.0, 20.0, 30.0],
                [10.0, 22.0, 30.0],
                [9.0, 22.0, 30.0],
                [9.0, 20.0, 30.0],
            ],
        );
    }

    #[test]
    fn fbx_binary_normals_are_stored_per_vertex() {
        let mut verts_raw = Vec::new();
        for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            verts_raw.extend_from_slice(&f.to_le_bytes());
        }
        let mut idx_raw = Vec::new();
        for i in [0i32, 1, 2, -4] {
            idx_raw.extend_from_slice(&i.to_le_bytes());
        }
        let mut normals_raw = Vec::new();
        for _ in 0..4 {
            for f in [0.0f64, 0.0, 2.0] {
                normals_raw.extend_from_slice(&f.to_le_bytes());
            }
        }
        let v_arr = fbx_arr_header(12, &verts_raw);
        let i_arr = fbx_arr_header(4, &idx_raw);
        let n_arr = fbx_arr_header(12, &normals_raw);
        let s_mesh = s_payload("Mesh");
        let s_byvert = s_payload("ByVertice");

        let mut bin = Vec::new();
        bin.extend_from_slice(FBX_BINARY_MAGIC);
        bin.extend_from_slice(&[0x1A, 0x00]);
        bin.extend_from_slice(&7400u32.to_le_bytes());
        write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
            write_fbx_node(
                b,
                "Geometry",
                &[("L", &42i64.to_le_bytes()), ("S", &s_mesh)],
                Some(|gb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                    write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                    write_fbx_node(gb, "LayerElementNormal", &[], Some(|nb: &mut Vec<u8>| {
                        let none_f2: Option<fn(&mut Vec<u8>)> = None;
                        write_fbx_node(nb, "MappingInformationType", &[("S", &s_byvert)], none_f2);
                        write_fbx_node(nb, "Normals", &[("d", &n_arr)], none_f2);
                    }));
                }),
            );
        }));
        bin.extend_from_slice(&[0u8; 13]);

        let m = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_eq!(m.verts.len(), 4);
        assert_eq!(m.vertex_normals.len(), m.verts.len());
        assert!(
            m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
            "stored unit +z normals expected: {:?}",
            m.vertex_normals
        );
        // Audit F6: the same normals persist per corner on the face.
        assert_eq!(m.faces.len(), 1);
        assert!(
            m.faces[0]
                .corner_normals
                .iter()
                .all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
            "per-corner +z normals expected: {:?}",
            m.faces[0].corner_normals
        );
        assert_eq!(m.faces[0].corner_normals.len(), m.faces[0].verts.len());
    }

    #[test]
    fn fbx_ascii_writer_roundtrips_through_own_reader() {
        let m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let bytes = write_fbx_ascii_bytes(&m).unwrap();
        let back = read_fbx_bytes_with_limits(&bytes, 1024 * 1024, 10000).unwrap();
        assert_eq!(back.faces.len(), m.faces.len());
        assert!(
            (back.signed_volume() - m.signed_volume()).abs() < 1e-6,
            "roundtrip volume {} vs {}",
            back.signed_volume(),
            m.signed_volume()
        );
        assert_eq!(back.vertex_normals.len(), back.verts.len(), "writer normals must be stored on reimport");
    }

    #[test]
    fn fbx_blender_rigged_fixture_recovers_bones_weights_and_curves() {
        // GEO-03: real binary FBX exported by Blender 5.3.1: a quad with
        // vertex groups bound to a 2-bone armature (plus the exporter's
        // Tip_end leaf bone), one BindPose, and baked TRS animation
        // curves (Tip Lcl Rotation d|Z goes 0 -> 45 degrees over frames).
        let bytes = include_bytes!("test_fixtures/blender_rigged.fbx");
        let rig = read_fbx_rigged_bytes_with_limits(bytes, 1024 * 1024, 10_000).unwrap();
        assert_eq!(rig.mesh.faces.len(), 1);
        assert_eq!(rig.mesh.verts.len(), 4);

        let bone = |name: &str| {
            rig.bones
                .iter()
                .find(|b| b.name == name)
                .unwrap_or_else(|| panic!("bone {name} missing from {:?}", rig.bones))
        };
        let root = bone("Root");
        let tip = bone("Tip");
        assert_eq!(tip.parent_id, Some(root.id));
        assert_eq!(root.parent_id, None);
        assert!(root.bind_world.is_some() && tip.bind_world.is_some());
        assert_eq!(bone("Tip_end").parent_id, Some(tip.id));

        let weight_of = |vertex: usize, bone_id: i64| {
            rig.skin_weights
                .iter()
                .find(|w| w.vertex == vertex && w.bone_id == bone_id)
                .map(|w| w.weight)
        };
        // Polygon order 0,1,2,3 welds in that order; Blender groups:
        // Root = verts {0,3}, Tip = verts {1,2}, all weights 1.0.
        assert_eq!(weight_of(0, root.id), Some(1.0));
        assert_eq!(weight_of(3, root.id), Some(1.0));
        assert_eq!(weight_of(1, tip.id), Some(1.0));
        assert_eq!(weight_of(2, tip.id), Some(1.0));
        assert_eq!(rig.skin_weights.len(), 4);

        let curve = rig
            .animations
            .iter()
            .find(|c| {
                c.target_id == tip.id && c.property == "Lcl Rotation" && c.channel == "d|Z"
            })
            .expect("Tip rotation Z curve missing");
        assert_eq!(curve.times_sec.len(), 10);
        assert_eq!(curve.values.len(), 10);
        assert!((curve.times_sec[0] - 1.0 / 24.0).abs() < 1e-9);
        assert!((curve.times_sec[9] - 10.0 / 24.0).abs() < 1e-9);
        assert!(curve.values[0].abs() < 1e-6);
        assert!((curve.values[9] - 45.0).abs() < 1e-4, "values: {:?}", curve.values);

        // The mesh-only entry point must keep working on the same file.
        let mesh = read_fbx_bytes_with_limits(bytes, 1024 * 1024, 10_000).unwrap();
        assert_eq!(mesh.faces.len(), 1);
    }

    #[test]
    fn fbx_ascii_rigged_scene_recovers_bones_weights_and_curves() {
        // GEO-03 ASCII path: hand-written ASCII FBX in the standard node
        // layout (Models with LimbNode subtype, Skin+Cluster deformers,
        // BindPose, AnimationCurve/Node, OO/OP connections).
        let ascii = br#"; FBX 7.4.0 project file
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0, 2,0,0, 2,1,0, 0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    }
    Model: 2001, "Model::Root", "LimbNode" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 0, 0, 0
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 0
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 1, 1, 1
        }
    }
    Model: 2002, "Model::Tip", "LimbNode" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 0, 1, 0
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 0
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 1, 1, 1
        }
    }
    Pose: 3001, "Pose::Bind", "BindPose" {
        PoseNode:  {
            Node: 2001
            Matrix: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1 }
        }
        PoseNode:  {
            Node: 2002
            Matrix: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,5, 0,0,0,1 }
        }
    }
    Deformer: 4001, "Deformer::Skin", "Skin" {
    }
    Deformer: 4002, "Deformer::RootSub", "Cluster" {
        Indexes: *2 { a: 0,3 }
        Weights: *2 { a: 1,1 }
    }
    Deformer: 4003, "Deformer::TipSub", "Cluster" {
        Indexes: *2 { a: 1,2 }
        Weights: *2 { a: 0.25,0.75 }
    }
    AnimationCurveNode: 5001, "AnimCurveNode::R", "" {
        Properties70:  {
            P: "d|X", "Number", "", "A", 0
            P: "d|Z", "Number", "", "A", 0
        }
    }
    AnimationCurve: 6001, "AnimCurve::", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 0,90 }
    }
}
Connections:  {
    C: "OO", 4001, 1001
    C: "OO", 4002, 4001
    C: "OO", 2001, 4002
    C: "OO", 4003, 4001
    C: "OO", 2002, 4003
    C: "OO", 2002, 2001
    C: "OP", 6001, 5001, "d|Z"
    C: "OP", 5001, 2002, "Lcl Rotation"
}
"#;
        let rig = read_fbx_rigged_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        assert_eq!(rig.mesh.faces.len(), 1);
        assert_eq!(rig.mesh.verts.len(), 4);
        let root = rig.bones.iter().find(|b| b.name == "Root").unwrap();
        let tip = rig.bones.iter().find(|b| b.name == "Tip").unwrap();
        assert_eq!(tip.parent_id, Some(root.id));
        assert_eq!(root.parent_id, None);
        assert!(root.bind_world.is_some_and(|m| m[15] == 1.0));
        assert!(tip.bind_world.is_some_and(|m| m[11] == 5.0));
        assert_eq!(rig.skin_weights.len(), 4);
        let w = |bone_id: i64, vertex: usize| {
            rig.skin_weights
                .iter()
                .find(|s| s.bone_id == bone_id && s.vertex == vertex)
                .map(|s| s.weight)
        };
        assert_eq!(w(root.id, 0), Some(1.0));
        assert_eq!(w(tip.id, 1), Some(0.25));
        assert_eq!(w(tip.id, 2), Some(0.75));
        assert_eq!(rig.animations.len(), 1);
        let curve = &rig.animations[0];
        assert_eq!(curve.target_id, tip.id);
        assert_eq!(curve.property, "Lcl Rotation");
        assert_eq!(curve.channel, "d|Z");
        assert_eq!(curve.times_sec, vec![0.0, 1.0]);
        assert_eq!(curve.values, vec![0.0, 90.0]);
    }

    #[test]
    fn fbx_deeply_nested_nodes_error_instead_of_stack_overflow() {
        // Audit F29 regression: 300-deep node nesting must produce Err
        // via the depth cap, never a stack overflow abort.
        fn nested_bytes(depth: usize) -> Vec<u8> {
            // Each level: 13-byte header + 1-byte name; leaf span 27.
            let mut sizes = vec![27usize; depth];
            for i in (0..depth - 1).rev() {
                sizes[i] = 14 + sizes[i + 1] + 13;
            }
            let mut starts = Vec::with_capacity(depth);
            let mut p = 27usize;
            for i in 0..depth {
                starts.push(p);
                p += 14;
                let _ = sizes[i];
            }
            let mut buf = Vec::new();
            buf.extend_from_slice(FBX_BINARY_MAGIC);
            buf.extend_from_slice(&[0x1A, 0x00]);
            buf.extend_from_slice(&7400u32.to_le_bytes());
            for i in 0..depth {
                let end = starts[i] + sizes[i];
                buf.extend_from_slice(&(end as u32).to_le_bytes());
                buf.extend_from_slice(&0u32.to_le_bytes());
                buf.extend_from_slice(&0u32.to_le_bytes());
                buf.push(1u8);
                buf.push(b'N');
            }
            for _ in 0..=depth {
                buf.extend_from_slice(&[0u8; 13]);
            }
            buf
        }
        let bytes = nested_bytes(300);
        let err = read_fbx_bytes_with_limits(&bytes, 1024 * 1024, 1000).unwrap_err();
        assert!(err.contains("depth"), "got: {err}");
    }

    #[test]
    fn zlib_limited_rejects_expansion_beyond_cap() {
        // Audit F29 regression: a zlib stored-block stream expanding far
        // past the cap must Err; the same stream under a higher cap works.
        fn zlib_stored(payload: &[u8]) -> Vec<u8> {
            let mut out = vec![0x78u8, 0x01];
            let mut chunks = payload.chunks(65_535).peekable();
            while let Some(c) = chunks.next() {
                let last = chunks.peek().is_none();
                out.push(if last { 1 } else { 0 });
                let len = c.len() as u16;
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(&(!len).to_le_bytes());
                out.extend_from_slice(c);
            }
            out.extend_from_slice(&[0, 0, 0, 0]);
            out
        }
        let payload = vec![0u8; 100_000];
        let stream = zlib_stored(&payload);
        assert!(crate::nodes::io_formats::inflate_zlib_limited(&stream, 1024).is_err());
        let ok = crate::nodes::io_formats::inflate_zlib_limited(&stream, 200_000).expect("under cap");
        assert_eq!(ok.len(), 100_000);
    }
}
