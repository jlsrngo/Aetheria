//! Pure-Rust FBX (`.fbx` binary v7100–v7700 and ASCII v7400) mesh & rig importer/exporter.
//!
//! Imports `Geometry` `"Mesh"` nodes (`Vertices`, `PolygonVertexIndex`, named
//! `LayerElementUV` layers, `LayerElementNormal` (`ByPolygonVertex`, `ByVertice`,
//! `ByPolygon`, `AllSame`), `LayerElementColor`, `LayerElementTangent`),
//! `Material` slots (`OO` Material->Model connections), full `Model` parent
//! hierarchies with pivots/PreRotation/PostRotation/Geometric offsets, and
//! `GlobalSettings` `UpAxis` + `UnitScaleFactor` normalization into Z-up
//! meter-scale [`PolyMesh`] geometry.
//!
//! [`read_fbx_rigged_bytes_with_limits`] additionally returns the rig
//! side-channel (GEO-03): `LimbNode` bones transformed into engine space,
//! bind-pose (`TransformLink` preferred, `BindPose` fallback), Skin/Cluster
//! weights remapped onto welded vertices, and `AnimationCurve` keyframes
//! filtered by active `AnimationStack`/`Takes.Current`.
//!
//! [`write_fbx_ascii_bytes`] / [`write_fbx_ascii_bytes_with_unit`] export
//! Z-up FBX 7.4 ASCII with `UnitScaleFactor`, `ByPolygonVertex` split normals,
//! named UV layers, vertex colors, and material slots.

use crate::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, Material, PolyMesh};
use crate::nodes::io_formats::inflate_zlib_limited;
use crate::units::Unit;
use smallvec::SmallVec;
use std::collections::{BTreeMap, HashMap, HashSet};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum FbxElemMap {
    ByPolygonVertex,
    ByVertex,
    ByPolygon,
    AllSame,
}

impl FbxElemMap {
    fn parse(s: &str) -> Self {
        match s.trim() {
            "ByVertice" | "ByVertex" => Self::ByVertex,
            "ByPolygon" => Self::ByPolygon,
            "AllSame" => Self::AllSame,
            _ => Self::ByPolygonVertex,
        }
    }
}

struct ParsedFbxUvLayer {
    name: String,
    uvs: Vec<[f32; 2]>,
    uv_idx: Vec<i32>,
    mapping: FbxElemMap,
}

struct ParsedFbxColorLayer {
    name: String,
    colors: Vec<[f32; 4]>,
    col_idx: Vec<i32>,
    mapping: FbxElemMap,
}

struct ParsedFbxTangentLayer {
    tangents: Vec<[f64; 4]>,
    idx: Vec<i32>,
    mapping: FbxElemMap,
}

#[derive(Clone)]
struct ParsedFbxMaterial {
    name: String,
    diffuse: [f32; 4],
    emissive: [f32; 3],
    metallic: f32,
    roughness: f32,
}

impl Default for ParsedFbxMaterial {
    fn default() -> Self {
        Self {
            name: "Material".into(),
            diffuse: [0.78, 0.80, 0.84, 1.0],
            emissive: [0.0, 0.0, 0.0],
            metallic: 0.0,
            roughness: 0.55,
        }
    }
}

struct ParsedFbxGeom {
    id: i64,
    name: String,
    verts: Vec<Vec3>,
    poly_idx: Vec<i32>,
    uv_layers: Vec<ParsedFbxUvLayer>,
    normals: Vec<Vec3>,
    norm_idx: Vec<i32>,
    norm_mapping: FbxElemMap,
    color_layers: Vec<ParsedFbxColorLayer>,
    tangent_layer: Option<ParsedFbxTangentLayer>,
    mat_indices: Vec<i32>,
    mat_mapping: FbxElemMap,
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

#[derive(Clone)]
struct ParsedFbxModel {
    id: i64,
    name: String,
    subtype: String,
    lcl_t: [f64; 3],
    lcl_r: [f64; 3],
    lcl_s: [f64; 3],
    pre_rot: [f64; 3],
    post_rot: [f64; 3],
    rot_off: [f64; 3],
    rot_piv: [f64; 3],
    scl_off: [f64; 3],
    scl_piv: [f64; 3],
    geom_t: [f64; 3],
    geom_r: [f64; 3],
    geom_s: [f64; 3],
}

impl ParsedFbxModel {
    fn new(id: i64, name: String, subtype: String) -> Self {
        Self {
            id,
            name,
            subtype,
            lcl_t: [0.0, 0.0, 0.0],
            lcl_r: [0.0, 0.0, 0.0],
            lcl_s: [1.0, 1.0, 1.0],
            pre_rot: [0.0, 0.0, 0.0],
            post_rot: [0.0, 0.0, 0.0],
            rot_off: [0.0, 0.0, 0.0],
            rot_piv: [0.0, 0.0, 0.0],
            scl_off: [0.0, 0.0, 0.0],
            scl_piv: [0.0, 0.0, 0.0],
            geom_t: [0.0, 0.0, 0.0],
            geom_r: [0.0, 0.0, 0.0],
            geom_s: [1.0, 1.0, 1.0],
        }
    }

    fn apply_prop(&mut self, prop: &str, v: [f64; 3]) {
        match prop {
            "Lcl Translation" => self.lcl_t = v,
            "Lcl Rotation" => self.lcl_r = v,
            "Lcl Scaling" => self.lcl_s = v,
            "PreRotation" => self.pre_rot = v,
            "PostRotation" => self.post_rot = v,
            "RotationOffset" => self.rot_off = v,
            "RotationPivot" => self.rot_piv = v,
            "ScalingOffset" => self.scl_off = v,
            "ScalingPivot" => self.scl_piv = v,
            "GeometricTranslation" => self.geom_t = v,
            "GeometricRotation" => self.geom_r = v,
            "GeometricScaling" => self.geom_s = v,
            _ => {}
        }
    }

    fn local_matrix(&self) -> [f64; 16] {
        // FBX SDK standard node local matrix:
        // M = T * Roff * Rp * Rpre * R * Rpost^-1 * Rp^-1 * Soff * Sp * S * Sp^-1
        let t = fbx_m4_translate(self.lcl_t);
        let roff = fbx_m4_translate(self.rot_off);
        let rp = fbx_m4_translate(self.rot_piv);
        let rp_inv = fbx_m4_translate([-self.rot_piv[0], -self.rot_piv[1], -self.rot_piv[2]]);
        let rpre = fbx_m4_rot_xyz(self.pre_rot);
        let r = fbx_m4_rot_xyz(self.lcl_r);
        let rpost_inv = fbx_m4_transpose_3x3(&fbx_m4_rot_xyz(self.post_rot));
        let soff = fbx_m4_translate(self.scl_off);
        let sp = fbx_m4_translate(self.scl_piv);
        let sp_inv = fbx_m4_translate([-self.scl_piv[0], -self.scl_piv[1], -self.scl_piv[2]]);
        let s = fbx_m4_scale(self.lcl_s);
        let mut m = fbx_m4_mul(&t, &roff);
        m = fbx_m4_mul(&m, &rp);
        m = fbx_m4_mul(&m, &rpre);
        m = fbx_m4_mul(&m, &r);
        m = fbx_m4_mul(&m, &rpost_inv);
        m = fbx_m4_mul(&m, &rp_inv);
        m = fbx_m4_mul(&m, &soff);
        m = fbx_m4_mul(&m, &sp);
        m = fbx_m4_mul(&m, &s);
        fbx_m4_mul(&m, &sp_inv)
    }

    fn geometric_matrix(&self) -> [f64; 16] {
        let gt = fbx_m4_translate(self.geom_t);
        let gr = fbx_m4_rot_xyz(self.geom_r);
        let gs = fbx_m4_scale(self.geom_s);
        let m = fbx_m4_mul(&gt, &gr);
        fbx_m4_mul(&m, &gs)
    }
}

fn fbx_m4_identity() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn fbx_m4_translate(t: [f64; 3]) -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        t[0], t[1], t[2], 1.0,
    ]
}

fn fbx_m4_scale(s: [f64; 3]) -> [f64; 16] {
    [
        s[0], 0.0, 0.0, 0.0,
        0.0, s[1], 0.0, 0.0,
        0.0, 0.0, s[2], 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn fbx_m4_rot_xyz(deg: [f64; 3]) -> [f64; 16] {
    // Column-major R = Rz * Ry * Rx
    let (rx, ry, rz) = (deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
    let (sx, cx) = (rx.sin(), rx.cos());
    let (sy, cy) = (ry.sin(), ry.cos());
    let (sz, cz) = (rz.sin(), rz.cos());
    [
        cz * cy,
        sz * cy,
        -sy,
        0.0,
        cz * sy * sx - sz * cx,
        sz * sy * sx + cz * cx,
        cy * sx,
        0.0,
        cz * sy * cx + sz * sx,
        sz * sy * cx - cz * sx,
        cy * cx,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

fn fbx_m4_transpose_3x3(m: &[f64; 16]) -> [f64; 16] {
    [
        m[0], m[4], m[8], 0.0,
        m[1], m[5], m[9], 0.0,
        m[2], m[6], m[10], 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn fbx_m4_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4)
                .map(|k| a[k * 4 + row] * b[col * 4 + k])
                .sum();
        }
    }
    out
}

fn fbx_m4_transform_point(m: &[f64; 16], v: Vec3) -> Vec3 {
    Vec3::new(
        m[0] * v.x + m[4] * v.y + m[8] * v.z + m[12],
        m[1] * v.x + m[5] * v.y + m[9] * v.z + m[13],
        m[2] * v.x + m[6] * v.y + m[10] * v.z + m[14],
    )
}

fn fbx_m4_normal_mat3(m: &[f64; 16]) -> [f64; 9] {
    // Cofactor transpose (inverse transpose up to positive determinant scale).
    let (a00, a01, a02) = (m[0], m[4], m[8]);
    let (a10, a11, a12) = (m[1], m[5], m[9]);
    let (a20, a21, a22) = (m[2], m[6], m[10]);
    let c00 = a11 * a22 - a12 * a21;
    let c01 = -(a10 * a22 - a12 * a20);
    let c02 = a10 * a21 - a11 * a20;
    let c10 = -(a01 * a22 - a02 * a21);
    let c11 = a00 * a22 - a02 * a20;
    let c12 = -(a00 * a21 - a01 * a20);
    let c20 = a01 * a12 - a02 * a11;
    let c21 = -(a00 * a12 - a02 * a10);
    let c22 = a00 * a11 - a01 * a10;
    let det = a00 * c00 + a01 * c01 + a02 * c02;
    let sign = if det < 0.0 { -1.0 } else { 1.0 };
    [
        c00 * sign, c01 * sign, c02 * sign,
        c10 * sign, c11 * sign, c12 * sign,
        c20 * sign, c21 * sign, c22 * sign,
    ]
}

fn fbx_m3_transform_dir(n3: &[f64; 9], v: Vec3) -> Vec3 {
    Vec3::new(
        n3[0] * v.x + n3[1] * v.y + n3[2] * v.z,
        n3[3] * v.x + n3[4] * v.y + n3[5] * v.z,
        n3[6] * v.x + n3[7] * v.y + n3[8] * v.z,
    )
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

    fn convert_vec3_arr(&self, v: [f64; 3]) -> [f64; 3] {
        let out = self.convert(Vec3::new(v[0], v[1], v[2]));
        [out.x, out.y, out.z]
    }

    fn convert_channel(&self, ch: &str) -> (&'static str, f64) {
        let src_axis = match ch {
            "d|X" | "X" => 0,
            "d|Y" | "Y" => 1,
            "d|Z" | "Z" => 2,
            _ => return ("d|X", 1.0),
        };
        if self.coord == src_axis {
            ("d|X", self.coord_sign)
        } else if self.front == src_axis {
            ("d|Y", self.front_sign)
        } else {
            ("d|Z", self.up_sign)
        }
    }

    fn convert_bind_mat(&self, m: [f64; 16], unit_scale: f64) -> [f64; 16] {
        // Conjugate 3x3 basis B * M3 * B^T and convert row-vector translation [12..14].
        let bx = |v: [f64; 3]| self.convert_vec3_arr(v);
        let b_inv = |v: [f64; 3]| -> [f64; 3] {
            let mut out = [0.0f64; 3];
            out[self.coord as usize] = v[0] * self.coord_sign;
            out[self.front as usize] = v[1] * self.front_sign;
            out[self.up as usize] = v[2] * self.up_sign;
            out
        };
        let mul3 = |v: [f64; 3]| -> [f64; 3] {
            [
                m[0] * v[0] + m[4] * v[1] + m[8] * v[2],
                m[1] * v[0] + m[5] * v[1] + m[9] * v[2],
                m[2] * v[0] + m[6] * v[1] + m[10] * v[2],
            ]
        };
        let c0 = bx(mul3(b_inv([1.0, 0.0, 0.0])));
        let c1 = bx(mul3(b_inv([0.0, 1.0, 0.0])));
        let c2 = bx(mul3(b_inv([0.0, 0.0, 1.0])));
        let t = bx([m[12], m[13], m[14]]);
        [
            c0[0], c0[1], c0[2], m[3],
            c1[0], c1[1], c1[2], m[7],
            c2[0], c2[1], c2[2], m[11],
            t[0] * unit_scale, t[1] * unit_scale, t[2] * unit_scale, m[15],
        ]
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
    geoms: Vec<(ParsedFbxGeom, [f64; 16], Vec<ParsedFbxMaterial>)>,
    bones: Vec<FbxBone>,
    /// Skin clusters keyed by index into `geoms`.
    clusters_by_geom: HashMap<usize, Vec<ParsedFbxCluster>>,
    curves: Vec<FbxAnimCurve>,
    axis: Option<FbxAxisDecl>,
    unit_scale: f64,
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

/// Resolve full world transform + geometric offset matrix for each geometry object
/// across parent `Model -> Model` `OO` chains (audit F7).
fn resolve_model_world_matrix(
    model_id: i64,
    model_by_id: &HashMap<i64, &ParsedFbxModel>,
    parent_of: &HashMap<i64, i64>,
) -> [f64; 16] {
    let mut chain: Vec<&ParsedFbxModel> = Vec::new();
    let mut visited: HashSet<i64> = HashSet::new();
    let mut cur = Some(model_id);
    while let Some(mid) = cur {
        if !visited.insert(mid) {
            break;
        }
        let Some(&m) = model_by_id.get(&mid) else { break };
        chain.push(m);
        cur = parent_of.get(&mid).copied();
    }
    let mut world = fbx_m4_identity();
    for m in chain.into_iter().rev() {
        world = fbx_m4_mul(&world, &m.local_matrix());
    }
    world
}

/// Resolve bones / skin clusters / animation curves from the raw FBX
/// object and connection tables shared by the binary and ASCII paths.
/// `geom_index_by_id` maps a geometry object id to its position in
/// `ParsedFbxScene::geoms`. Unresolvable rig fragments are skipped so a
/// plain mesh import never regresses on rig-only oddities.
#[allow(clippy::too_many_arguments)]
fn resolve_fbx_rig(
    models: &[ParsedFbxModel],
    deformers: &HashMap<i64, (String, String)>, // id -> (name, subtype)
    clusters_raw: &HashMap<i64, ParsedFbxCluster>,
    bind_matrices: &HashMap<i64, [f64; 16]>,
    curve_data: &HashMap<i64, (Vec<f64>, Vec<f64>)>, // id -> (times_sec, values)
    anim_stacks: &[(i64, String)],
    anim_layers: &HashSet<i64>,
    takes_current: Option<&str>,
    conns: &[ParsedFbxConn],
    geom_index_by_id: &HashMap<i64, usize>,
    axis: Option<FbxAxisDecl>,
    unit_scale: f64,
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

    let mut bone_is_root: HashMap<i64, bool> = HashMap::new();
    let mut bones: Vec<FbxBone> = Vec::new();
    for m in models.iter().filter(|m| m.subtype == "LimbNode") {
        let parent_id = conns.iter().find_map(|c| {
            if c.kind == "OO" && c.child == m.id && is_bone(c.parent) {
                Some(c.parent)
            } else {
                None
            }
        });
        bone_is_root.insert(m.id, parent_id.is_none());
        // Audit F17: prefer skin Cluster TransformLink over Pose BindPose
        // (TransformLink reflects the weighted skeleton bind state; BindPose is fallback).
        let mut bind_world: Option<[f64; 16]> = None;
        for (cid, bid) in &cluster_bone {
            if *bid == m.id {
                if let Some(tl) = clusters_raw.get(cid).and_then(|raw| raw.transform_link) {
                    bind_world = Some(tl);
                    break;
                }
            }
        }
        if bind_world.is_none() {
            bind_world = bind_matrices.get(&m.id).copied();
        }
        // Audit F18 + F25: scale translations to meters and convert root/world bind space to Z-up.
        let mut tr = [
            m.lcl_t[0] * unit_scale,
            m.lcl_t[1] * unit_scale,
            m.lcl_t[2] * unit_scale,
        ];
        let mut rot = m.lcl_r;
        if let Some(ax) = axis {
            if parent_id.is_none() {
                tr = ax.convert_vec3_arr(tr);
                rot = ax.convert_vec3_arr(rot);
            }
            if let Some(bw) = bind_world {
                bind_world = Some(ax.convert_bind_mat(bw, unit_scale));
            }
        } else if (unit_scale - 1.0).abs() > 1e-12 {
            if let Some(mut bw) = bind_world {
                bw[12] *= unit_scale;
                bw[13] *= unit_scale;
                bw[14] *= unit_scale;
                bind_world = Some(bw);
            }
        }
        bones.push(FbxBone {
            id: m.id,
            name: m.name.clone(),
            parent_id,
            translation: tr,
            rotation_deg: rot,
            scale: m.lcl_s,
            bind_world,
        });
    }

    // Audit F17: select active AnimationStack (from Takes.Current, else first stack)
    // and collect active AnimationLayer ids to filter multi-take curve sets cleanly.
    let active_stack_id: Option<i64> = if anim_stacks.is_empty() {
        None
    } else if let Some(cur_name) = takes_current.filter(|s| !s.is_empty()) {
        anim_stacks
            .iter()
            .find(|(_, name)| name == cur_name || name.ends_with(cur_name))
            .or_else(|| anim_stacks.first())
            .map(|(id, _)| *id)
    } else {
        anim_stacks.first().map(|(id, _)| *id)
    };
    let mut active_layers: HashSet<i64> = HashSet::new();
    if let Some(stack_id) = active_stack_id {
        for c in conns.iter().filter(|c| c.kind == "OO") {
            if c.parent == stack_id && anim_layers.contains(&c.child) {
                active_layers.insert(c.child);
            }
        }
    }
    let mut node_layers: HashMap<i64, Vec<i64>> = HashMap::new();
    if !active_layers.is_empty() {
        for c in conns.iter().filter(|c| c.kind == "OO") {
            if anim_layers.contains(&c.parent) {
                node_layers.entry(c.child).or_default().push(c.parent);
            }
        }
    }

    // Animation curves: OP curve -> curve-node ("d|X"…) and
    // OP curve-node -> model ("Lcl Translation"…).
    let mut node_target: HashMap<i64, (i64, String)> = HashMap::new();
    let mut curve_channel: HashMap<i64, (i64, String)> = HashMap::new();
    for c in conns.iter().filter(|c| c.kind == "OP") {
        let Some(property) = &c.property else { continue };
        if model_by_id.contains_key(&c.parent) {
            if !active_layers.is_empty() {
                if let Some(layers) = node_layers.get(&c.child) {
                    if !layers.iter().any(|lid| active_layers.contains(lid)) {
                        continue;
                    }
                }
            }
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
        let is_root = bone_is_root.get(target_id).copied().unwrap_or(true);
        let mut out_channel = channel.clone();
        let mut out_values = values.clone();
        if property == "Lcl Translation" {
            let sgn = if let (Some(ax), true) = (axis, is_root) {
                let (mapped_ch, s) = ax.convert_channel(channel);
                out_channel = mapped_ch.to_string();
                s
            } else {
                1.0
            };
            let k = sgn * unit_scale;
            if (k - 1.0).abs() > 1e-12 {
                for v in &mut out_values {
                    *v *= k;
                }
            }
        } else if property == "Lcl Rotation" && is_root {
            if let Some(ax) = axis {
                let (mapped_ch, s) = ax.convert_channel(channel);
                out_channel = mapped_ch.to_string();
                if s < 0.0 {
                    for v in &mut out_values {
                        *v = -*v;
                    }
                }
            }
        }
        curves.push(FbxAnimCurve {
            target_id: *target_id,
            property: property.clone(),
            channel: out_channel,
            times_sec: times.clone(),
            values: out_values,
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
    let mut models: Vec<ParsedFbxModel> = Vec::new();
    let mut materials_by_id: HashMap<i64, ParsedFbxMaterial> = HashMap::new();
    let mut deformers: HashMap<i64, (String, String)> = HashMap::new();
    let mut clusters_raw: HashMap<i64, ParsedFbxCluster> = HashMap::new();
    let mut bind_matrices: HashMap<i64, [f64; 16]> = HashMap::new();
    let mut curve_data: HashMap<i64, (Vec<f64>, Vec<f64>)> = HashMap::new();
    let mut anim_stacks: Vec<(i64, String)> = Vec::new();
    let mut anim_layers: HashSet<i64> = HashSet::new();
    let mut takes_current: Option<String> = None;
    let mut conns: Vec<ParsedFbxConn> = Vec::new();
    // Declared axis system & unit scale pieces (audit F1, F25); signs default +1.
    let (mut ax_coord, mut ax_front, mut ax_up): (Option<i32>, Option<i32>, Option<i32>) =
        (None, None, None);
    let (mut ax_cs, mut ax_fs, mut ax_us) = (1.0f64, 1.0f64, 1.0f64);
    let mut unit_scale_factor: Option<f64> = None;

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
                    let geom_name = fbx_prop_str(obj.props.get(1))
                        .map(|r| fbx_display_name(&r))
                        .unwrap_or_default();
                    let mut verts = Vec::new();
                    let mut poly_idx = Vec::new();
                    let mut uv_layers: Vec<ParsedFbxUvLayer> = Vec::new();
                    let mut normals: Vec<Vec3> = Vec::new();
                    let mut norm_idx: Vec<i32> = Vec::new();
                    let mut norm_mapping = FbxElemMap::ByPolygonVertex;
                    let mut color_layers: Vec<ParsedFbxColorLayer> = Vec::new();
                    let mut tangent_layer: Option<ParsedFbxTangentLayer> = None;
                    let mut mat_indices = Vec::new();
                    let mut mat_mapping = FbxElemMap::ByPolygon;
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
                        } else if child.name == "LayerElementUV" {
                            let mut layer_name = String::new();
                            let mut uvs = Vec::new();
                            let mut uv_idx = Vec::new();
                            let mut mapping = FbxElemMap::ByPolygonVertex;
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "Name" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            layer_name = s.trim().to_string();
                                        }
                                    }
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            mapping = FbxElemMap::parse(s);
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
                            if !uvs.is_empty() {
                                if layer_name.is_empty() {
                                    layer_name = if uv_layers.is_empty() {
                                        "UVMap".to_string()
                                    } else {
                                        format!("UVMap.{}", uv_layers.len())
                                    };
                                }
                                uv_layers.push(ParsedFbxUvLayer {
                                    name: layer_name,
                                    uvs,
                                    uv_idx,
                                    mapping,
                                });
                            }
                        } else if child.name == "LayerElementNormal" && normals.is_empty() {
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            norm_mapping = FbxElemMap::parse(s);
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
                        } else if child.name == "LayerElementColor" {
                            let mut layer_name = String::new();
                            let mut colors = Vec::new();
                            let mut col_idx = Vec::new();
                            let mut mapping = FbxElemMap::ByPolygonVertex;
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "Name" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            layer_name = s.trim().to_string();
                                        }
                                    }
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            mapping = FbxElemMap::parse(s);
                                        }
                                    }
                                    "Colors" => {
                                        if let Some(FbxProp::F64Arr(arr)) = sub.props.first() {
                                            if arr.len() % 4 == 0 {
                                                colors = arr
                                                    .chunks_exact(4)
                                                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                                                    .collect();
                                            } else if arr.len() % 3 == 0 {
                                                colors = arr
                                                    .chunks_exact(3)
                                                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, 1.0])
                                                    .collect();
                                            }
                                        }
                                    }
                                    "ColorsIndex" | "ColorIndex" => {
                                        if let Some(p0) = sub.props.first() {
                                            if let Some(arr) = prop_ints_i32(p0) {
                                                col_idx = arr;
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if !colors.is_empty() {
                                if layer_name.is_empty() {
                                    layer_name = if color_layers.is_empty() {
                                        "Col".to_string()
                                    } else {
                                        format!("Col.{}", color_layers.len())
                                    };
                                }
                                color_layers.push(ParsedFbxColorLayer {
                                    name: layer_name,
                                    colors,
                                    col_idx,
                                    mapping,
                                });
                            }
                        } else if child.name == "LayerElementTangent" && tangent_layer.is_none() {
                            let mut tangents = Vec::new();
                            let mut idx = Vec::new();
                            let mut mapping = FbxElemMap::ByPolygonVertex;
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            mapping = FbxElemMap::parse(s);
                                        }
                                    }
                                    "Tangents" => {
                                        if let Some(FbxProp::F64Arr(arr)) = sub.props.first() {
                                            if arr.len() % 4 == 0 && !arr.is_empty() {
                                                tangents = arr
                                                    .chunks_exact(4)
                                                    .map(|c| [c[0], c[1], c[2], c[3]])
                                                    .collect();
                                            } else {
                                                tangents = arr
                                                    .chunks_exact(3)
                                                    .map(|c| [c[0], c[1], c[2], 1.0])
                                                    .collect();
                                            }
                                        }
                                    }
                                    "TangentsIndex" => {
                                        if let Some(p0) = sub.props.first() {
                                            if let Some(arr) = prop_ints_i32(p0) {
                                                idx = arr;
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if !tangents.is_empty() {
                                tangent_layer = Some(ParsedFbxTangentLayer { tangents, idx, mapping });
                            }
                        } else if child.name == "LayerElementMaterial" {
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            mat_mapping = FbxElemMap::parse(s);
                                        }
                                    }
                                    "Materials" => {
                                        if let Some(p0) = sub.props.first() {
                                            if let Some(arr) = prop_ints_i32(p0) {
                                                mat_indices = arr;
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    if !verts.is_empty() && !poly_idx.is_empty() {
                        geoms.push(ParsedFbxGeom {
                            id,
                            name: geom_name,
                            verts,
                            poly_idx,
                            uv_layers,
                            normals,
                            norm_idx,
                            norm_mapping,
                            color_layers,
                            tangent_layer,
                            mat_indices,
                            mat_mapping,
                        });
                    }
                } else if obj.name == "Model" {
                    let id = obj.props.first().and_then(|p| match p {
                        FbxProp::I64(id) => Some(*id),
                        FbxProp::I32(id) => Some(*id as i64),
                        _ => None,
                    }).unwrap_or(0);
                    let raw_name = fbx_prop_str(obj.props.get(1)).unwrap_or_default();
                    let subtype = fbx_prop_str(obj.props.get(2)).unwrap_or_default();
                    let mut m = ParsedFbxModel::new(id, fbx_display_name(&raw_name), subtype);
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
                                if let Some(FbxProp::Str(s)) = p70.props.first() {
                                    m.apply_prop(s.as_str(), [x, y, z]);
                                }
                            }
                        }
                    }
                    models.push(m);
                } else if obj.name == "Material" {
                    let id = obj.props.first().and_then(prop_id).unwrap_or(0);
                    let raw_name = fbx_prop_str(obj.props.get(1)).unwrap_or_default();
                    let mut mat = ParsedFbxMaterial {
                        name: fbx_display_name(&raw_name),
                        ..Default::default()
                    };
                    for sub in &obj.children {
                        if sub.name == "Properties70" {
                            for p70 in &sub.children {
                                if p70.name != "P" {
                                    continue;
                                }
                                match fbx_prop_str(p70.props.first()).as_deref() {
                                    Some("DiffuseColor") | Some("Diffuse") if p70.props.len() >= 7 => {
                                        if let (Some(r), Some(g), Some(b)) = (
                                            prop_f64(&p70.props[4]),
                                            prop_f64(&p70.props[5]),
                                            prop_f64(&p70.props[6]),
                                        ) {
                                            mat.diffuse = [r as f32, g as f32, b as f32, 1.0];
                                        }
                                    }
                                    Some("EmissiveColor") | Some("Emissive") if p70.props.len() >= 7 => {
                                        if let (Some(r), Some(g), Some(b)) = (
                                            prop_f64(&p70.props[4]),
                                            prop_f64(&p70.props[5]),
                                            prop_f64(&p70.props[6]),
                                        ) {
                                            mat.emissive = [r as f32, g as f32, b as f32];
                                        }
                                    }
                                    Some("Roughness") if p70.props.len() >= 5 => {
                                        if let Some(v) = prop_f64(&p70.props[4]) {
                                            mat.roughness = (v as f32).clamp(0.0, 1.0);
                                        }
                                    }
                                    Some("Shininess") | Some("ShininessExponent") if p70.props.len() >= 5 => {
                                        if let Some(v) = prop_f64(&p70.props[4]) {
                                            mat.roughness = (1.0 - ((v as f32).max(0.0).sqrt() / 10.0)).clamp(0.04, 1.0);
                                        }
                                    }
                                    Some("Metallic") | Some("ReflectionFactor") if p70.props.len() >= 5 => {
                                        if let Some(v) = prop_f64(&p70.props[4]) {
                                            mat.metallic = (v as f32).clamp(0.0, 1.0);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    materials_by_id.insert(id, mat);
                } else if obj.name == "AnimationStack" {
                    if let Some(id) = obj.props.first().and_then(prop_id) {
                        let nm = fbx_prop_str(obj.props.get(1))
                            .map(|r| fbx_display_name(&r))
                            .unwrap_or_default();
                        anim_stacks.push((id, nm));
                    }
                } else if obj.name == "AnimationLayer" {
                    if let Some(id) = obj.props.first().and_then(prop_id) {
                        anim_layers.insert(id);
                    }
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
                            Some("UnitScaleFactor") => {
                                if let Some(v) = val.filter(|v| v.is_finite() && *v > 0.0) {
                                    unit_scale_factor = Some(v);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        } else if root.name == "Takes" {
            for sub in &root.children {
                if sub.name == "Current" {
                    if let Some(s) = fbx_prop_str(sub.props.first()).filter(|s| !s.is_empty()) {
                        takes_current = Some(s);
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

    let model_by_id: HashMap<i64, &ParsedFbxModel> = models.iter().map(|m| (m.id, m)).collect();
    let mut model_parent: HashMap<i64, i64> = HashMap::new();
    let mut geom_to_model: HashMap<i64, i64> = HashMap::new();
    let mut model_mats: HashMap<i64, Vec<ParsedFbxMaterial>> = HashMap::new();
    for c in conns.iter().filter(|c| c.kind == "OO") {
        if model_by_id.contains_key(&c.child) && model_by_id.contains_key(&c.parent) {
            model_parent.entry(c.child).or_insert(c.parent);
        } else if model_by_id.contains_key(&c.parent) {
            if let Some(mat) = materials_by_id.get(&c.child) {
                model_mats.entry(c.parent).or_default().push(mat.clone());
            } else {
                geom_to_model.entry(c.child).or_insert(c.parent);
            }
        }
    }
    let geoms: Vec<(ParsedFbxGeom, [f64; 16], Vec<ParsedFbxMaterial>)> = geoms
        .into_iter()
        .map(|g| {
            let mid_opt = geom_to_model.get(&g.id).copied();
            let mat4 = if let Some(mid) = mid_opt {
                let world = resolve_model_world_matrix(mid, &model_by_id, &model_parent);
                let gm = model_by_id
                    .get(&mid)
                    .map(|m| m.geometric_matrix())
                    .unwrap_or_else(fbx_m4_identity);
                fbx_m4_mul(&world, &gm)
            } else {
                fbx_m4_identity()
            };
            let mats = mid_opt
                .and_then(|mid| model_mats.get(&mid).cloned())
                .unwrap_or_default();
            (g, mat4, mats)
        })
        .collect();
    let geom_index_by_id: HashMap<i64, usize> = geoms
        .iter()
        .enumerate()
        .map(|(i, (g, _, _))| (g.id, i))
        .collect();
    let unit_scale = unit_scale_factor.map(|u| u / 100.0).unwrap_or(1.0);
    let axis = match (ax_coord, ax_front, ax_up) {
        (Some(c), Some(f), Some(u)) => FbxAxisDecl::new(c, ax_cs, f, ax_fs, u, ax_us),
        _ => None,
    };
    let (bones, clusters_by_geom, curves) = resolve_fbx_rig(
        &models,
        &deformers,
        &clusters_raw,
        &bind_matrices,
        &curve_data,
        &anim_stacks,
        &anim_layers,
        takes_current.as_deref(),
        &conns,
        &geom_index_by_id,
        axis,
        unit_scale,
    );
    Ok(ParsedFbxScene {
        geoms,
        bones,
        clusters_by_geom,
        curves,
        axis,
        unit_scale,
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

fn ascii_prop_f64(block: &str, name: &str) -> Option<f64> {
    let needle = format!("\"{name}\"");
    for line in block.lines() {
        if line.contains(&needle) {
            for tok in line
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .rev()
            {
                if let Ok(v) = tok.trim_matches('"').parse::<f64>() {
                    if v.is_finite() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

fn ascii_prop_str(block: &str, name: &str) -> Option<String> {
    let needle = format!("\"{name}\"");
    for line in block.lines() {
        if line.contains(&needle) {
            if let Some(last) = ascii_header_quoted(line).into_iter().last() {
                if !last.is_empty() && last != name {
                    return Some(last);
                }
            }
        }
    }
    None
}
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
    let mut raw_geoms: Vec<ParsedFbxGeom> = Vec::new();
    let mut models: Vec<ParsedFbxModel> = Vec::new();
    let mut model_id_by_name: HashMap<String, i64> = HashMap::new();
    let mut next_synthetic_id = -1000i64;
    for (header, body) in ascii_scan_blocks(text, "Model:") {
        let Some(name) = header.split("::").nth(1).and_then(|s| s.split('"').next()) else {
            continue;
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let subtype = ascii_header_quoted(&header).last().cloned().unwrap_or_default();
        let id = ascii_header_id(&header, "Model:").unwrap_or_else(|| {
            next_synthetic_id -= 1;
            next_synthetic_id
        });
        let mut m = ParsedFbxModel::new(id, name.clone(), subtype);
        for prop_name in [
            "Lcl Translation",
            "Lcl Rotation",
            "Lcl Scaling",
            "PreRotation",
            "PostRotation",
            "RotationOffset",
            "RotationPivot",
            "ScalingOffset",
            "ScalingPivot",
            "GeometricTranslation",
            "GeometricRotation",
            "GeometricScaling",
        ] {
            if let Some(v) = parse_ascii_lcl(body, prop_name) {
                m.apply_prop(prop_name, v);
            }
        }
        model_id_by_name.entry(name).or_insert(id);
        models.push(m);
    }

    let mut materials_by_id: HashMap<i64, ParsedFbxMaterial> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "Material:") {
        let Some(id) = ascii_header_id(&header, "Material:") else { continue };
        let mname = ascii_header_quoted(&header)
            .first()
            .map(|q| q.split("::").nth(1).unwrap_or(q.as_str()).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Material_{id}"));
        let mut mat = ParsedFbxMaterial {
            name: mname,
            ..Default::default()
        };
        if let Some(c) = parse_ascii_lcl(body, "DiffuseColor").or_else(|| parse_ascii_lcl(body, "Diffuse")) {
            mat.diffuse = [c[0] as f32, c[1] as f32, c[2] as f32, 1.0];
        }
        if let Some(e) = parse_ascii_lcl(body, "EmissiveColor").or_else(|| parse_ascii_lcl(body, "Emissive")) {
            mat.emissive = [e[0] as f32, e[1] as f32, e[2] as f32];
        }
        if let Some(r) = ascii_prop_f64(body, "Roughness") {
            mat.roughness = (r as f32).clamp(0.0, 1.0);
        } else if let Some(sh) = ascii_prop_f64(body, "Shininess").or_else(|| ascii_prop_f64(body, "ShininessExponent")) {
            mat.roughness = (1.0 - ((sh as f32).max(0.0).sqrt() / 10.0)).clamp(0.04, 1.0);
        }
        if let Some(mt) = ascii_prop_f64(body, "Metallic").or_else(|| ascii_prop_f64(body, "ReflectionFactor")) {
            mat.metallic = (mt as f32).clamp(0.0, 1.0);
        }
        materials_by_id.insert(id, mat);
    }

    for (header, body) in ascii_scan_blocks(text, "Geometry:") {
        if !header.contains("\"Mesh\"") {
            continue;
        }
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

        let mut uv_layers: Vec<ParsedFbxUvLayer> = Vec::new();
        for (_uh, uv_blk) in ascii_scan_blocks(body, "LayerElementUV:") {
            let mapping = ascii_prop_str(uv_blk, "MappingInformationType")
                .map(|s| FbxElemMap::parse(&s))
                .unwrap_or_else(|| {
                    if uv_blk.contains("\"ByVertice\"") || uv_blk.contains("\"ByVertex\"") {
                        FbxElemMap::ByVertex
                    } else if uv_blk.contains("\"ByPolygon\"") {
                        FbxElemMap::ByPolygon
                    } else if uv_blk.contains("\"AllSame\"") {
                        FbxElemMap::AllSame
                    } else {
                        FbxElemMap::ByPolygonVertex
                    }
                });
            let mut layer_name = uv_blk
                .lines()
                .find_map(|l| l.trim().strip_prefix("Name:").map(|r| r.trim().trim_matches('"').to_string()))
                .unwrap_or_default();
            let uvs: Vec<[f32; 2]> = find_block_payload(uv_blk, "UV:")
                .map(|u_pay| {
                    parse_ascii_numbers::<f64>(u_pay)
                        .chunks_exact(2)
                        .map(|c| [c[0] as f32, c[1] as f32])
                        .collect()
                })
                .unwrap_or_default();
            let uv_idx: Vec<i32> = find_block_payload(uv_blk, "UVIndex:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            if !uvs.is_empty() {
                if layer_name.is_empty() {
                    layer_name = if uv_layers.is_empty() {
                        "UVMap".to_string()
                    } else {
                        format!("UVMap.{}", uv_layers.len())
                    };
                }
                uv_layers.push(ParsedFbxUvLayer {
                    name: layer_name,
                    uvs,
                    uv_idx,
                    mapping,
                });
            }
        }

        let mut normals: Vec<Vec3> = Vec::new();
        let mut norm_idx: Vec<i32> = Vec::new();
        let mut norm_mapping = FbxElemMap::ByPolygonVertex;
        if let Some((_, n_blk)) = ascii_scan_blocks(body, "LayerElementNormal:").into_iter().next() {
            norm_mapping = if n_blk.contains("\"ByVertice\"") || n_blk.contains("\"ByVertex\"") {
                FbxElemMap::ByVertex
            } else if n_blk.contains("\"ByPolygon\"") {
                FbxElemMap::ByPolygon
            } else if n_blk.contains("\"AllSame\"") {
                FbxElemMap::AllSame
            } else {
                FbxElemMap::ByPolygonVertex
            };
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

        let mut color_layers: Vec<ParsedFbxColorLayer> = Vec::new();
        for (_, c_blk) in ascii_scan_blocks(body, "LayerElementColor:") {
            let mapping = if c_blk.contains("\"ByVertice\"") || c_blk.contains("\"ByVertex\"") {
                FbxElemMap::ByVertex
            } else if c_blk.contains("\"ByPolygon\"") {
                FbxElemMap::ByPolygon
            } else if c_blk.contains("\"AllSame\"") {
                FbxElemMap::AllSame
            } else {
                FbxElemMap::ByPolygonVertex
            };
            let mut layer_name = c_blk
                .lines()
                .find_map(|l| l.trim().strip_prefix("Name:").map(|r| r.trim().trim_matches('"').to_string()))
                .unwrap_or_default();
            let colors: Vec<[f32; 4]> = find_block_payload(c_blk, "Colors:")
                .map(|pay| {
                    let nums = parse_ascii_numbers::<f64>(pay);
                    if nums.len() % 4 == 0 {
                        nums.chunks_exact(4)
                            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                            .collect()
                    } else {
                        nums.chunks_exact(3)
                            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, 1.0])
                            .collect()
                    }
                })
                .unwrap_or_default();
            let col_idx: Vec<i32> = find_block_payload(c_blk, "ColorsIndex:")
                .or_else(|| find_block_payload(c_blk, "ColorIndex:"))
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            if !colors.is_empty() {
                if layer_name.is_empty() {
                    layer_name = if color_layers.is_empty() {
                        "Col".to_string()
                    } else {
                        format!("Col.{}", color_layers.len())
                    };
                }
                color_layers.push(ParsedFbxColorLayer {
                    name: layer_name,
                    colors,
                    col_idx,
                    mapping,
                });
            }
        }

        let mut tangent_layer: Option<ParsedFbxTangentLayer> = None;
        if let Some((_, t_blk)) = ascii_scan_blocks(body, "LayerElementTangent:").into_iter().next() {
            let mapping = if t_blk.contains("\"ByVertice\"") || t_blk.contains("\"ByVertex\"") {
                FbxElemMap::ByVertex
            } else if t_blk.contains("\"AllSame\"") {
                FbxElemMap::AllSame
            } else {
                FbxElemMap::ByPolygonVertex
            };
            let tangents: Vec<[f64; 4]> = find_block_payload(t_blk, "Tangents:")
                .map(|pay| {
                    let nums = parse_ascii_numbers::<f64>(pay);
                    if nums.len() % 4 == 0 && !nums.is_empty() {
                        nums.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
                    } else {
                        nums.chunks_exact(3).map(|c| [c[0], c[1], c[2], 1.0]).collect()
                    }
                })
                .unwrap_or_default();
            let idx: Vec<i32> = find_block_payload(t_blk, "TangentsIndex:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            if !tangents.is_empty() {
                tangent_layer = Some(ParsedFbxTangentLayer { tangents, idx, mapping });
            }
        }

        let mut mat_indices = Vec::new();
        let mut mat_mapping = FbxElemMap::ByPolygon;
        if let Some((_, m_blk)) = ascii_scan_blocks(body, "LayerElementMaterial:").into_iter().next() {
            if m_blk.contains("\"AllSame\"") {
                mat_mapping = FbxElemMap::AllSame;
            }
            if let Some(mp) = find_block_payload(m_blk, "Materials:") {
                mat_indices = parse_ascii_numbers(mp);
            }
        }

        if !verts.is_empty() && !poly_idx.is_empty() {
            let geom_name = header
                .split("::")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let geom_id = ascii_header_id(&header, "Geometry:").unwrap_or(0);
            raw_geoms.push(ParsedFbxGeom {
                id: geom_id,
                name: geom_name,
                verts,
                poly_idx,
                uv_layers,
                normals,
                norm_idx,
                norm_mapping,
                color_layers,
                tangent_layer,
                mat_indices,
                mat_mapping,
            });
        }
    }
    // --- Rig side-channel (GEO-03): deformers, bind pose, stacks, curves, conns ---
    let mut anim_stacks: Vec<(i64, String)> = Vec::new();
    for (header, _body) in ascii_scan_blocks(text, "AnimationStack:") {
        if let Some(id) = ascii_header_id(&header, "AnimationStack:") {
            let sname = ascii_header_quoted(&header)
                .first()
                .map(|q| q.split("::").nth(1).unwrap_or(q.as_str()).trim().to_string())
                .unwrap_or_default();
            anim_stacks.push((id, sname));
        }
    }
    let mut anim_layers: HashSet<i64> = HashSet::new();
    for (header, _body) in ascii_scan_blocks(text, "AnimationLayer:") {
        if let Some(id) = ascii_header_id(&header, "AnimationLayer:") {
            anim_layers.insert(id);
        }
    }
    let takes_current = ascii_scan_blocks(text, "Takes:")
        .into_iter()
        .next()
        .and_then(|(_h, body)| {
            body.lines().find_map(|l| {
                let t = l.trim();
                t.strip_prefix("Current:")
                    .and_then(|r| ascii_header_quoted(r).into_iter().next())
                    .filter(|s| !s.is_empty())
            })
        });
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
    let model_by_id: HashMap<i64, &ParsedFbxModel> = models.iter().map(|m| (m.id, m)).collect();
    let mut model_parent: HashMap<i64, i64> = HashMap::new();
    let mut geom_to_model: HashMap<i64, i64> = HashMap::new();
    let mut model_mats: HashMap<i64, Vec<ParsedFbxMaterial>> = HashMap::new();
    for c in conns.iter().filter(|c| c.kind == "OO") {
        if model_by_id.contains_key(&c.child) && model_by_id.contains_key(&c.parent) {
            model_parent.entry(c.child).or_insert(c.parent);
        } else if model_by_id.contains_key(&c.parent) {
            if let Some(mat) = materials_by_id.get(&c.child) {
                model_mats.entry(c.parent).or_default().push(mat.clone());
            } else {
                geom_to_model.entry(c.child).or_insert(c.parent);
            }
        }
    }
    let out: Vec<(ParsedFbxGeom, [f64; 16], Vec<ParsedFbxMaterial>)> = raw_geoms
        .into_iter()
        .map(|g| {
            let mid_opt = geom_to_model
                .get(&g.id)
                .copied()
                .or_else(|| model_id_by_name.get(&g.name).copied());
            let mat4 = if let Some(mid) = mid_opt {
                let world = resolve_model_world_matrix(mid, &model_by_id, &model_parent);
                let gm = model_by_id
                    .get(&mid)
                    .map(|m| m.geometric_matrix())
                    .unwrap_or_else(fbx_m4_identity);
                fbx_m4_mul(&world, &gm)
            } else {
                fbx_m4_identity()
            };
            let mats = mid_opt
                .and_then(|mid| model_mats.get(&mid).cloned())
                .unwrap_or_default();
            (g, mat4, mats)
        })
        .collect();
    let geom_index_by_id: HashMap<i64, usize> = out
        .iter()
        .enumerate()
        .map(|(i, (g, _, _))| (g.id, i))
        .collect();
    let gs_block = ascii_scan_blocks(text, "GlobalSettings:");
    // Audit F1 + F25: declared axis system & UnitScaleFactor from GlobalSettings.
    let axis = gs_block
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
    let unit_scale = gs_block
        .first()
        .and_then(|(_h, body)| ascii_prop_f64(body, "UnitScaleFactor"))
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|u| u / 100.0)
        .unwrap_or(1.0);
    let (bones, clusters_by_geom, curves) = resolve_fbx_rig(
        &models,
        &deformers,
        &clusters_raw,
        &bind_matrices,
        &curve_data,
        &anim_stacks,
        &anim_layers,
        takes_current.as_deref(),
        &conns,
        &geom_index_by_id,
        axis,
        unit_scale,
    );
    Ok(ParsedFbxScene {
        geoms: out,
        bones,
        clusters_by_geom,
        curves,
        axis,
        unit_scale,
    })
}

/// Writes an ASCII FBX 7.4 scene in meters (`Unit::Meter`).
pub fn write_fbx_ascii_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    write_fbx_ascii_bytes_with_unit(mesh, Unit::Meter)
}

/// Writes an ASCII FBX 7.4 scene (single Mesh geometry + identity Model)
/// readable by this crate's ASCII importer and standard FBX parsers.
/// Emits declared `UnitScaleFactor`, `ByPolygonVertex` split/corner normals,
/// all named UV layers, vertex colors, and PBR material slots.
pub fn write_fbx_ascii_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] FBX export: empty mesh".into());
    }
    let has_vnorm =
        mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty();
    let any_mat = !mesh.materials.is_empty() || mesh.faces.iter().any(|f| f.mat_id > 0);
    let unit_scale_factor = unit.meters_per_unit() * 100.0;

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
    s.push_str(&format!(
        "        P: \"UnitScaleFactor\", \"double\", \"Number\", \"\", {}\n",
        fmt(unit_scale_factor)
    ));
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
    // Audit F6: always emit ByPolygonVertex normals so split corner normals roundtrip.
    s.push_str("        LayerElementNormal: 0 {\n");
    s.push_str("            Version: 101\n            Name: \"\"\n");
    s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
    s.push_str("            ReferenceInformationType: \"Direct\"\n");
    let mut norm_nums: Vec<String> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn_ = mesh.face_normal(fi);
        let fn_unit = if fn_.len_sq() > 1e-18 { fn_.normalized() } else { Vec3::Z };
        for (k, &vi) in f.verts.iter().enumerate() {
            let n = if f.corner_normals.len() == f.verts.len() {
                let cn = f.corner_normals[k];
                if cn.len_sq() > 1e-18 { cn.normalized() } else { fn_unit }
            } else if has_vnorm {
                let vn = mesh.vertex_normals[vi];
                if vn.len_sq() > 1e-18 { vn.normalized() } else { fn_unit }
            } else {
                fn_unit
            };
            norm_nums.push(fmt(n.x));
            norm_nums.push(fmt(n.y));
            norm_nums.push(fmt(n.z));
        }
    }
    s.push_str(&format!(
        "            Normals: *{} {{ a: {} }}\n",
        norm_nums.len(),
        norm_nums.join(",")
    ));
    s.push_str("        }\n");

    // Audit F20: collect named UV layers (active first) or fallback primary Face::uvs.
    let mut uv_sets: Vec<(String, Vec<&[[f32; 2]]>)> = Vec::new();
    if !mesh.uv_layers.is_empty() {
        let mut names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
        if let Some(act) = &mesh.active_uv_layer {
            if let Some(pos) = names.iter().position(|n| n == act) {
                let active_nm = names.remove(pos);
                names.insert(0, active_nm);
            }
        }
        for nm in names {
            if let Some(per_face) = mesh.uv_layers.get(&nm) {
                if per_face.len() == mesh.faces.len()
                    && per_face.iter().zip(&mesh.faces).all(|(u, f)| u.len() == f.verts.len())
                {
                    let refs: Vec<&[[f32; 2]]> = per_face.iter().map(|v| v.as_slice()).collect();
                    uv_sets.push((nm, refs));
                }
            }
        }
    }
    if uv_sets.is_empty() && mesh.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len()) {
        let nm = mesh.active_uv_layer.clone().unwrap_or_else(|| "UVMap".to_string());
        let refs: Vec<&[[f32; 2]]> = mesh.faces.iter().map(|f| f.uvs.as_slice()).collect();
        uv_sets.push((nm, refs));
    }
    for (li, (lname, per_face)) in uv_sets.iter().enumerate() {
        s.push_str(&format!("        LayerElementUV: {li} {{\n"));
        s.push_str(&format!("            Version: 101\n            Name: \"{lname}\"\n"));
        s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        let mut uv_nums: Vec<String> = Vec::new();
        let mut uv_idx: Vec<String> = Vec::new();
        for fuvs in per_face {
            for uv in *fuvs {
                uv_idx.push((uv_nums.len() / 2).to_string());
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

    // Audit F22: export color layers or primary Face::colors.
    let mut color_sets: Vec<(String, Vec<&[[f32; 4]]>)> = Vec::new();
    if !mesh.color_layers.is_empty() {
        for (nm, per_face) in &mesh.color_layers {
            if per_face.len() == mesh.faces.len()
                && per_face.iter().zip(&mesh.faces).all(|(c, f)| c.len() == f.verts.len())
            {
                let refs: Vec<&[[f32; 4]]> = per_face.iter().map(|v| v.as_slice()).collect();
                color_sets.push((nm.clone(), refs));
            }
        }
    }
    if color_sets.is_empty() && mesh.faces.iter().all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len()) {
        let nm = mesh.active_color_layer.clone().unwrap_or_else(|| "Col".to_string());
        let refs: Vec<&[[f32; 4]]> = mesh.faces.iter().map(|f| f.colors.as_slice()).collect();
        color_sets.push((nm, refs));
    }
    for (ci, (cname, per_face)) in color_sets.iter().enumerate() {
        s.push_str(&format!("        LayerElementColor: {ci} {{\n"));
        s.push_str(&format!("            Version: 101\n            Name: \"{cname}\"\n"));
        s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        let mut col_nums: Vec<String> = Vec::new();
        let mut col_idx: Vec<String> = Vec::new();
        for fcols in per_face {
            for c in *fcols {
                col_idx.push((col_nums.len() / 4).to_string());
                col_nums.push(fmt(c[0] as f64));
                col_nums.push(fmt(c[1] as f64));
                col_nums.push(fmt(c[2] as f64));
                col_nums.push(fmt(c[3] as f64));
            }
        }
        s.push_str(&format!(
            "            Colors: *{} {{ a: {} }}\n",
            col_nums.len(),
            col_nums.join(",")
        ));
        s.push_str(&format!(
            "            ColorIndex: *{} {{ a: {} }}\n",
            col_idx.len(),
            col_idx.join(",")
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
        for mid in 0..mesh.materials.len() {
            used_mats.push(mid as u16);
        }
        for f in &mesh.faces {
            if !used_mats.contains(&f.mat_id) {
                used_mats.push(f.mat_id);
            }
        }
        for &mid in &used_mats {
            let mat_opt = mesh.materials.get(mid as usize);
            let raw_name = mat_opt
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Material_{mid}"));
            let safe: String = raw_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                .collect();
            let node_id = 3900300i64 + mid as i64;
            let (col, em, met, rgh) = mat_opt
                .map(|m| (m.color, m.emissive, m.metallic, m.roughness))
                .unwrap_or(([0.78, 0.80, 0.84, 1.0], [0.0, 0.0, 0.0], 0.0, 0.55));
            s.push_str(&format!(
                "    Material: {node_id}, \"Material::{safe}\", \"\" {{\n        Version: 102\n        Properties70:  {{\n            P: \"DiffuseColor\", \"Color\", \"\", \"A\", {}, {}, {}\n            P: \"EmissiveColor\", \"Color\", \"\", \"A\", {}, {}, {}\n            P: \"Metallic\", \"double\", \"Number\", \"\", {}\n            P: \"Roughness\", \"double\", \"Number\", \"\", {}\n        }}\n    }}\n",
                col[0], col[1], col[2], em[0], em[1], em[2], met, rgh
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

fn bin_fbx_node<F: FnOnce(&mut Vec<u8>)>(
    buf: &mut Vec<u8>,
    name: &str,
    props: &[(u8, Vec<u8>)],
    children: Option<F>,
) {
    let header_pos = buf.len();
    buf.extend_from_slice(&[0u8; 13]);
    buf[header_pos + 12] = name.len() as u8;
    buf.extend_from_slice(name.as_bytes());
    let prop_start = buf.len();
    for (ty, payload) in props {
        buf.push(*ty);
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

fn fbx_p_i32(v: i32) -> (u8, Vec<u8>) {
    (b'I', v.to_le_bytes().to_vec())
}
fn fbx_p_i64(v: i64) -> (u8, Vec<u8>) {
    (b'L', v.to_le_bytes().to_vec())
}
fn fbx_p_f64(v: f64) -> (u8, Vec<u8>) {
    (b'D', v.to_le_bytes().to_vec())
}
fn fbx_p_bool(v: u8) -> (u8, Vec<u8>) {
    (b'C', vec![v])
}
fn fbx_p_str_raw(s: &[u8]) -> (u8, Vec<u8>) {
    let mut out = Vec::with_capacity(4 + s.len());
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s);
    (b'S', out)
}
fn fbx_p_str(s: &str) -> (u8, Vec<u8>) {
    fbx_p_str_raw(s.as_bytes())
}
fn fbx_p_bin_name(name: &str, class: &str) -> (u8, Vec<u8>) {
    let mut s = Vec::with_capacity(name.len() + 2 + class.len());
    s.extend_from_slice(name.as_bytes());
    s.extend_from_slice(&[0u8, 1u8]);
    s.extend_from_slice(class.as_bytes());
    fbx_p_str_raw(&s)
}
fn fbx_p_raw(r: &[u8]) -> (u8, Vec<u8>) {
    let mut out = Vec::with_capacity(4 + r.len());
    out.extend_from_slice(&(r.len() as u32).to_le_bytes());
    out.extend_from_slice(r);
    (b'R', out)
}
fn fbx_p_f64_arr(vals: &[f64]) -> (u8, Vec<u8>) {
    let raw_len = vals.len() * 8;
    let mut out = Vec::with_capacity(12 + raw_len);
    out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(raw_len as u32).to_le_bytes());
    for &v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    (b'd', out)
}
fn fbx_p_i32_arr(vals: &[i32]) -> (u8, Vec<u8>) {
    let raw_len = vals.len() * 4;
    let mut out = Vec::with_capacity(12 + raw_len);
    out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(raw_len as u32).to_le_bytes());
    for &v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    (b'i', out)
}
fn fbx_prop70_int(buf: &mut Vec<u8>, name: &str, v: i32) {
    let no_c: Option<fn(&mut Vec<u8>)> = None;
    bin_fbx_node(
        buf,
        "P",
        &[fbx_p_str(name), fbx_p_str("int"), fbx_p_str("Integer"), fbx_p_str(""), fbx_p_i32(v)],
        no_c,
    );
}
fn fbx_prop70_f64(buf: &mut Vec<u8>, name: &str, ptype: &str, label: &str, v: f64) {
    let no_c: Option<fn(&mut Vec<u8>)> = None;
    bin_fbx_node(
        buf,
        "P",
        &[fbx_p_str(name), fbx_p_str(ptype), fbx_p_str(label), fbx_p_str(""), fbx_p_f64(v)],
        no_c,
    );
}

/// Writes a Binary FBX 7.4 scene in meters (`Unit::Meter`).
pub fn write_fbx_binary_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    write_fbx_binary_bytes_with_unit(mesh, Unit::Meter)
}

/// Writes a Binary FBX 7.4 scene readable by Blender, Unreal, Unity, and Aetheria.
pub fn write_fbx_binary_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] FBX export: empty mesh".into());
    }
    let has_vnorm =
        mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty();
    let any_mat = !mesh.materials.is_empty() || mesh.faces.iter().any(|f| f.mat_id > 0);
    let unit_scale_factor = unit.meters_per_unit() * 100.0;
    let no_c: Option<fn(&mut Vec<u8>)> = None;

    let verts_f64: Vec<f64> = mesh.verts.iter().flat_map(|v| [v.x, v.y, v.z]).collect();
    let mut poly_i32: Vec<i32> = Vec::new();
    for f in &mesh.faces {
        let n = f.verts.len();
        for (i, &vi) in f.verts.iter().enumerate() {
            poly_i32.push(if i + 1 == n { -(vi as i32) - 1 } else { vi as i32 });
        }
    }

    let mut norm_f64: Vec<f64> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn_ = mesh.face_normal(fi);
        let fn_unit = if fn_.len_sq() > 1e-18 { fn_.normalized() } else { Vec3::Z };
        for (k, &vi) in f.verts.iter().enumerate() {
            let n = if f.corner_normals.len() == f.verts.len() {
                let cn = f.corner_normals[k];
                if cn.len_sq() > 1e-18 { cn.normalized() } else { fn_unit }
            } else if has_vnorm {
                let vn = mesh.vertex_normals[vi];
                if vn.len_sq() > 1e-18 { vn.normalized() } else { fn_unit }
            } else {
                fn_unit
            };
            norm_f64.extend_from_slice(&[n.x, n.y, n.z]);
        }
    }

    let mut uv_sets: Vec<(String, Vec<&[[f32; 2]]>)> = Vec::new();
    if !mesh.uv_layers.is_empty() {
        let mut names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
        if let Some(act) = &mesh.active_uv_layer {
            if let Some(pos) = names.iter().position(|n| n == act) {
                let active_nm = names.remove(pos);
                names.insert(0, active_nm);
            }
        }
        for nm in names {
            if let Some(per_face) = mesh.uv_layers.get(&nm) {
                if per_face.len() == mesh.faces.len()
                    && per_face.iter().zip(&mesh.faces).all(|(u, f)| u.len() == f.verts.len())
                {
                    let refs: Vec<&[[f32; 2]]> = per_face.iter().map(|v| v.as_slice()).collect();
                    uv_sets.push((nm, refs));
                }
            }
        }
    }
    if uv_sets.is_empty()
        && mesh.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len())
    {
        let nm = mesh.active_uv_layer.clone().unwrap_or_else(|| "UVMap".to_string());
        let refs: Vec<&[[f32; 2]]> = mesh.faces.iter().map(|f| f.uvs.as_slice()).collect();
        uv_sets.push((nm, refs));
    }

    let mut color_sets: Vec<(String, Vec<&[[f32; 4]]>)> = Vec::new();
    if !mesh.color_layers.is_empty() {
        for (nm, per_face) in &mesh.color_layers {
            if per_face.len() == mesh.faces.len()
                && per_face.iter().zip(&mesh.faces).all(|(c, f)| c.len() == f.verts.len())
            {
                let refs: Vec<&[[f32; 4]]> = per_face.iter().map(|v| v.as_slice()).collect();
                color_sets.push((nm.clone(), refs));
            }
        }
    }
    if color_sets.is_empty()
        && mesh.faces.iter().all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len())
    {
        let nm = mesh.active_color_layer.clone().unwrap_or_else(|| "Col".to_string());
        let refs: Vec<&[[f32; 4]]> = mesh.faces.iter().map(|f| f.colors.as_slice()).collect();
        color_sets.push((nm, refs));
    }

    let mut used_mats: Vec<u16> = Vec::new();
    if any_mat {
        for mid in 0..mesh.materials.len() {
            used_mats.push(mid as u16);
        }
        for f in &mesh.faces {
            if !used_mats.contains(&f.mat_id) {
                used_mats.push(f.mat_id);
            }
        }
    }

    let mut bin = Vec::with_capacity(4096 + verts_f64.len() * 8 + norm_f64.len() * 8);
    bin.extend_from_slice(FBX_BINARY_MAGIC);
    bin.extend_from_slice(&[0x1A, 0x00]);
    bin.extend_from_slice(&7400u32.to_le_bytes());

    bin_fbx_node(&mut bin, "FBXHeaderExtension", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "FBXHeaderVersion", &[fbx_p_i32(1003)], no_c);
        bin_fbx_node(b, "FBXVersion", &[fbx_p_i32(7400)], no_c);
        bin_fbx_node(b, "EncryptionType", &[fbx_p_i32(0)], no_c);
        bin_fbx_node(b, "Creator", &[fbx_p_str("Aetheria Geometry Kernel")], no_c);
    }));
    bin_fbx_node(&mut bin, "FileId", &[fbx_p_raw(&[0x41u8; 16])], no_c);
    bin_fbx_node(&mut bin, "CreationTime", &[fbx_p_str("1970-01-01 00:00:00:000")], no_c);
    bin_fbx_node(&mut bin, "Creator", &[fbx_p_str("Aetheria Geometry Kernel")], no_c);

    bin_fbx_node(&mut bin, "GlobalSettings", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Version", &[fbx_p_i32(1000)], no_c);
        bin_fbx_node(b, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
            fbx_prop70_int(pb, "UpAxis", 2);
            fbx_prop70_int(pb, "UpAxisSign", 1);
            fbx_prop70_int(pb, "FrontAxis", 1);
            fbx_prop70_int(pb, "FrontAxisSign", 1);
            fbx_prop70_int(pb, "CoordAxis", 0);
            fbx_prop70_int(pb, "CoordAxisSign", 1);
            fbx_prop70_int(pb, "OriginalUpAxis", 2);
            fbx_prop70_int(pb, "OriginalUpAxisSign", 1);
            fbx_prop70_f64(pb, "UnitScaleFactor", "double", "Number", unit_scale_factor);
            fbx_prop70_f64(pb, "OriginalUnitScaleFactor", "double", "Number", unit_scale_factor);
        }));
    }));

    bin_fbx_node(&mut bin, "Documents", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Count", &[fbx_p_i32(1)], no_c);
        bin_fbx_node(b, "Document", &[fbx_p_i64(3900000), fbx_p_bin_name("Scene", "Scene"), fbx_p_str("Scene")], Some(|db: &mut Vec<u8>| {
            bin_fbx_node(db, "RootNode", &[fbx_p_i64(0)], no_c);
        }));
    }));
    bin_fbx_node(&mut bin, "References", &[], Some(|_: &mut Vec<u8>| {}));

    let def_count = 3 + if used_mats.is_empty() { 0 } else { 1 };
    bin_fbx_node(&mut bin, "Definitions", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Version", &[fbx_p_i32(100)], no_c);
        bin_fbx_node(b, "Count", &[fbx_p_i32(def_count)], no_c);
        bin_fbx_node(b, "ObjectType", &[fbx_p_str("GlobalSettings")], Some(|ob: &mut Vec<u8>| {
            bin_fbx_node(ob, "Count", &[fbx_p_i32(1)], no_c);
        }));
        bin_fbx_node(b, "ObjectType", &[fbx_p_str("Geometry")], Some(|ob: &mut Vec<u8>| {
            bin_fbx_node(ob, "Count", &[fbx_p_i32(1)], no_c);
        }));
        bin_fbx_node(b, "ObjectType", &[fbx_p_str("Model")], Some(|ob: &mut Vec<u8>| {
            bin_fbx_node(ob, "Count", &[fbx_p_i32(1)], no_c);
        }));
        if !used_mats.is_empty() {
            bin_fbx_node(b, "ObjectType", &[fbx_p_str("Material")], Some(|ob: &mut Vec<u8>| {
                bin_fbx_node(ob, "Count", &[fbx_p_i32(used_mats.len() as i32)], no_c);
            }));
        }
    }));

    bin_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(
            b,
            "Geometry",
            &[fbx_p_i64(3900100), fbx_p_bin_name("Mesh", "Geometry"), fbx_p_str("Mesh")],
            Some(|gb: &mut Vec<u8>| {
                bin_fbx_node(gb, "GeometryVersion", &[fbx_p_i32(124)], no_c);
                bin_fbx_node(gb, "Vertices", &[fbx_p_f64_arr(&verts_f64)], no_c);
                bin_fbx_node(gb, "PolygonVertexIndex", &[fbx_p_i32_arr(&poly_i32)], no_c);

                bin_fbx_node(gb, "LayerElementNormal", &[fbx_p_i32(0)], Some(|nb: &mut Vec<u8>| {
                    bin_fbx_node(nb, "Version", &[fbx_p_i32(101)], no_c);
                    bin_fbx_node(nb, "Name", &[fbx_p_str("")], no_c);
                    bin_fbx_node(nb, "MappingInformationType", &[fbx_p_str("ByPolygonVertex")], no_c);
                    bin_fbx_node(nb, "ReferenceInformationType", &[fbx_p_str("Direct")], no_c);
                    bin_fbx_node(nb, "Normals", &[fbx_p_f64_arr(&norm_f64)], no_c);
                }));

                for (li, (lname, per_face)) in uv_sets.iter().enumerate() {
                    let mut uv_f64 = Vec::new();
                    let mut uv_idx = Vec::new();
                    for fuvs in per_face {
                        for uv in *fuvs {
                            uv_idx.push((uv_f64.len() / 2) as i32);
                            uv_f64.push(uv[0] as f64);
                            uv_f64.push(uv[1] as f64);
                        }
                    }
                    bin_fbx_node(gb, "LayerElementUV", &[fbx_p_i32(li as i32)], Some(|ub: &mut Vec<u8>| {
                        bin_fbx_node(ub, "Version", &[fbx_p_i32(101)], no_c);
                        bin_fbx_node(ub, "Name", &[fbx_p_str(lname)], no_c);
                        bin_fbx_node(ub, "MappingInformationType", &[fbx_p_str("ByPolygonVertex")], no_c);
                        bin_fbx_node(ub, "ReferenceInformationType", &[fbx_p_str("IndexToDirect")], no_c);
                        bin_fbx_node(ub, "UV", &[fbx_p_f64_arr(&uv_f64)], no_c);
                        bin_fbx_node(ub, "UVIndex", &[fbx_p_i32_arr(&uv_idx)], no_c);
                    }));
                }

                for (ci, (cname, per_face)) in color_sets.iter().enumerate() {
                    let mut col_f64 = Vec::new();
                    let mut col_idx = Vec::new();
                    for fcols in per_face {
                        for c in *fcols {
                            col_idx.push((col_f64.len() / 4) as i32);
                            col_f64.extend_from_slice(&[c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64]);
                        }
                    }
                    bin_fbx_node(gb, "LayerElementColor", &[fbx_p_i32(ci as i32)], Some(|cb: &mut Vec<u8>| {
                        bin_fbx_node(cb, "Version", &[fbx_p_i32(101)], no_c);
                        bin_fbx_node(cb, "Name", &[fbx_p_str(cname)], no_c);
                        bin_fbx_node(cb, "MappingInformationType", &[fbx_p_str("ByPolygonVertex")], no_c);
                        bin_fbx_node(cb, "ReferenceInformationType", &[fbx_p_str("IndexToDirect")], no_c);
                        bin_fbx_node(cb, "Colors", &[fbx_p_f64_arr(&col_f64)], no_c);
                        bin_fbx_node(cb, "ColorIndex", &[fbx_p_i32_arr(&col_idx)], no_c);
                    }));
                }

                if any_mat {
                    let mat_vals: Vec<i32> = mesh.faces.iter().map(|f| f.mat_id as i32).collect();
                    bin_fbx_node(gb, "LayerElementMaterial", &[fbx_p_i32(0)], Some(|mb: &mut Vec<u8>| {
                        bin_fbx_node(mb, "Version", &[fbx_p_i32(101)], no_c);
                        bin_fbx_node(mb, "Name", &[fbx_p_str("")], no_c);
                        bin_fbx_node(mb, "MappingInformationType", &[fbx_p_str("ByPolygon")], no_c);
                        bin_fbx_node(mb, "ReferenceInformationType", &[fbx_p_str("IndexToDirect")], no_c);
                        bin_fbx_node(mb, "Materials", &[fbx_p_i32_arr(&mat_vals)], no_c);
                    }));
                }

                let emit_smoothing = !mesh.sharp_faces.is_empty();
                if emit_smoothing {
                    let sm_vals: Vec<i32> = (0..mesh.faces.len())
                        .map(|fi| if mesh.is_face_sharp(fi) { 0 } else { 1 })
                        .collect();
                    bin_fbx_node(gb, "LayerElementSmoothing", &[fbx_p_i32(0)], Some(|sb: &mut Vec<u8>| {
                        bin_fbx_node(sb, "Version", &[fbx_p_i32(102)], no_c);
                        bin_fbx_node(sb, "Name", &[fbx_p_str("")], no_c);
                        bin_fbx_node(sb, "MappingInformationType", &[fbx_p_str("ByPolygon")], no_c);
                        bin_fbx_node(sb, "ReferenceInformationType", &[fbx_p_str("Direct")], no_c);
                        bin_fbx_node(sb, "Smoothing", &[fbx_p_i32_arr(&sm_vals)], no_c);
                    }));
                }

                bin_fbx_node(gb, "Layer", &[fbx_p_i32(0)], Some(|lb: &mut Vec<u8>| {
                    bin_fbx_node(lb, "Version", &[fbx_p_i32(100)], no_c);
                    bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                        bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementNormal")], no_c);
                        bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(0)], no_c);
                    }));
                    for li in 0..uv_sets.len() {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementUV")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(li as i32)], no_c);
                        }));
                    }
                    for ci in 0..color_sets.len() {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementColor")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(ci as i32)], no_c);
                        }));
                    }
                    if any_mat {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementMaterial")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(0)], no_c);
                        }));
                    }
                    if emit_smoothing {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementSmoothing")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(0)], no_c);
                        }));
                    }
                }));
            }),
        );

        bin_fbx_node(
            b,
            "Model",
            &[fbx_p_i64(3900200), fbx_p_bin_name("Mesh", "Model"), fbx_p_str("Mesh")],
            Some(|mb: &mut Vec<u8>| {
                bin_fbx_node(mb, "Version", &[fbx_p_i32(232)], no_c);
                bin_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                    for prop in ["Lcl Translation", "Lcl Rotation"] {
                        bin_fbx_node(pb, "P", &[
                            fbx_p_str(prop), fbx_p_str(prop), fbx_p_str(""), fbx_p_str("A"),
                            fbx_p_f64(0.0), fbx_p_f64(0.0), fbx_p_f64(0.0),
                        ], no_c);
                    }
                    bin_fbx_node(pb, "P", &[
                        fbx_p_str("Lcl Scaling"), fbx_p_str("Lcl Scaling"), fbx_p_str(""), fbx_p_str("A"),
                        fbx_p_f64(1.0), fbx_p_f64(1.0), fbx_p_f64(1.0),
                    ], no_c);
                }));
                bin_fbx_node(mb, "MultiLayer", &[fbx_p_i32(0)], no_c);
                bin_fbx_node(mb, "MultiTake", &[fbx_p_i32(0)], no_c);
                bin_fbx_node(mb, "Shading", &[fbx_p_bool(1)], no_c);
                bin_fbx_node(mb, "Culling", &[fbx_p_str("CullingOff")], no_c);
            }),
        );

        if any_mat {
            for &mid in &used_mats {
                let mat_opt = mesh.materials.get(mid as usize);
                let raw_name = mat_opt
                    .map(|m| m.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("Material_{mid}"));
                let safe: String = raw_name
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                    .collect();
                let node_id = 3900300i64 + mid as i64;
                let (col, em, met, rgh) = mat_opt
                    .map(|m| (m.color, m.emissive, m.metallic, m.roughness))
                    .unwrap_or(([0.78, 0.80, 0.84, 1.0], [0.0, 0.0, 0.0], 0.0, 0.55));
                bin_fbx_node(
                    b,
                    "Material",
                    &[fbx_p_i64(node_id), fbx_p_bin_name(&safe, "Material"), fbx_p_str("")],
                    Some(|mb: &mut Vec<u8>| {
                        bin_fbx_node(mb, "Version", &[fbx_p_i32(102)], no_c);
                        bin_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                            bin_fbx_node(pb, "P", &[
                                fbx_p_str("DiffuseColor"), fbx_p_str("Color"), fbx_p_str(""), fbx_p_str("A"),
                                fbx_p_f64(col[0] as f64), fbx_p_f64(col[1] as f64), fbx_p_f64(col[2] as f64),
                            ], no_c);
                            bin_fbx_node(pb, "P", &[
                                fbx_p_str("EmissiveColor"), fbx_p_str("Color"), fbx_p_str(""), fbx_p_str("A"),
                                fbx_p_f64(em[0] as f64), fbx_p_f64(em[1] as f64), fbx_p_f64(em[2] as f64),
                            ], no_c);
                            fbx_prop70_f64(pb, "Metallic", "double", "Number", met as f64);
                            fbx_prop70_f64(pb, "Roughness", "double", "Number", rgh as f64);
                        }));
                    }),
                );
            }
        }
    }));

    bin_fbx_node(&mut bin, "Connections", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "C", &[fbx_p_str("OO"), fbx_p_i64(3900100), fbx_p_i64(3900200)], no_c);
        bin_fbx_node(b, "C", &[fbx_p_str("OO"), fbx_p_i64(3900200), fbx_p_i64(0)], no_c);
        if any_mat {
            for &mid in &used_mats {
                bin_fbx_node(
                    b,
                    "C",
                    &[fbx_p_str("OO"), fbx_p_i64(3900300i64 + mid as i64), fbx_p_i64(3900200)],
                    no_c,
                );
            }
        }
    }));
    bin_fbx_node(&mut bin, "Takes", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Current", &[fbx_p_str("")], no_c);
    }));
    // Root null sentinel.
    bin.extend_from_slice(&[0u8; 13]);
    Ok(bin)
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
    geoms: Vec<(ParsedFbxGeom, [f64; 16], Vec<ParsedFbxMaterial>)>,
    max_faces: usize,
    axis: Option<FbxAxisDecl>,
    unit_scale: f64,
) -> Result<(PolyMesh, Vec<Vec<Option<usize>>>), String> {
    if geoms.is_empty() {
        return Err("FBX contained no mesh geometry".into());
    }
    let resolve_elem_idx = |mapping: FbxElemMap, idx_arr: &[i32], vi: usize, pvi: usize, face_idx: usize| -> usize {
        let raw_i = match mapping {
            FbxElemMap::ByVertex => vi,
            FbxElemMap::ByPolygon => face_idx,
            FbxElemMap::AllSame => 0,
            FbxElemMap::ByPolygonVertex => pvi,
        };
        if !idx_arr.is_empty() && !matches!(mapping, FbxElemMap::AllSame) {
            idx_arr.get(raw_i).copied().unwrap_or(-1).max(0) as usize
        } else {
            raw_i
        }
    };

    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    let mut tangent_acc: Vec<[f64; 4]> = Vec::new();
    let mut tangent_cnt: Vec<u32> = Vec::new();
    let mut vert_maps: Vec<Vec<Option<usize>>> = Vec::with_capacity(geoms.len());
    // Accumulate named UV & Color layers across all faces before assigning.
    let mut face_uv_maps: BTreeMap<String, Vec<Vec<[f32; 2]>>> = BTreeMap::new();
    let mut uv_layer_order: Vec<String> = Vec::new();
    let mut face_col_maps: BTreeMap<String, Vec<Vec<[f32; 4]>>> = BTreeMap::new();
    let mut col_layer_order: Vec<String> = Vec::new();

    for (geom, mat4, mats) in geoms {
        let mat_base = mesh.materials.len();
        for pm in mats {
            mesh.materials.push(Material {
                name: pm.name,
                color: pm.diffuse,
                metallic: pm.metallic,
                roughness: pm.roughness,
                emissive: pm.emissive,
                ..Material::default()
            });
        }
        let nmat3 = fbx_m4_normal_mat3(&mat4);
        let mut bb = Aabb::empty();
        let shifted: Vec<Vec3> = geom
            .verts
            .iter()
            .map(|&v| {
                let p = fbx_m4_transform_point(&mat4, v);
                // Audit F1 + F25: declared file axes -> engine Z-up, scaled to meters.
                let p = axis.map(|a| a.convert(p)).unwrap_or(p) * unit_scale;
                bb.include(p);
                p
            })
            .collect();
        let extent = bb.size().len();
        let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
            (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
        } else {
            1e5
        };
        let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(shifted.len());
        let mut vert_map: Vec<Option<usize>> = vec![None; shifted.len()];
        let mut cur_verts: SmallVec<[usize; 4]> = SmallVec::new();
        let mut cur_uvs: Vec<Vec<[f32; 2]>> = vec![Vec::new(); geom.uv_layers.len()];
        let mut cur_cols: Vec<Vec<[f32; 4]>> = vec![Vec::new(); geom.color_layers.len()];
        let mut cur_cns: Vec<Vec3> = Vec::new();
        let mut face_idx = 0usize;

        for uv_l in &geom.uv_layers {
            if !uv_layer_order.contains(&uv_l.name) {
                uv_layer_order.push(uv_l.name.clone());
                let prev_faces = mesh.faces.len();
                let mut rows = Vec::with_capacity(prev_faces);
                for f in &mesh.faces {
                    rows.push(vec![[0.0, 0.0]; f.verts.len()]);
                }
                face_uv_maps.insert(uv_l.name.clone(), rows);
            }
        }
        for col_l in &geom.color_layers {
            if !col_layer_order.contains(&col_l.name) {
                col_layer_order.push(col_l.name.clone());
                let prev_faces = mesh.faces.len();
                let mut rows = Vec::with_capacity(prev_faces);
                for f in &mesh.faces {
                    rows.push(vec![[1.0, 1.0, 1.0, 1.0]; f.verts.len()]);
                }
                face_col_maps.insert(col_l.name.clone(), rows);
            }
        }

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
            let corner_normal = if !geom.normals.is_empty() {
                let ni = resolve_elem_idx(geom.norm_mapping, &geom.norm_idx, vi, pvi, face_idx);
                geom.normals.get(ni).copied().map(|n| {
                    let q = fbx_m3_transform_dir(&nmat3, n);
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
            if let Some(tl) = &geom.tangent_layer {
                let ti = resolve_elem_idx(tl.mapping, &tl.idx, vi, pvi, face_idx);
                if let Some(&t_raw) = tl.tangents.get(ti) {
                    let tv = fbx_m3_transform_dir(&nmat3, Vec3::new(t_raw[0], t_raw[1], t_raw[2]));
                    let tv = axis.map(|a| a.convert(tv)).unwrap_or(tv);
                    let tv = if tv.len_sq() > 1e-18 { tv.normalized() } else { Vec3::X };
                    if tangent_acc.len() <= mapped {
                        tangent_acc.resize(mapped + 1, [0.0; 4]);
                        tangent_cnt.resize(mapped + 1, 0);
                    }
                    tangent_acc[mapped][0] += tv.x;
                    tangent_acc[mapped][1] += tv.y;
                    tangent_acc[mapped][2] += tv.z;
                    tangent_acc[mapped][3] += t_raw[3];
                    tangent_cnt[mapped] += 1;
                }
            }
            if cur_verts.last().copied() != Some(mapped) {
                cur_verts.push(mapped);
                for (li, uvl) in geom.uv_layers.iter().enumerate() {
                    let ui = resolve_elem_idx(uvl.mapping, &uvl.uv_idx, vi, pvi, face_idx);
                    if let Some(&uv) = uvl.uvs.get(ui) {
                        cur_uvs[li].push(uv);
                    }
                }
                for (ci, coll) in geom.color_layers.iter().enumerate() {
                    let ki = resolve_elem_idx(coll.mapping, &coll.col_idx, vi, pvi, face_idx);
                    if let Some(&col) = coll.colors.get(ki) {
                        cur_cols[ci].push(col);
                    }
                }
                if let Some(n) = corner_normal {
                    cur_cns.push(if n.len_sq() > 1e-18 { n.normalized() } else { n });
                }
            }
            if is_end {
                if cur_verts.len() >= 3 && cur_verts.first() == cur_verts.last() {
                    cur_verts.pop();
                    for uvec in &mut cur_uvs {
                        uvec.pop();
                    }
                    for cvec in &mut cur_cols {
                        cvec.pop();
                    }
                    cur_cns.pop();
                }
                if cur_verts.len() >= 3 {
                    if mesh.faces.len() >= max_faces {
                        return Err(format!("FBX exceeds max face budget ({max_faces})"));
                    }
                    let mut f = Face::new(std::mem::take(&mut cur_verts), mesh.alloc_lineage(), 0)
                        .with_tag("imported");
                    let ncorners = f.verts.len();
                    if let Some(first_uvs) = cur_uvs.first() {
                        if first_uvs.len() == ncorners {
                            f.uvs = first_uvs.clone();
                        }
                    }
                    for (name, rows) in &mut face_uv_maps {
                        let matched = geom
                            .uv_layers
                            .iter()
                            .enumerate()
                            .find(|(_, l)| &l.name == name)
                            .and_then(|(li, _)| (cur_uvs[li].len() == ncorners).then(|| cur_uvs[li].clone()));
                        rows.push(matched.unwrap_or_else(|| vec![[0.0, 0.0]; ncorners]));
                    }
                    if let Some(first_cols) = cur_cols.first() {
                        if first_cols.len() == ncorners {
                            f.colors = first_cols.clone();
                        }
                    }
                    for (name, rows) in &mut face_col_maps {
                        let matched = geom
                            .color_layers
                            .iter()
                            .enumerate()
                            .find(|(_, l)| &l.name == name)
                            .and_then(|(ci, _)| (cur_cols[ci].len() == ncorners).then(|| cur_cols[ci].clone()));
                        rows.push(matched.unwrap_or_else(|| vec![[1.0, 1.0, 1.0, 1.0]; ncorners]));
                    }
                    // Audit F6: per-corner split normals verbatim.
                    if cur_cns.len() == ncorners {
                        f.corner_normals = std::mem::take(&mut cur_cns);
                    }
                    let mat_slot = if geom.mat_mapping == FbxElemMap::AllSame {
                        geom.mat_indices.first().copied()
                    } else {
                        geom.mat_indices.get(face_idx).copied()
                    };
                    if let Some(mid) = mat_slot {
                        f.mat_id = (mat_base + mid.max(0) as usize) as u16;
                    } else if mat_base > 0 && mat_base < mesh.materials.len() {
                        f.mat_id = mat_base as u16;
                    }
                    mesh.faces.push(f);
                }
                cur_verts.clear();
                for uvec in &mut cur_uvs {
                    uvec.clear();
                }
                for cvec in &mut cur_cols {
                    cvec.clear();
                }
                cur_cns.clear();
                face_idx += 1;
            }
        }
        vert_maps.push(vert_map);
    }
    if let Some(first_uv) = uv_layer_order.first() {
        mesh.active_uv_layer = Some(first_uv.clone());
        mesh.uv_layers = face_uv_maps;
    }
    if let Some(first_col) = col_layer_order.first() {
        mesh.active_color_layer = Some(first_col.clone());
        mesh.color_layers = face_col_maps;
    }
    if normal_cnt.iter().any(|&c| c > 0) {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                let a = normal_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if tangent_cnt.iter().any(|&c| c > 0) {
        let mut quats = Vec::with_capacity(mesh.verts.len());
        for i in 0..mesh.verts.len() {
            let cnt = tangent_cnt.get(i).copied().unwrap_or(0);
            if cnt > 0 {
                let a = tangent_acc[i];
                let tv = Vec3::new(a[0], a[1], a[2]);
                let tv = if tv.len_sq() > 1e-18 { tv.normalized() } else { Vec3::X };
                let w = if (a[3] / cnt as f64) < 0.0 { -1.0 } else { 1.0 };
                quats.push([tv.x, tv.y, tv.z, w]);
            } else {
                quats.push([1.0, 0.0, 0.0, 1.0]);
            }
        }
        mesh.named_attributes.attributes.insert(
            "tangent".into(),
            NamedAttribute::new("tangent", AttributeDomain::Point, AttributeStorage::Quaternion(quats)),
        );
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
    Ok(build_fbx_mesh(scene.geoms, max_faces, scene.axis, scene.unit_scale)?.0)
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
        unit_scale,
    } = scene;
    let (mesh, vert_maps) = build_fbx_mesh(geoms, max_faces, axis, unit_scale)?;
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

    #[test]
    fn f6_f20_f22_f25_fbx_roundtrips_split_normals_multi_uv_colors_materials_and_units() {
        let mut m = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, true, 1).unwrap();
        m.materials.push(Material {
            name: "Gold".into(),
            color: [0.9, 0.7, 0.2, 1.0],
            metallic: 0.9,
            roughness: 0.2,
            ..Material::default()
        });
        m.materials.push(Material {
            name: "Slate".into(),
            color: [0.2, 0.3, 0.4, 1.0],
            metallic: 0.1,
            roughness: 0.8,
            ..Material::default()
        });
        m.faces[0].mat_id = 0;
        m.faces[1].mat_id = 1;
        // Distinct per-corner split normals on face 0 (tilted inward corner)
        let n0 = Vec3::new(0.0, 0.0, -1.0);
        let n_tilted = Vec3::new(0.6, 0.0, -0.8).normalized();
        m.faces[0].corner_normals = vec![n0, n_tilted, n0, n0];

        let lm_uvs: Vec<Vec<[f32; 2]>> = m
            .faces
            .iter()
            .map(|f| vec![[0.25, 0.75]; f.verts.len()])
            .collect();
        let base_uvs: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
        m.uv_layers.insert("UVMap".into(), base_uvs);
        m.uv_layers.insert("LightMap".into(), lm_uvs);
        m.active_uv_layer = Some("UVMap".into());

        let cols: Vec<Vec<[f32; 4]>> = m
            .faces
            .iter()
            .enumerate()
            .map(|(fi, f)| {
                let r = if fi == 0 { 0.8 } else { 0.2 };
                vec![[r, 0.4, 0.6, 1.0]; f.verts.len()]
            })
            .collect();
        m.color_layers.insert("Col".into(), cols);
        m.active_color_layer = Some("Col".into());
        m.faces[0].colors = vec![[0.8, 0.4, 0.6, 1.0]; m.faces[0].verts.len()];

        let bytes = write_fbx_ascii_bytes_with_unit(&m, Unit::Centimeter).unwrap();
        let back = read_fbx_bytes_with_limits(&bytes, 2 * 1024 * 1024, 10_000).unwrap();

        // UnitScaleFactor = 1.0 (cm) -> scaled to meters (0.01 * extent 2.0 = 0.02m)
        let bb = back.aabb();
        let sz = bb.size();
        assert!((sz.x - 0.02).abs() < 1e-6, "expected 0.02m size, got {sz:?}");
        // Multi-UV layer names preserved
        assert!(back.uv_layers.contains_key("UVMap"), "missing UVMap: {:?}", back.uv_layers.keys());
        assert!(back.uv_layers.contains_key("LightMap"), "missing LightMap: {:?}", back.uv_layers.keys());
        assert!((back.uv_layers["LightMap"][0][0][0] - 0.25).abs() < 1e-5);
        // Color layer preserved
        assert!(back.color_layers.contains_key("Col"));
        assert!((back.color_layers["Col"][0][0][0] - 0.8).abs() < 1e-5);
        // Materials parsed
        assert_eq!(back.materials.len(), 2);
        assert_eq!(back.materials[0].name, "Gold");
        assert!((back.materials[0].metallic - 0.9).abs() < 1e-5);
        // Split corner normals preserved per corner (distinct corner 1 vs corner 0)
        assert_eq!(back.faces[0].corner_normals.len(), 4);
        assert!(
            (back.faces[0].corner_normals[0] - back.faces[0].corner_normals[1]).len() > 0.2,
            "expected split corner normals: {:?}",
            back.faces[0].corner_normals
        );
    }

    #[test]
    fn f7_f17_f18_fbx_hierarchy_pivots_tangents_transformlink_and_animstack() {
        let ascii = br#"; FBX 7.4.0 project file
GlobalSettings:  {
    Properties70:  {
        P: "UpAxis", "int", "Integer", "", 1
        P: "UpAxisSign", "int", "Integer", "", 1
        P: "FrontAxis", "int", "Integer", "", 2
        P: "FrontAxisSign", "int", "Integer", "", 1
        P: "CoordAxis", "int", "Integer", "", 0
        P: "CoordAxisSign", "int", "Integer", "", 1
        P: "UnitScaleFactor", "double", "Number", "", 100
    }
}
Objects:  {
    Geometry: 1001, "Geometry::GeoA", "Mesh" {
        Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
        LayerElementTangent: 0 {
            MappingInformationType: "ByVertice"
            Tangents: *12 { a: 1,0,0, 1,0,0, 1,0,0, 1,0,0 }
        }
    }
    Model: 2000, "Model::ParentGrp", "Null" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 10, 0, 0
        }
    }
    Model: 2001, "Model::ChildMesh", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 0, 5, 0
            P: "GeometricTranslation", "Vector3D", "", "", 1, 0, 0
        }
    }
    Model: 3001, "Model::RootBone", "LimbNode" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 0, 3, 0
        }
    }
    Pose: 4001, "Pose::Bind", "BindPose" {
        PoseNode:  {
            Node: 3001
            Matrix: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 99,0,0,1 }
        }
    }
    Deformer: 5001, "Deformer::Skin", "Skin" {}
    Deformer: 5002, "Deformer::RootCluster", "Cluster" {
        Indexes: *2 { a: 0,1 }
        Weights: *2 { a: 1,1 }
        TransformLink: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,7,0,1 }
    }
    AnimationStack: 6001, "AnimStack::Idle", "" {}
    AnimationStack: 6002, "AnimStack::Walk", "" {}
    AnimationLayer: 6101, "AnimLayer::IdleL", "" {}
    AnimationLayer: 6102, "AnimLayer::WalkL", "" {}
    AnimationCurveNode: 7001, "AnimCurveNode::T", "" {}
    AnimationCurveNode: 7002, "AnimCurveNode::T", "" {}
    AnimationCurve: 8001, "AnimCurve::", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 0,999 }
    }
    AnimationCurve: 8002, "AnimCurve::", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 0,4 }
    }
}
Connections:  {
    C: "OO", 1001, 2001
    C: "OO", 2001, 2000
    C: "OO", 5001, 1001
    C: "OO", 5002, 5001
    C: "OO", 3001, 5002
    C: "OO", 6101, 6001
    C: "OO", 6102, 6002
    C: "OO", 7001, 6101
    C: "OO", 7002, 6102
    C: "OP", 8001, 7001, "d|Y"
    C: "OP", 7001, 3001, "Lcl Translation"
    C: "OP", 8002, 7002, "d|Y"
    C: "OP", 7002, 3001, "Lcl Translation"
}
Takes:  {
    Current: "Walk"
}
"#;
        let rig = read_fbx_rigged_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        // Hierarchy + GeometricTranslation: X = 10 + 1 = 11, Y-up y=5 -> Z-up z=5
        assert!(rig.mesh.verts.iter().any(|v| (v.x - 11.0).abs() < 1e-6 && (v.z - 5.0).abs() < 1e-6));
        assert!(rig.mesh.named_attributes.get("tangent").is_some(), "expected FBX tangent attribute");

        // F17: TransformLink wins over BindPose (converted to Z-up z=7)
        let root = &rig.bones[0];
        let bw = root.bind_world.expect("bind_world");
        assert!((bw[14] - 7.0).abs() < 1e-6, "TransformLink Z-up translation expected 7.0, got {:?}", bw);
        // F18: RootBone Lcl Translation Y-up (0,3,0) -> Z-up (0,0,3)
        assert!((root.translation[2] - 3.0).abs() < 1e-6, "got {:?}", root.translation);

        // F17 active AnimStack + F18 Y-up curve d|Y -> d|Z
        assert_eq!(rig.animations.len(), 1);
        assert_eq!(rig.animations[0].channel, "d|Z");
        assert_eq!(rig.animations[0].values, vec![0.0, 4.0]);
    }
}
