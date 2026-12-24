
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

const MAX_FBX_ARRAY_BYTES: usize = 256 * 1024 * 1024;

fn read_array_raw(b: &[u8], pos: &mut usize, elem_size: usize) -> Result<(usize, Vec<u8>), String> {
    let count = read_u32_le(b, pos)? as usize;
    let encoding = read_u32_le(b, pos)?;
    let comp_len = read_u32_le(b, pos)? as usize;
    let slice = b.get(*pos..*pos + comp_len).ok_or("FBX array EOF")?;
    *pos += comp_len;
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

#[derive(Debug, Clone)]
pub struct FbxBone {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    pub translation: [f64; 3],
    pub rotation_deg: [f64; 3],
    pub scale: [f64; 3],
    pub bind_world: Option<[f64; 16]>,
}

#[derive(Debug, Clone, Copy)]
pub struct FbxSkinWeight {
    pub vertex: usize,
    pub bone_id: i64,
    pub weight: f64,
}

#[derive(Debug, Clone)]
pub struct FbxAnimCurve {
    pub target_id: i64,
    pub property: String,
    pub channel: String,
    pub times_sec: Vec<f64>,
    pub values: Vec<f64>,
}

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

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
fn resolve_fbx_rig(
    models: &[ParsedFbxModel],
    deformers: &HashMap<i64, (String, String)>,
    clusters_raw: &HashMap<i64, ParsedFbxCluster>,
    bind_matrices: &HashMap<i64, [f64; 16]>,
    curve_data: &HashMap<i64, (Vec<f64>, Vec<f64>)>,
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

#[path = "fbx_ascii.rs"]
mod fbx_ascii;
pub use self::fbx_ascii::*;

#[cfg(test)]
#[path = "fbx_tests.rs"]
mod tests;
