//! Native Animation Interchange Exporters: Alembic Ogawa (`.abc`) & USD ASCII (`.usda`)
//! (`geometry::core::io::alembic`, roadmap M44).
//!
//! Writes uncompressed, little-endian Ogawa `.abc` archives (`"Ogawa\xFF\x00\x01"`) containing:
//! - Archive header, global metadata, `TimeSampling` table (`fps`, frame count, seconds per sample)
//! - Object DAG (`kTop` -> `AbcGeom_Xform_v3` transform nodes -> `AbcGeom_PolyMesh_v1` shapes)
//! - Per-frame animated `Xform` `4x4` `f64` matrices, deforming `PolyMesh` `P` vertex positions,
//!   `faceVertexCounts`, `faceVertexIndices`, `.selfBnds`, face-varying/vertex normals `N`,
//!   primary `uv` and named multi-UV GeomParams
//! - Companion roundtrip Ogawa parser (`read_alembic_ogawa_bytes`) and full-fidelity `.usda` writer
//!   (`metersPerUnit`, full precision `points`, `primvars:normals`, multi-UV `primvars:st*`,
//!   `primvars:displayColor`, `creaseIndices`/`creaseLengths`/`creaseSharpnesses`, and `Materials`).

use crate::mesh::PolyMesh;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

pub const OGAWA_MAGIC: [u8; 5] = *b"Ogawa";
pub const OGAWA_FLAG_CLOSED: u8 = 0xFF;
pub const OGAWA_VERSION: [u8; 2] = [0x00, 0x01];
pub const ALEMBIC_ARCHIVE_VERSION: i32 = 0;
pub const ALEMBIC_FILE_VERSION: i32 = 10700;
const DATA_FLAG_BIT: u64 = 1u64 << 63;

/// One animated object exported into an Alembic Ogawa (`.abc`) or USD (`.usda`) animation cache.
#[derive(Clone, Debug)]
pub struct AlembicObjectSample<'a> {
    pub name: &'a str,
    /// Per-frame `4x4` column-major transform matrices (in meters). Empty = single identity frame.
    pub xform_frames: Vec<[f64; 16]>,
    /// Per-frame deformed `PolyMesh` snapshots (`frames.len() >= 1`).
    pub mesh_frames: Vec<&'a PolyMesh>,
}

/// Export options for animated Alembic / USD caches.
#[derive(Clone, Copy, Debug)]
pub struct AlembicExportOptions {
    /// Target frame rate in frames per second (default `24.0`).
    pub fps: f64,
    /// Start time in seconds of sample index 0 (default `0.0`).
    pub start_time_s: f64,
    /// Convert Aetheria Z-up coordinates to industry-standard Y-up `(x, z, -y)` (default `true`).
    pub yup: bool,
    /// Declared USD stage `metersPerUnit` scale (default `1.0`).
    pub meters_per_unit: f64,
}

impl Default for AlembicExportOptions {
    fn default() -> Self {
        Self {
            fps: 24.0,
            start_time_s: 0.0,
            yup: true,
            meters_per_unit: 1.0,
        }
    }
}

/// Parsed object record from [`read_alembic_ogawa_bytes`].
#[derive(Clone, Debug)]
pub struct ParsedAlembicMesh {
    pub name: String,
    pub xform_samples: Vec<[f64; 16]>,
    pub point_samples: Vec<Vec<[f32; 3]>>,
    pub face_counts: Vec<i32>,
    pub face_indices: Vec<i32>,
    /// All per-sample `.faceCounts` arrays when topology animates (`F13`).
    pub face_count_samples: Vec<Vec<i32>>,
    /// All per-sample `.faceIndices` arrays (already reversed to CCW) (`F13`).
    pub face_index_samples: Vec<Vec<i32>>,
    pub normal_samples: Vec<Vec<[f32; 3]>>,
    /// Face-varying UV values from the `uv` GeomParam (audit F12);
    /// empty when the file carries no UV param.
    pub uv_samples: Vec<Vec<[f32; 2]>>,
    /// Optional `.indices` remap for `uv_samples` (empty = direct
    /// per-corner order). Stored aligned with the (winding-reversed)
    /// `face_indices` corner order.
    pub uv_indices: Vec<i32>,
    /// Extra named UV GeomParams (`name`, `uv_samples`, `uv_indices`) (`F20`).
    pub extra_uv_layers: Vec<(String, Vec<Vec<[f32; 2]>>, Vec<i32>)>,
    /// Face-varying or vertex color attribute samples (`name`, `samples`, `indices`) from `.arbGeomParams`.
    pub color_layers: Vec<(String, Vec<Vec<[f32; 4]>>, Vec<i32>)>,
}

/// Parsed archive returned by [`read_alembic_ogawa_bytes`].
#[derive(Clone, Debug)]
pub struct ParsedAlembicArchive {
    pub archive_version: i32,
    pub file_version: i32,
    pub metadata: String,
    pub sample_times_s: Vec<f64>,
    pub objects: Vec<ParsedAlembicMesh>,
}

// ============================================================================
// Low-level Ogawa container writer (groups + data blocks + bit-63 addressing)
// ============================================================================

struct OgawaBuilder {
    buf: Vec<u8>,
}

impl OgawaBuilder {
    fn new() -> Self {
        // Reserve 16-byte Ogawa file header
        Self { buf: vec![0u8; 16] }
    }

    /// Writes an Ogawa Data stream (`size: u64le` + raw payload) and returns its flagged reference.
    fn write_data(&mut self, payload: &[u8]) -> u64 {
        let offset = self.buf.len() as u64;
        self.buf.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        self.buf.extend_from_slice(payload);
        offset | DATA_FLAG_BIT
    }

    /// Writes a 16-byte deterministic digest prefix followed by `raw` payload (Alembic sample convention).
    fn write_hashed_data(&mut self, raw: &[u8]) -> u64 {
        let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
        let mut h2: u64 = 0x1000_0000_01b3_9e37;
        for (i, &b) in raw.iter().enumerate() {
            h1 ^= b as u64;
            h1 = h1.wrapping_mul(0x1000_0000_01b3);
            h2 ^= (b as u64).wrapping_add(i as u64);
            h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        let offset = self.buf.len() as u64;
        self.buf.extend_from_slice(&((16 + raw.len()) as u64).to_le_bytes());
        self.buf.extend_from_slice(&h1.to_le_bytes());
        self.buf.extend_from_slice(&h2.to_le_bytes());
        self.buf.extend_from_slice(raw);
        offset | DATA_FLAG_BIT
    }

    /// Writes an Ogawa Group (`child_count: u64le` + `child_refs: [u64le]`) and returns its clean group offset.
    fn write_group(&mut self, children: &[u64]) -> u64 {
        let offset = self.buf.len() as u64;
        self.buf.extend_from_slice(&(children.len() as u64).to_le_bytes());
        for &c in children {
            self.buf.extend_from_slice(&c.to_le_bytes());
        }
        offset
    }

    fn finish(mut self, root_group_offset: u64) -> Vec<u8> {
        self.buf[0..5].copy_from_slice(&OGAWA_MAGIC);
        self.buf[5] = OGAWA_FLAG_CLOSED;
        self.buf[6..8].copy_from_slice(&OGAWA_VERSION);
        self.buf[8..16].copy_from_slice(&root_group_offset.to_le_bytes());
        self.buf
    }
}

// ============================================================================
// AbcCoreOgawa Property & Object Headers Encoding
// ============================================================================

#[repr(u32)]
#[derive(Clone, Copy)]
enum PropType {
    Compound = 0,
    Scalar = 1,
    Array = 2,
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum PodType {
    Boolean = 0,
    Uint32 = 5,
    Int32 = 6,
    Float32 = 10,
    Float64 = 11,
}

fn write_u32_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn encode_object_header(out: &mut Vec<u8>, name: &str, inline_meta: &str) {
    write_u32_str(out, name);
    out.push(0xFFu8); // inline metadata indicator
    write_u32_str(out, inline_meta);
    // AbcCoreOgawa ObjectHeader always appends 16-byte properties hash + 16-byte children hash.
    out.extend_from_slice(&[0u8; 32]);
}

#[allow(clippy::too_many_arguments)]
fn encode_property_header(
    out: &mut Vec<u8>,
    prop_type: PropType,
    pod: PodType,
    extent: u8,
    num_samples: u32,
    time_sampling_idx: u32,
    name: &str,
    inline_meta: &str,
) {
    let first_zero = num_samples <= 1;
    let has_ts = time_sampling_idx != 0;
    // size_hint = 2 => u32 lengths/indices (`INT_BASED_ON_SIZE_HINT`)
    let mut info: u32 = (prop_type as u32) & 0x3;
    info |= (2u32 & 0x3) << 2;
    info |= ((pod as u32) & 0xF) << 4;
    if has_ts {
        info |= 1u32 << 8; // has non-zero timeSamplingIndex (AbcCoreOgawa spec)
    }
    if num_samples > 1 {
        info |= 1u32 << 9; // changed indices present
    }
    info |= 1u32 << 10; // is_homogenous
    if first_zero {
        info |= 1u32 << 11; // first & last changed index == 0
    }
    info |= ((extent as u32) & 0xFF) << 12;
    info |= 0xFFu32 << 20; // inline metadata_index = 0xff

    out.extend_from_slice(&info.to_le_bytes());
    if !matches!(prop_type, PropType::Compound) {
        out.extend_from_slice(&num_samples.to_le_bytes());
        if !first_zero {
            out.extend_from_slice(&1u32.to_le_bytes()); // first_changed_index
            out.extend_from_slice(&(num_samples.saturating_sub(1)).to_le_bytes()); // last_changed_index
        }
        if has_ts {
            out.extend_from_slice(&time_sampling_idx.to_le_bytes());
        }
    }
    write_u32_str(out, name);
    write_u32_str(out, inline_meta);
}

#[inline]
fn to_alembic_pt(p: [f64; 3], yup: bool) -> [f32; 3] {
    if yup {
        [p[0] as f32, p[2] as f32, (-p[1]) as f32]
    } else {
        [p[0] as f32, p[1] as f32, p[2] as f32]
    }
}

#[inline]
fn to_alembic_dir(n: [f64; 3], yup: bool) -> [f32; 3] {
    let raw = to_alembic_pt(n, yup);
    let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    if len > 1e-6 {
        [raw[0] / len, raw[1] / len, raw[2] / len]
    } else if yup {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn convert_xform_to_yup(m: [f64; 16], yup: bool) -> [f64; 16] {
    if !yup {
        return m;
    }
    // Basis change B: (x, y, z)_Zup -> (x, z, -y)_Yup; M_yup = B * M_zup * B^-1
    let mut b = [0.0f64; 16];
    b[0] = 1.0;
    b[6] = 1.0; // y_yup = z_zup (row 1 col 2 in col-major: col2*4+1 = 9? No, col*4 + row)
    let _ = b;
    // Direct column-major matrix conjugation: col j' = B * (M * (B^-1 e_j))
    let bx = |v: [f64; 3]| -> [f64; 3] { [v[0], v[2], -v[1]] };
    let b_inv = |v: [f64; 3]| -> [f64; 3] { [v[0], -v[2], v[1]] };
    let mul_m3 = |v: [f64; 3]| -> [f64; 3] {
        [
            m[0] * v[0] + m[4] * v[1] + m[8] * v[2],
            m[1] * v[0] + m[5] * v[1] + m[9] * v[2],
            m[2] * v[0] + m[6] * v[1] + m[10] * v[2],
        ]
    };
    let c0 = bx(mul_m3(b_inv([1.0, 0.0, 0.0])));
    let c1 = bx(mul_m3(b_inv([0.0, 1.0, 0.0])));
    let c2 = bx(mul_m3(b_inv([0.0, 0.0, 1.0])));
    let tr = bx([m[12], m[13], m[14]]);
    [
        c0[0], c0[1], c0[2], 0.0,
        c1[0], c1[1], c1[2], 0.0,
        c2[0], c2[1], c2[2], 0.0,
        tr[0], tr[1], tr[2], 1.0,
    ]
}

fn compute_mesh_vertex_normals(mesh: &PolyMesh, yup: bool) -> Vec<[f32; 3]> {
    let n_v = mesh.verts.len();
    let mut acc = vec![[0.0f64; 3]; n_v];
    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let p0 = mesh.verts[f.verts[0]];
        let p1 = mesh.verts[f.verts[1]];
        let p2 = mesh.verts[f.verts[2]];
        let fn_ = (p1 - p0).cross(p2 - p0);
        for &vi in &f.verts {
            if let Some(slot) = acc.get_mut(vi) {
                slot[0] += fn_.x;
                slot[1] += fn_.y;
                slot[2] += fn_.z;
            }
        }
    }
    acc.into_iter()
        .map(|n| to_alembic_dir(n, yup))
        .collect()
}

fn identity_mat4_f64() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn pack_f32_pairs(uvs: &[[f32; 2]]) -> Vec<u8> {
    let mut b = Vec::with_capacity(uvs.len() * 8);
    for uv in uvs {
        b.extend_from_slice(&uv[0].to_le_bytes());
        b.extend_from_slice(&uv[1].to_le_bytes());
    }
    b
}

fn pack_f32_triples(pts: &[[f32; 3]]) -> Vec<u8> {
    let mut b = Vec::with_capacity(pts.len() * 12);
    for p in pts {
        for v in p {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    b
}

fn pack_i32_slice(vals: &[i32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(vals.len() * 4);
    for v in vals {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

fn pack_f64_slice(vals: &[f64]) -> Vec<u8> {
    let mut b = Vec::with_capacity(vals.len() * 8);
    for v in vals {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

fn write_array_property_samples(ogawa: &mut OgawaBuilder, samples: &[Vec<u8>], _counts: &[u64]) -> u64 {
    let mut children = Vec::with_capacity(samples.len() * 2);
    for s_bytes in samples {
        let data_ref = ogawa.write_hashed_data(s_bytes);
        // Official AbcCoreOgawa 1D arrays use `DATA_FLAG_BIT` (offset 0 = empty data sentinel)
        // for dimensions so AwImpl infers the 1D count from `payload_bytes / (pod_size * extent)`.
        children.push(data_ref);
        children.push(DATA_FLAG_BIT);
    }
    ogawa.write_group(&children)
}

fn write_scalar_property_samples(ogawa: &mut OgawaBuilder, samples: &[Vec<u8>]) -> u64 {
    let mut children = Vec::with_capacity(samples.len());
    for s_bytes in samples {
        children.push(ogawa.write_hashed_data(s_bytes));
    }
    ogawa.write_group(&children)
}

/// Serializes animated objects (`Xform` + `PolyMesh`) to an Alembic Ogawa (`.abc`) binary byte stream.
pub fn write_alembic_ogawa_bytes(
    objects: &[AlembicObjectSample<'_>],
    opts: AlembicExportOptions,
) -> Result<Vec<u8>, String> {
    if objects.is_empty() {
        return Err("[CHECK] Alembic export requires at least one object".into());
    }
    let fps = opts.fps.max(1.0);
    let unit_scale = if opts.meters_per_unit.is_finite() && opts.meters_per_unit > 0.0 {
        opts.meters_per_unit
    } else {
        1.0
    };
    let max_frames = objects
        .iter()
        .map(|o| o.mesh_frames.len().max(o.xform_frames.len()).max(1))
        .max()
        .unwrap_or(1);

    let mut ogawa = OgawaBuilder::new();

    // Archive root slots 0 & 1: versions
    let c0_arch_ver = ogawa.write_data(&ALEMBIC_ARCHIVE_VERSION.to_le_bytes());
    let c1_file_ver = ogawa.write_data(&ALEMBIC_FILE_VERSION.to_le_bytes());

    // Build top-level child Object groups (each Xform hosts its child PolyMesh)
    let mut top_child_groups: Vec<u64> = Vec::with_capacity(objects.len());
    let mut top_obj_headers = Vec::<u8>::new();

    for obj in objects {
        if obj.mesh_frames.is_empty() {
            return Err(format!(
                "[CHECK] Alembic object '{}' must provide at least one mesh frame",
                obj.name
            ));
        }
        let base_mesh = obj.mesh_frames[0];
        if base_mesh.verts.is_empty() || base_mesh.faces.is_empty() {
            return Err(format!(
                "[CHECK] Alembic object '{}' base mesh has no geometry",
                obj.name
            ));
        }
        let expected_v = base_mesh.verts.len();

        // Prepare PolyMesh samples across frames
        let mut p_samples: Vec<Vec<u8>> = Vec::with_capacity(obj.mesh_frames.len());
        let mut p_counts: Vec<u64> = Vec::with_capacity(obj.mesh_frames.len());
        let mut n_samples: Vec<Vec<u8>> = Vec::with_capacity(obj.mesh_frames.len());
        let mut n_counts: Vec<u64> = Vec::with_capacity(obj.mesh_frames.len());
        let mut bnds_samples: Vec<Vec<u8>> = Vec::with_capacity(obj.mesh_frames.len());

        let use_fvr_normals = obj.mesh_frames.iter().any(|fm| {
            fm.faces
                .iter()
                .any(|f| !f.corner_normals.is_empty() && f.corner_normals.len() == f.verts.len())
        });

        for frame_mesh in &obj.mesh_frames {
            if frame_mesh.verts.len() != expected_v {
                return Err(format!(
                    "[CHECK] Alembic object '{}' changed vertex count across animation frames ({} vs {})",
                    obj.name,
                    frame_mesh.verts.len(),
                    expected_v
                ));
            }
            let pts: Vec<[f32; 3]> = frame_mesh
                .verts
                .iter()
                .map(|p| {
                    to_alembic_pt(
                        [p.x * unit_scale, p.y * unit_scale, p.z * unit_scale],
                        opts.yup,
                    )
                })
                .collect();
            let mut bmin = [f64::INFINITY; 3];
            let mut bmax = [f64::NEG_INFINITY; 3];
            for p in &pts {
                for c in 0..3 {
                    bmin[c] = bmin[c].min(p[c] as f64);
                    bmax[c] = bmax[c].max(p[c] as f64);
                }
            }
            bnds_samples.push(pack_f64_slice(&[
                bmin[0], bmin[1], bmin[2], bmax[0], bmax[1], bmax[2],
            ]));
            p_counts.push(pts.len() as u64);
            p_samples.push(pack_f32_triples(&pts));

            // Audit F6: preserve face-varying corner normals (in CW reversed corner order
            // matching `.faceIndices`) when populated; else use vertex_normals or face average.
            let nrms: Vec<[f32; 3]> = if use_fvr_normals {
                let mut out = Vec::new();
                for (fi, f) in frame_mesh.faces.iter().enumerate() {
                    let fn_ = frame_mesh.face_normal(fi);
                    let has_cn = f.corner_normals.len() == f.verts.len();
                    for k in (0..f.verts.len()).rev() {
                        let n = if has_cn { f.corner_normals[k] } else { fn_ };
                        out.push(to_alembic_dir([n.x, n.y, n.z], opts.yup));
                    }
                }
                out
            } else if frame_mesh.vertex_normals.len() == frame_mesh.verts.len()
                && !frame_mesh.vertex_normals.is_empty()
            {
                frame_mesh
                    .vertex_normals
                    .iter()
                    .map(|n| to_alembic_dir([n.x, n.y, n.z], opts.yup))
                    .collect()
            } else {
                compute_mesh_vertex_normals(frame_mesh, opts.yup)
            };
            n_counts.push(nrms.len() as u64);
            n_samples.push(pack_f32_triples(&nrms));
        }

        // Static polygon topology (faceCounts + faceIndices).
        // Audit F3: Alembic polygon winding is clockwise viewed from
        // outside, opposite engine CCW — reverse each face on write
        // (mirrors Blender abc_writer_mesh.cc).
        let mut face_counts: Vec<i32> = Vec::with_capacity(base_mesh.faces.len());
        let mut face_indices: Vec<i32> = Vec::with_capacity(base_mesh.faces.len() * 4);
        for f in &base_mesh.faces {
            face_counts.push(f.verts.len() as i32);
            for &vi in f.verts.iter().rev() {
                face_indices.push(vi as i32);
            }
        }
        let fc_bytes = pack_i32_slice(&face_counts);
        let fi_bytes = pack_i32_slice(&face_indices);

        let p_grp = write_array_property_samples(&mut ogawa, &p_samples, &p_counts);
        let fc_grp = write_array_property_samples(&mut ogawa, &[fc_bytes], &[face_counts.len() as u64]);
        let fi_grp = write_array_property_samples(&mut ogawa, &[fi_bytes], &[face_indices.len() as u64]);
        let bnds_grp = write_scalar_property_samples(&mut ogawa, &bnds_samples);
        let n_grp = write_array_property_samples(&mut ogawa, &n_samples, &n_counts);

        let n_mesh_samples = obj.mesh_frames.len() as u32;
        let mesh_ts_idx = if n_mesh_samples > 1 { 1 } else { 0 };
        let mut geom_hdr = Vec::new();
        encode_property_header(
            &mut geom_hdr,
            PropType::Array,
            PodType::Float32,
            3,
            n_mesh_samples,
            mesh_ts_idx,
            "P",
            "geoScope=vtx;interpretation=point",
        );
        encode_property_header(
            &mut geom_hdr,
            PropType::Array,
            PodType::Int32,
            1,
            1,
            0,
            ".faceCounts",
            "",
        );
        encode_property_header(
            &mut geom_hdr,
            PropType::Array,
            PodType::Int32,
            1,
            1,
            0,
            ".faceIndices",
            "",
        );
        encode_property_header(
            &mut geom_hdr,
            PropType::Scalar,
            PodType::Float64,
            6,
            n_mesh_samples,
            mesh_ts_idx,
            ".selfBnds",
            "interpretation=box",
        );
        encode_property_header(
            &mut geom_hdr,
            PropType::Array,
            PodType::Float32,
            3,
            n_mesh_samples,
            mesh_ts_idx,
            "N",
            if use_fvr_normals {
                "arrayExtent=1;geoScope=fvr;interpretation=normal;isGeomParam=true;podExtent=3;podName=float32_t"
            } else {
                "arrayExtent=1;geoScope=vtx;interpretation=normal;isGeomParam=true;podExtent=3;podName=float32_t"
            },
        );
        let mut geom_children = vec![p_grp, fc_grp, fi_grp, bnds_grp, n_grp];

        // Audit F20: emit primary `uv` GeomParam and any additional named `uv_layers`.
        let mut uv_layers_to_emit: Vec<(String, Vec<&[[f32; 2]]>)> = Vec::new();
        if base_mesh.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len()) {
            uv_layers_to_emit.push((
                "uv".to_string(),
                base_mesh.faces.iter().map(|f| f.uvs.as_slice()).collect(),
            ));
        }
        for (lname, per_face) in &base_mesh.uv_layers {
            if per_face.len() == base_mesh.faces.len()
                && per_face.iter().zip(&base_mesh.faces).all(|(u, f)| u.len() == f.verts.len())
            {
                let is_active_dup = !uv_layers_to_emit.is_empty()
                    && base_mesh.active_uv_layer.as_deref() == Some(lname.as_str());
                if uv_layers_to_emit.is_empty() {
                    uv_layers_to_emit.push((
                        "uv".to_string(),
                        per_face.iter().map(|u| u.as_slice()).collect(),
                    ));
                } else if !is_active_dup && lname != "uv" {
                    uv_layers_to_emit.push((
                        lname.clone(),
                        per_face.iter().map(|u| u.as_slice()).collect(),
                    ));
                }
            }
        }
        for (uv_name, per_face) in uv_layers_to_emit {
            let mut vals: Vec<[f32; 2]> = Vec::new();
            let mut idxs: Vec<i32> = Vec::new();
            for fuvs in per_face {
                for uv in fuvs.iter().rev() {
                    idxs.push(vals.len() as i32);
                    vals.push(*uv);
                }
            }
            let vals_cnt = vals.len() as u64;
            let vals_grp =
                write_array_property_samples(&mut ogawa, &[pack_f32_pairs(&vals)], &[vals_cnt]);
            let idx_grp =
                write_array_property_samples(&mut ogawa, &[pack_i32_slice(&idxs)], &[vals_cnt]);
            let src_uv_name = if uv_name == "uv" {
                base_mesh.active_uv_layer.as_deref().unwrap_or("UVMap")
            } else {
                uv_name.as_str()
            };
            let uv_meta = format!(
                "arrayExtent=1;geoScope=fvr;interpretation=vector;isGeomParam=true;podExtent=2;podName=float32_t;sourceName={src_uv_name}"
            );
            let mut uv_hdr = Vec::new();
            encode_property_header(&mut uv_hdr, PropType::Array, PodType::Float32, 2, 1, 0, ".vals", &uv_meta);
            encode_property_header(&mut uv_hdr, PropType::Array, PodType::Uint32, 1, 1, 0, ".indices", "");
            let uv_hdr_ref = ogawa.write_data(&uv_hdr);
            let uv_grp = ogawa.write_group(&[vals_grp, idx_grp, uv_hdr_ref]);
            geom_children.push(uv_grp);
            encode_property_header(
                &mut geom_hdr,
                PropType::Compound,
                PodType::Boolean,
                0,
                0,
                0,
                &uv_name,
                &uv_meta,
            );
        }

        // Emit vertex/face-varying RGBA color attributes inside `.arbGeomParams` matching Blender 5.3.1.
        let mut color_layers_to_emit: Vec<(String, Vec<&[[f32; 4]]>)> = Vec::new();
        let active_col_name = base_mesh.active_color_layer.as_deref().unwrap_or("Col").to_string();
        if base_mesh.faces.iter().all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len()) {
            color_layers_to_emit.push((
                active_col_name.clone(),
                base_mesh.faces.iter().map(|f| f.colors.as_slice()).collect(),
            ));
        }
        for (cname, per_face) in &base_mesh.color_layers {
            if per_face.len() == base_mesh.faces.len()
                && per_face.iter().zip(&base_mesh.faces).all(|(c, f)| c.len() == f.verts.len())
            {
                let already = color_layers_to_emit.iter().any(|(existing, _)| existing == cname);
                if !already {
                    color_layers_to_emit.push((
                        cname.clone(),
                        per_face.iter().map(|c| c.as_slice()).collect(),
                    ));
                }
            }
        }
        if !color_layers_to_emit.is_empty() {
            let mut arb_children: Vec<u64> = Vec::with_capacity(color_layers_to_emit.len() + 1);
            let mut arb_hdr = Vec::new();
            for (cname, per_face) in color_layers_to_emit {
                let mut col_bytes = Vec::with_capacity(base_mesh.faces.len() * 4 * 16);
                let mut col_cnt = 0u64;
                for fcols in per_face {
                    for rgba in fcols.iter().rev() {
                        for comp in rgba {
                            col_bytes.extend_from_slice(&comp.to_le_bytes());
                        }
                        col_cnt += 1;
                    }
                }
                let col_grp = write_array_property_samples(&mut ogawa, &[col_bytes], &[col_cnt]);
                arb_children.push(col_grp);
                encode_property_header(
                    &mut arb_hdr,
                    PropType::Array,
                    PodType::Float32,
                    4,
                    1,
                    0,
                    &cname,
                    "arrayExtent=1;geoScope=fvr;interpretation=rgba;isGeomParam=true;podExtent=4;podName=float32_t",
                );
            }
            let arb_hdr_ref = ogawa.write_data(&arb_hdr);
            arb_children.push(arb_hdr_ref);
            let arb_grp = ogawa.write_group(&arb_children);
            geom_children.push(arb_grp);
            encode_property_header(
                &mut geom_hdr,
                PropType::Compound,
                PodType::Boolean,
                0,
                0,
                0,
                ".arbGeomParams",
                "",
            );
        }

        let geom_hdr_ref = ogawa.write_data(&geom_hdr);
        geom_children.push(geom_hdr_ref);
        let geom_compound_grp = ogawa.write_group(&geom_children);

        // Shape root `.prop` compound wrapping `.geom`
        let mut shape_prop_hdr = Vec::new();
        encode_property_header(
            &mut shape_prop_hdr,
            PropType::Compound,
            PodType::Boolean,
            0,
            0,
            0,
            ".geom",
            "schema=AbcGeom_PolyMesh_v1;schemaBaseType=AbcGeom_GeomBase_v1;schemaObjTitle=AbcGeom_PolyMesh_v1:.geom",
        );
        let shape_prop_hdr_ref = ogawa.write_data(&shape_prop_hdr);
        let shape_props_grp = ogawa.write_group(&[geom_compound_grp, shape_prop_hdr_ref]);
        let shape_child_hdr_ref = ogawa.write_data(&[]);
        let shape_obj_grp = ogawa.write_group(&[shape_props_grp, shape_child_hdr_ref]);

        // Parent Xform animated 4x4 matrix frames
        let xframes: Vec<[f64; 16]> = if obj.xform_frames.is_empty() {
            vec![identity_mat4_f64()]
        } else {
            obj.xform_frames.clone()
        };
        let n_xf = xframes.len() as u32;
        let xf_ts_idx = if n_xf > 1 { 1 } else { 0 };
        let xf_samples: Vec<Vec<u8>> = xframes
            .iter()
            .map(|&m| {
                let mut ms = m;
                ms[12] *= unit_scale;
                ms[13] *= unit_scale;
                ms[14] *= unit_scale;
                pack_f64_slice(&convert_xform_to_yup(ms, opts.yup))
            })
            .collect();
        let vals_grp = write_scalar_property_samples(&mut ogawa, &xf_samples);
        let inherits_grp = write_scalar_property_samples(&mut ogawa, &[vec![1u8]]);
        let mut xform_hdr = Vec::new();
        encode_property_header(
            &mut xform_hdr,
            PropType::Scalar,
            PodType::Float64,
            16,
            n_xf,
            xf_ts_idx,
            ".vals",
            "interpretation=matrix",
        );
        encode_property_header(
            &mut xform_hdr,
            PropType::Scalar,
            PodType::Boolean,
            1,
            1,
            0,
            ".inherits",
            "",
        );
        let xform_hdr_ref = ogawa.write_data(&xform_hdr);
        let xform_compound_grp = ogawa.write_group(&[vals_grp, inherits_grp, xform_hdr_ref]);

        let mut xf_prop_hdr = Vec::new();
        encode_property_header(
            &mut xf_prop_hdr,
            PropType::Compound,
            PodType::Boolean,
            0,
            0,
            0,
            ".xform",
            "schema=AbcGeom_Xform_v3;schemaObjTitle=AbcGeom_Xform_v3:.xform",
        );
        let xf_prop_hdr_ref = ogawa.write_data(&xf_prop_hdr);
        let xf_props_grp = ogawa.write_group(&[xform_compound_grp, xf_prop_hdr_ref]);

        let shape_name = format!("{}Shape", obj.name);
        let mut xf_children_hdrs = Vec::new();
        encode_object_header(
            &mut xf_children_hdrs,
            &shape_name,
            "schema=AbcGeom_PolyMesh_v1;schemaBaseType=AbcGeom_GeomBase_v1;schemaObjTitle=AbcGeom_PolyMesh_v1:.geom",
        );
        let xf_children_hdr_ref = ogawa.write_data(&xf_children_hdrs);
        // AbcCoreOgawa ObjectGroup order: [.prop, child_objects..., ObjectHeaders].
        let xf_obj_grp = ogawa.write_group(&[xf_props_grp, shape_obj_grp, xf_children_hdr_ref]);
        top_child_groups.push(xf_obj_grp);

        encode_object_header(
            &mut top_obj_headers,
            obj.name,
            "schema=AbcGeom_Xform_v3;schemaObjTitle=AbcGeom_Xform_v3:.xform",
        );
    }

    // kTop Object Group: [top .prop, child Xform objects..., child ObjectHeaders]
    let top_props_hdr_ref = ogawa.write_data(&[]);
    let top_props_grp = ogawa.write_group(&[top_props_hdr_ref]);
    let top_obj_hdr_ref = ogawa.write_data(&top_obj_headers);
    let mut ktop_children = Vec::with_capacity(top_child_groups.len() + 2);
    ktop_children.push(top_props_grp);
    ktop_children.extend(top_child_groups);
    ktop_children.push(top_obj_hdr_ref);
    let c2_top_group = ogawa.write_group(&ktop_children);

    // Child 3: global metadata
    let meta_str = format!(
        "_ai_AlembicVersion=Alembic 1.8.6;_ai_Application=Aetheria Geometry Kernel;_ai_FPS={fps:.3};"
    );
    let c3_meta = ogawa.write_data(meta_str.as_bytes());

    // Child 4: TimeSampling table (entry 0 = static default t=0; entry 1 = uniform animated frames)
    let mut ts_bytes = Vec::new();
    // ts 0: uniform 1 sample @ 0.0s
    ts_bytes.extend_from_slice(&1u32.to_le_bytes()); // max_sample
    ts_bytes.extend_from_slice(&1.0f64.to_le_bytes()); // time_per_cycle
    ts_bytes.extend_from_slice(&1u32.to_le_bytes()); // num_samples
    ts_bytes.extend_from_slice(&opts.start_time_s.to_le_bytes());
    // ts 1: uniform fps animation
    let dt = 1.0 / fps;
    ts_bytes.extend_from_slice(&(max_frames as u32).to_le_bytes());
    ts_bytes.extend_from_slice(&dt.to_le_bytes());
    ts_bytes.extend_from_slice(&(max_frames as u32).to_le_bytes());
    for fi in 0..max_frames {
        ts_bytes.extend_from_slice(&(opts.start_time_s + (fi as f64) * dt).to_le_bytes());
    }
    let c4_time_samplings = ogawa.write_data(&ts_bytes);

    // Child 5: empty indexed metadata table (inline 0xFF metadata used directly on headers)
    let c5_indexed_meta = ogawa.write_data(&[]);

    let root_off = ogawa.write_group(&[
        c0_arch_ver,
        c1_file_ver,
        c2_top_group,
        c3_meta,
        c4_time_samplings,
        c5_indexed_meta,
    ]);
    Ok(ogawa.finish(root_off))
}

/// Writes an Alembic Ogawa (`.abc`) animation cache file to disk.
pub fn write_alembic_ogawa_file(
    path: &Path,
    objects: &[AlembicObjectSample<'_>],
    opts: AlembicExportOptions,
) -> Result<(), String> {
    let bytes = write_alembic_ogawa_bytes(objects, opts)?;
    let mut f =
        std::fs::File::create(path).map_err(|e| format!("create .abc file failed: {e}"))?;
    f.write_all(&bytes)
        .map_err(|e| format!("write .abc bytes failed: {e}"))
}

// ============================================================================
// Ogawa `.abc` Reader / Structural Verifier
// ============================================================================

fn read_u64(data: &[u8], off: usize) -> Result<u64, String> {
    // Audit F27: checked offset arithmetic (corrupt offsets near
    // usize::MAX must Err, not wrap the bounds check and panic slicing).
    let end = off
        .checked_add(8)
        .ok_or_else(|| "Ogawa offset overflow".to_string())?;
    if end > data.len() {
        return Err("unexpected EOF reading Ogawa u64".into());
    }
    Ok(u64::from_le_bytes(data[off..end].try_into().unwrap()))
}

fn read_ogawa_group(data: &[u8], group_off: u64) -> Result<Vec<u64>, String> {
    let off = (group_off & !DATA_FLAG_BIT) as usize;
    let cnt = read_u64(data, off)? as usize;
    // Audit F27: bound the entry count by bytes actually present before
    // allocating from the untrusted count.
    let entries_bytes = data.len().saturating_sub(off + 8);
    if cnt > entries_bytes / 8 {
        return Err("Ogawa group entry count exceeds available data".into());
    }
    let mut out = Vec::with_capacity(cnt);
    for i in 0..cnt {
        out.push(read_u64(data, off + 8 + i * 8)?);
    }
    Ok(out)
}

fn read_ogawa_data(data: &[u8], data_ref: u64) -> Result<&[u8], String> {
    let off = (data_ref & !DATA_FLAG_BIT) as usize;
    let len = read_u64(data, off)? as usize;
    let end = off
        .checked_add(8)
        .and_then(|o| o.checked_add(len))
        .ok_or_else(|| "Ogawa data length overflow".to_string())?;
    if end > data.len() {
        return Err("unexpected EOF reading Ogawa Data payload".into());
    }
    Ok(&data[off + 8..end])
}

fn read_u32_str(slice: &[u8], cur: &mut usize) -> Result<String, String> {
    if *cur + 4 > slice.len() {
        return Err("unexpected EOF reading u32 string length".into());
    }
    let len = u32::from_le_bytes(slice[*cur..*cur + 4].try_into().unwrap()) as usize;
    *cur += 4;
    if *cur + len > slice.len() {
        return Err("unexpected EOF reading string bytes".into());
    }
    let s = std::str::from_utf8(&slice[*cur..*cur + len])
        .map_err(|e| format!("invalid UTF-8 string in Ogawa: {e}"))?
        .to_string();
    *cur += len;
    Ok(s)
}

/// Nil data ref (flag set, offset 0): terminator at the end of
/// array-property sample groups in Alembic-library-written files
/// (audit F12; verified against a Blender 5.3.1 export).
const OGAWA_NIL_REF: u64 = DATA_FLAG_BIT;

/// Split a compound/object group into body child refs and its trailing
/// header payload (last child when it is a data ref).
fn ogawa_group_body(data: &[u8], group_ref: u64) -> Result<(Vec<u64>, Option<Vec<u8>>), String> {
    let children = read_ogawa_group(data, group_ref)?;
    match children.last() {
        Some(&last) if last & DATA_FLAG_BIT != 0 && children.len() > 1 => {
            let header = read_ogawa_data(data, last)?.to_vec();
            Ok((children[..children.len() - 1].to_vec(), Some(header)))
        }
        _ => Ok((children, None)),
    }
}

/// Parse property-header entry names from a compound header payload
/// (audit F12). Numeric fields and string lengths are encoded with the
/// per-entry size hint (bits 2-3: 1/2/4/8 bytes); Alembic-library
/// writers pick the smallest fitting hint (Blender uses u8 here),
/// while this crate's writer always uses u32. Returns the names
/// collected before any malformed entry (callers fall back).
fn parse_property_header_names(hdr: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut cur = 0usize;
    let read_sized = |hdr: &[u8], cur: &mut usize, width: usize| -> Option<u64> {
        if cur.checked_add(width)? > hdr.len() {
            return None;
        }
        let mut v = 0u64;
        for i in 0..width {
            v |= (hdr[*cur + i] as u64) << (8 * i);
        }
        *cur += width;
        Some(v)
    };
    while cur + 4 <= hdr.len() {
        let info = u32::from_le_bytes(hdr[cur..cur + 4].try_into().unwrap());
        cur += 4;
        let ptype = info & 0x3;
        let width = [1usize, 2, 4, 8][((info >> 2) & 0x3) as usize];
        let has_ts = (info >> 8) & 1 == 1;
        let changed = (info >> 9) & 1 == 1;
        let first_zero = (info >> 11) & 1 == 1;
        let meta_idx = (info >> 20) & 0xFF;
        if ptype != 0 {
            read_sized(hdr, &mut cur, width); // next_sample_index
            if changed && !first_zero {
                read_sized(hdr, &mut cur, width); // first_changed_index
                read_sized(hdr, &mut cur, width); // last_changed_index
            }
            if has_ts {
                read_sized(hdr, &mut cur, width); // time_sampling_index
            }
        }
        let Some(name_len) = read_sized(hdr, &mut cur, width) else { break };
        let name_len = name_len as usize;
        if cur + name_len > hdr.len() {
            break;
        }
        let name = String::from_utf8_lossy(&hdr[cur..cur + name_len]).to_string();
        cur += name_len;
        if meta_idx == 0xFF {
            let Some(meta_len) = read_sized(hdr, &mut cur, width) else { break };
            let meta_len = meta_len as usize;
            if cur + meta_len > hdr.len() {
                break;
            }
            cur += meta_len;
        }
        names.push(name);
    }
    names
}

/// Parse object-header entry names: u32-length name, metadata-index
/// byte (0xFF = inline u32-length metadata string follows), then —
/// in Alembic-library files — a 32-byte object guid when the metadata
/// index is not inline (audit F12, verified on a Blender export).
fn parse_object_header_names(hdr: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut cur = 0usize;
    while cur + 4 <= hdr.len() {
        let Ok(name) = read_u32_str(hdr, &mut cur) else { break };
        let Some(&meta_idx) = hdr.get(cur) else { break };
        cur += 1;
        if meta_idx == 0xFF {
            let Ok(_inline) = read_u32_str(hdr, &mut cur) else { break };
        }
        if hdr.len() - cur >= 32 {
            cur += 32; // 16-byte props hash + 16-byte children hash
        }
        names.push(name);
    }
    names
}

/// Breadth-first search (bounded) for a compound group whose property
/// header names include all `required`. Returns the group ref and its
/// parsed header names (audit F12 schema walking by name).
fn find_compound_with_names(
    data: &[u8],
    root_ref: u64,
    required: &[&str],
) -> Option<(u64, Vec<String>)> {
    let mut visited: HashSet<u64> = HashSet::new();
    let mut queue: Vec<(u64, usize)> = vec![(root_ref, 0)];
    while let Some((gref, depth)) = queue.first().copied() {
        queue.remove(0);
        if gref == 0 || gref & DATA_FLAG_BIT != 0 || !visited.insert(gref) {
            continue;
        }
        let Ok((body, header)) = ogawa_group_body(data, gref) else {
            continue;
        };
        let names = header
            .as_deref()
            .map(parse_property_header_names)
            .unwrap_or_default();
        if !names.is_empty() && required.iter().all(|r| names.iter().any(|n| n == r)) {
            return Some((gref, names));
        }
        if depth < 4 && queue.len() < 256 {
            for child in body {
                if child != 0 && child & DATA_FLAG_BIT == 0 {
                    queue.push((child, depth + 1));
                }
            }
        }
    }
    None
}

/// Map a compound group's header names to its body child refs.
fn compound_child_map(
    data: &[u8],
    group_ref: u64,
    names: &[String],
) -> Result<HashMap<String, u64>, String> {
    let (body, _) = ogawa_group_body(data, group_ref)?;
    Ok(names
        .iter()
        .zip(body.iter())
        .map(|(n, &r)| (n.clone(), r))
        .collect())
}

/// Sample data refs of an array-property group. Alembic-library
/// layout: sample refs followed by a nil terminator. Legacy layout
/// (this crate's writer): (data, element-count) pairs per sample.
fn array_sample_refs(grp: &[u64]) -> Vec<u64> {
    if grp.last() == Some(&OGAWA_NIL_REF) {
        grp.iter()
            .copied()
            .filter(|&r| r != OGAWA_NIL_REF && r & DATA_FLAG_BIT != 0)
            .collect()
    } else {
        grp.iter().step_by(2).copied().collect()
    }
}

/// Parses an Alembic Ogawa (`.abc`) binary stream into structured time-sampled `Xform` + `PolyMesh` data.
pub fn read_alembic_ogawa_bytes(data: &[u8]) -> Result<ParsedAlembicArchive, String> {
    if data.len() < 16 || data[0..5] != OGAWA_MAGIC || data[6..8] != OGAWA_VERSION {
        return Err("[CHECK] Invalid Ogawa Alembic header".into());
    }
    let root_off = read_u64(data, 8)?;
    let root_children = read_ogawa_group(data, root_off)?;
    if root_children.len() < 6 {
        return Err("[CHECK] Ogawa root group must contain >= 6 children".into());
    }

    let c0 = read_ogawa_data(data, root_children[0])?;
    let c1 = read_ogawa_data(data, root_children[1])?;
    // Audit F27: version payloads must hold at least the i32.
    if c0.len() < 4 || c1.len() < 4 {
        return Err("[CHECK] Ogawa version payload too short".into());
    }
    let archive_version = i32::from_le_bytes(c0[0..4].try_into().unwrap());
    let file_version = i32::from_le_bytes(c1[0..4].try_into().unwrap());
    if file_version < 10000 {
        return Err(format!("[CHECK] Invalid Alembic file version {file_version}"));
    }
    let metadata = String::from_utf8_lossy(read_ogawa_data(data, root_children[3])?).to_string();

    // Parse TimeSampling table
    let ts_raw = read_ogawa_data(data, root_children[4])?;
    let mut ts_cur = 0usize;
    let mut last_times = Vec::new();
    while ts_cur + 16 <= ts_raw.len() {
        ts_cur += 12; // max_sample + time_per_cycle
        let num_s = u32::from_le_bytes(ts_raw[ts_cur..ts_cur + 4].try_into().unwrap()) as usize;
        ts_cur += 4;
        // Audit REG-N4: bound the allocation by entries actually present
        // (each sample time is 8 bytes) before trusting the raw count.
        if num_s > ts_raw.len().saturating_sub(ts_cur) / 8 {
            return Err("[CHECK] Ogawa TimeSampling count exceeds payload".into());
        }
        let mut times = Vec::with_capacity(num_s);
        for _ in 0..num_s {
            if ts_cur + 8 > ts_raw.len() {
                break;
            }
            times.push(f64::from_le_bytes(ts_raw[ts_cur..ts_cur + 8].try_into().unwrap()));
            ts_cur += 8;
        }
        last_times = times;
    }

    let ktop_children = read_ogawa_group(data, root_children[2])?;
    if ktop_children.len() < 2 {
        return Err("[CHECK] Invalid kTop object group".into());
    }
    // Audit F12: select top-level IObjects by header name instead of
    // assuming a fixed child position. Alembic-library files place the
    // top `.prop` compound (`.childBnds`) FIRST and name each object in
    // the kTop header; this crate's writer places objects first and the
    // props compound last. Name matching handles the former; the legacy
    // positional order is the fallback when matching fails.
    let top_hdr_bytes = read_ogawa_data(data, *ktop_children.last().unwrap())?;
    let top_names = parse_object_header_names(&top_hdr_bytes);
    let ktop_body = &ktop_children[..ktop_children.len() - 1];
    // Collect top-level object groups (skipping `kTop`'s own `.prop` compound whether it sits first or last).
    let obj_groups: Vec<u64> = ktop_body
        .iter()
        .copied()
        .filter(|&cref| {
            cref != 0
                && cref & DATA_FLAG_BIT == 0
                && (find_compound_with_names(data, cref, &["P", ".faceCounts"]).is_some()
                    || find_compound_with_names(data, cref, &[".vals", ".inherits"]).is_some())
        })
        .collect();
    let selected: Vec<(String, u64)> = if !top_names.is_empty() && obj_groups.len() == top_names.len() {
        top_names.iter().cloned().zip(obj_groups).collect()
    } else {
        let mut s = Vec::new();
        for (i, &cref) in obj_groups.iter().enumerate() {
            s.push((top_names.get(i).cloned().unwrap_or_default(), cref));
        }
        s
    };
    let mut parsed_objects = Vec::with_capacity(selected.len());

    for (obj_name, obj_ref) in selected {
        // Geometry compound by schema walk (audit F12): the compound
        // whose property header names include P + .faceCounts.
        let Some((geom_ref, geom_names)) =
            find_compound_with_names(data, obj_ref, &["P", ".faceCounts"])
        else {
            return Err(format!(
                "[CHECK] Ogawa object '{obj_name}' has no PolyMesh geometry compound"
            ));
        };
        let geom_map = compound_child_map(data, geom_ref, &geom_names)?;
        let geom_body = ogawa_group_body(data, geom_ref)?.0;
        let prop_ref = |name: &str, legacy_idx: usize| -> Option<u64> {
            geom_map
                .get(name)
                .copied()
                .or_else(|| geom_body.get(legacy_idx).copied())
        };

        // Xform `.vals` samples by name — require `.inherits` alongside `.vals` so
        // UV/color GeomParam compounds inside `.geom` are never mistaken for an Xform.
        let mut xform_samples = Vec::new();
        if let Some((xf_ref, xf_names)) = find_compound_with_names(data, obj_ref, &[".vals", ".inherits"]) {
            if let Ok(map) = compound_child_map(data, xf_ref, &xf_names) {
                if let Some(&vals_ref) = map.get(".vals") {
                    if let Ok(vals_grp) = read_ogawa_group(data, vals_ref) {
                        for &sref in &vals_grp {
                            if sref == OGAWA_NIL_REF || sref & DATA_FLAG_BIT == 0 {
                                continue;
                            }
                            let raw = read_ogawa_data(data, sref)?;
                            if raw.len() == 16 + 128 {
                                let mut m = [0.0f64; 16];
                                for j in 0..16 {
                                    m[j] = f64::from_le_bytes(
                                        raw[16 + j * 8..16 + j * 8 + 8].try_into().unwrap(),
                                    );
                                }
                                if m.iter().all(|v| v.is_finite()) {
                                    xform_samples.push(m);
                                }
                            }
                        }
                    }
                }
            }
        }

        let read_vec3_samples = |grp: &[u64]| -> Result<Vec<Vec<[f32; 3]>>, String> {
            let mut out = Vec::new();
            for &r in &array_sample_refs(grp) {
                let raw = read_ogawa_data(data, r)?;
                if raw.len() < 16 {
                    return Err("Ogawa sample payload shorter than 16-byte header".into());
                }
                let payload = &raw[16..];
                let mut pts = Vec::with_capacity(payload.len() / 12);
                for ch in payload.chunks_exact(12) {
                    pts.push([
                        f32::from_le_bytes(ch[0..4].try_into().unwrap()),
                        f32::from_le_bytes(ch[4..8].try_into().unwrap()),
                        f32::from_le_bytes(ch[8..12].try_into().unwrap()),
                    ]);
                }
                out.push(pts);
            }
            Ok(out)
        };
        let read_i32_samples = |grp: &[u64]| -> Result<Vec<Vec<i32>>, String> {
            let mut out = Vec::new();
            for &r in &array_sample_refs(grp) {
                let raw = read_ogawa_data(data, r)?;
                if raw.len() < 16 {
                    return Err("Ogawa sample payload shorter than 16-byte header".into());
                }
                out.push(
                    raw[16..]
                        .chunks_exact(4)
                        .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
                        .collect(),
                );
            }
            Ok(out)
        };
        let read_i32_first = |grp: &[u64]| -> Result<Vec<i32>, String> {
            Ok(read_i32_samples(grp)?.into_iter().next().unwrap_or_default())
        };

        let p_grp = read_ogawa_group(
            data,
            prop_ref("P", 0).ok_or_else(|| {
                "[CHECK] Ogawa geometry compound has no P property".to_string()
            })?,
        )?;
        let point_samples = read_vec3_samples(&p_grp)?;
        let normal_samples = match prop_ref("N", 4) {
            Some(nref) => read_vec3_samples(&read_ogawa_group(data, nref)?)?,
            None => Vec::new(),
        };
        let face_count_samples = match prop_ref(".faceCounts", 1) {
            Some(fref) => read_i32_samples(&read_ogawa_group(data, fref)?)?,
            None => Vec::new(),
        };
        let mut face_index_samples = match prop_ref(".faceIndices", 2) {
            Some(fref) => read_i32_samples(&read_ogawa_group(data, fref)?)?,
            None => Vec::new(),
        };

        let read_uv_compound = |comp_ref: u64| -> Result<(Vec<Vec<[f32; 2]>>, Vec<i32>), String> {
            let mut uvs: Vec<Vec<[f32; 2]>> = Vec::new();
            let mut idxs: Vec<i32> = Vec::new();
            if let Ok((_, Some(uhdr))) = ogawa_group_body(data, comp_ref) {
                let unames = parse_property_header_names(&uhdr);
                if let Ok(umap) = compound_child_map(data, comp_ref, &unames) {
                    if let Some(&vref) = umap.get(".vals") {
                        let vgrp = read_ogawa_group(data, vref)?;
                        for &r in &array_sample_refs(&vgrp) {
                            let raw = read_ogawa_data(data, r)?;
                            if raw.len() < 16 {
                                return Err(
                                    "Ogawa sample payload shorter than 16-byte header".into()
                                );
                            }
                            uvs.push(
                                raw[16..]
                                    .chunks_exact(8)
                                    .map(|c| {
                                        [
                                            f32::from_le_bytes(c[0..4].try_into().unwrap()),
                                            f32::from_le_bytes(c[4..8].try_into().unwrap()),
                                        ]
                                    })
                                    .collect(),
                            );
                        }
                    }
                    if let Some(&iref) = umap.get(".indices") {
                        idxs = read_i32_first(&read_ogawa_group(data, iref)?)?;
                    }
                }
            }
            Ok((uvs, idxs))
        };

        // Face-varying UV GeomParam (`uv` compound: .vals + optional .indices),
        // plus any additional named UV GeomParam compounds (`F20`).
        let (uv_samples, mut uv_indices) = match geom_map.get("uv") {
            Some(&uv_ref) => read_uv_compound(uv_ref)?,
            None => (Vec::new(), Vec::new()),
        };
        let mut extra_uv_layers: Vec<(String, Vec<Vec<[f32; 2]>>, Vec<i32>)> = Vec::new();
        for gname in &geom_names {
            if matches!(
                gname.as_str(),
                "P" | ".faceCounts" | ".faceIndices" | ".selfBnds" | "N" | "uv" | ".velocities" | ".arbGeomParams" | ".userProperties"
            ) {
                continue;
            }
            if let Some(&cref) = geom_map.get(gname) {
                if cref != 0 && cref & DATA_FLAG_BIT == 0 {
                    if let Ok((vals, idxs)) = read_uv_compound(cref) {
                        if !vals.is_empty() {
                            extra_uv_layers.push((gname.clone(), vals, idxs));
                        }
                    }
                }
            }
        }

        // Color GeomParams from `.arbGeomParams` (direct Array property or `.vals`+`.indices` Compound).
        let mut color_layers: Vec<(String, Vec<Vec<[f32; 4]>>, Vec<i32>)> = Vec::new();
        let decode_color_samples = |grp: &[u64]| -> Result<Vec<Vec<[f32; 4]>>, String> {
            let mut out = Vec::new();
            for &r in &array_sample_refs(grp) {
                let raw = read_ogawa_data(data, r)?;
                if raw.len() < 16 {
                    continue;
                }
                let payload = &raw[16..];
                if !payload.is_empty() && payload.len() % 16 == 0 {
                    out.push(
                        payload
                            .chunks_exact(16)
                            .map(|c| {
                                [
                                    f32::from_le_bytes(c[0..4].try_into().unwrap()),
                                    f32::from_le_bytes(c[4..8].try_into().unwrap()),
                                    f32::from_le_bytes(c[8..12].try_into().unwrap()),
                                    f32::from_le_bytes(c[12..16].try_into().unwrap()),
                                ]
                            })
                            .collect(),
                    );
                } else if !payload.is_empty() && payload.len() % 12 == 0 {
                    out.push(
                        payload
                            .chunks_exact(12)
                            .map(|c| {
                                [
                                    f32::from_le_bytes(c[0..4].try_into().unwrap()),
                                    f32::from_le_bytes(c[4..8].try_into().unwrap()),
                                    f32::from_le_bytes(c[8..12].try_into().unwrap()),
                                    1.0,
                                ]
                            })
                            .collect(),
                    );
                }
            }
            Ok(out)
        };
        if let Some(&arb_ref) = geom_map.get(".arbGeomParams") {
            if arb_ref != 0 && arb_ref & DATA_FLAG_BIT == 0 {
                if let Ok((_, Some(ahdr))) = ogawa_group_body(data, arb_ref) {
                    let anames = parse_property_header_names(&ahdr);
                    if let Ok(amap) = compound_child_map(data, arb_ref, &anames) {
                        for aname in &anames {
                            let Some(&aref) = amap.get(aname) else { continue };
                            if aref == 0 || aref & DATA_FLAG_BIT != 0 {
                                continue;
                            }
                            if let Ok((_, Some(chdr))) = ogawa_group_body(data, aref) {
                                let cnames = parse_property_header_names(&chdr);
                                if let Ok(cmap) = compound_child_map(data, aref, &cnames) {
                                    if let Some(&vref) = cmap.get(".vals") {
                                        if let Ok(vgrp) = read_ogawa_group(data, vref) {
                                            let cols = decode_color_samples(&vgrp)?;
                                            let idxs = match cmap.get(".indices") {
                                                Some(&iref) => read_i32_first(&read_ogawa_group(data, iref)?)?,
                                                None => Vec::new(),
                                            };
                                            if !cols.is_empty() {
                                                color_layers.push((aname.clone(), cols, idxs));
                                            }
                                        }
                                    }
                                    continue;
                                }
                            }
                            if let Ok(cgrp) = read_ogawa_group(data, aref) {
                                let cols = decode_color_samples(&cgrp)?;
                                if !cols.is_empty() {
                                    color_layers.push((aname.clone(), cols, Vec::new()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Audit F3: Alembic stores clockwise winding; reverse each face
        // segment back to engine CCW (mirrors Blender abc_reader_mesh.cc).
        // UV indices are per-corner and reverse with their face segment.
        for (si, fidxs) in face_index_samples.iter_mut().enumerate() {
            let fcs = face_count_samples
                .get(si)
                .or_else(|| face_count_samples.first())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut off = 0usize;
            for &cnt in fcs {
                let c = cnt.max(0) as usize;
                if off + c <= fidxs.len() {
                    fidxs[off..off + c].reverse();
                }
                if si == 0 && off + c <= uv_indices.len() {
                    uv_indices[off..off + c].reverse();
                }
                if si == 0 {
                    for (_, _, eidxs) in &mut extra_uv_layers {
                        if off + c <= eidxs.len() {
                            eidxs[off..off + c].reverse();
                        }
                    }
                    for (_, _, cidxs) in &mut color_layers {
                        if off + c <= cidxs.len() {
                            cidxs[off..off + c].reverse();
                        }
                    }
                }
                off += c;
            }
        }
        let face_counts = face_count_samples.first().cloned().unwrap_or_default();
        let face_indices = face_index_samples.first().cloned().unwrap_or_default();

        parsed_objects.push(ParsedAlembicMesh {
            name: obj_name,
            xform_samples,
            point_samples,
            face_counts,
            face_indices,
            face_count_samples,
            face_index_samples,
            normal_samples,
            uv_samples,
            uv_indices,
            extra_uv_layers,
            color_layers,
        });
    }

    Ok(ParsedAlembicArchive {
        archive_version,
        file_version,
        metadata,
        sample_times_s: last_times,
        objects: parsed_objects,
    })
}

// ============================================================================
// USDA Animated Interchange Writer (`+ USD bila perlu`, M44)
// ============================================================================

/// Serializes animated objects to a Pixar USD ASCII (`.usda`) stage with `timeSamples`.
pub fn export_usda_animation(
    objects: &[AlembicObjectSample<'_>],
    opts: AlembicExportOptions,
) -> Result<String, String> {
    if objects.is_empty() {
        return Err("[CHECK] USD export requires at least one object".into());
    }
    let fps = opts.fps.max(1.0);
    let max_frames = objects
        .iter()
        .map(|o| o.mesh_frames.len().max(o.xform_frames.len()).max(1))
        .max()
        .unwrap_or(1);
    let mut s = String::with_capacity(4096);
    let mpu = if opts.meters_per_unit.is_finite() && opts.meters_per_unit > 0.0 {
        opts.meters_per_unit
    } else {
        1.0
    };
    s.push_str("#usda 1.0\n(\n");
    s.push_str(&format!("    upAxis = \"{}\"\n", if opts.yup { "Y" } else { "Z" }));
    s.push_str(&format!("    metersPerUnit = {mpu}\n"));
    s.push_str("    startTimeCode = 0\n");
    s.push_str(&format!("    endTimeCode = {}\n", max_frames.saturating_sub(1)));
    s.push_str(&format!("    timeCodesPerSecond = {fps:.3}\n)\n\n"));

    let sanitize = |raw: &str| -> String {
        raw.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
            .collect()
    };

    for obj in objects {
        if obj.mesh_frames.is_empty() {
            continue;
        }
        let m0 = obj.mesh_frames[0];
        let safe_name = sanitize(obj.name);
        s.push_str(&format!("def Xform \"{safe_name}\" {{\n"));
        if !obj.xform_frames.is_empty() {
            s.push_str("    uniform token[] xformOpOrder = [\"xformOp:transform\"]\n");
            s.push_str("    matrix4d xformOp:transform.timeSamples = {\n");
            for (fi, &xf) in obj.xform_frames.iter().enumerate() {
                let m = convert_xform_to_yup(xf, opts.yup);
                s.push_str(&format!(
                    "        {fi}: ( ({}, {}, {}, {}), ({}, {}, {}, {}), ({}, {}, {}, {}), ({}, {}, {}, {}) ),\n",
                    m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7],
                    m[8], m[9], m[10], m[11], m[12], m[13], m[14], m[15]
                ));
            }
            s.push_str("    }\n");
        }

        // Audit F8: emit Materials scope when materials are attached so rel material:binding resolves.
        let has_materials = !m0.materials.is_empty() || m0.faces.iter().any(|f| f.mat_id > 0);
        let mut mat_names: Vec<(u16, String)> = Vec::new();
        if has_materials {
            let mut used_ids: Vec<u16> = (0..m0.materials.len()).map(|i| i as u16).collect();
            for f in &m0.faces {
                if !used_ids.contains(&f.mat_id) {
                    used_ids.push(f.mat_id);
                }
            }
            s.push_str("    def Scope \"Materials\" {\n");
            for mid in used_ids {
                let m_opt = m0.materials.get(mid as usize);
                let raw_nm = m_opt
                    .map(|m| m.name.as_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("Material");
                let msafe = format!("{}_{mid}", sanitize(raw_nm));
                let (col, met, rgh) = m_opt
                    .map(|m| (m.color, m.metallic, m.roughness))
                    .unwrap_or(([0.78, 0.80, 0.84, 1.0], 0.0, 0.55));
                s.push_str(&format!(
                    "        def Material \"{msafe}\" {{\n            token outputs:surface.connect = </{safe_name}/Materials/{msafe}/PBRShader.outputs:surface>\n            def Shader \"PBRShader\" {{\n                uniform token info:id = \"UsdPreviewSurface\"\n                color3f inputs:diffuseColor = ({}, {}, {})\n                float inputs:metallic = {}\n                float inputs:roughness = {}\n                token outputs:surface\n            }}\n        }}\n",
                    col[0], col[1], col[2], met, rgh
                ));
                mat_names.push((mid, msafe));
            }
            s.push_str("    }\n");
        }

        s.push_str(&format!("    def Mesh \"{safe_name}Shape\" {{\n"));
        let fc: Vec<String> = m0.faces.iter().map(|f| f.verts.len().to_string()).collect();
        let fi: Vec<String> = m0
            .faces
            .iter()
            .flat_map(|f| f.verts.iter().map(|v| v.to_string()))
            .collect();
        s.push_str(&format!("        int[] faceVertexCounts = [{}]\n", fc.join(", ")));
        s.push_str(&format!("        int[] faceVertexIndices = [{}]\n", fi.join(", ")));
        // Audit F8: full precision points (never fixed {:.6} truncation).
        s.push_str("        point3f[] points.timeSamples = {\n");
        for (fi_idx, fm) in obj.mesh_frames.iter().enumerate() {
            let pts: Vec<String> = fm
                .verts
                .iter()
                .map(|p| {
                    let q = to_alembic_pt([p.x, p.y, p.z], opts.yup);
                    format!("({}, {}, {})", q[0], q[1], q[2])
                })
                .collect();
            s.push_str(&format!("            {fi_idx}: [{}],\n", pts.join(", ")));
        }
        s.push_str("        }\n");

        // Audit F6 + F8: face-varying normals preserving per-corner split normals cleanly.
        let frame_fvr_normals = |fm: &PolyMesh| -> Vec<String> {
            let has_vn = fm.vertex_normals.len() == fm.verts.len() && !fm.vertex_normals.is_empty();
            let mut out = Vec::new();
            for (f_i, f) in fm.faces.iter().enumerate() {
                let fn_ = fm.face_normal(f_i);
                let has_cn = f.corner_normals.len() == f.verts.len();
                for (k, &vi) in f.verts.iter().enumerate() {
                    let raw = if has_cn {
                        f.corner_normals[k]
                    } else if has_vn {
                        fm.vertex_normals[vi]
                    } else {
                        fn_
                    };
                    let q = to_alembic_dir([raw.x, raw.y, raw.z], opts.yup);
                    out.push(format!("({}, {}, {})", q[0], q[1], q[2]));
                }
            }
            out
        };
        if obj.mesh_frames.len() == 1 {
            let nrms = frame_fvr_normals(m0);
            s.push_str(&format!(
                "        normal3f[] primvars:normals = [{}] (\n            interpolation = \"faceVarying\"\n        )\n",
                nrms.join(", ")
            ));
        } else {
            s.push_str("        normal3f[] primvars:normals.timeSamples = {\n");
            for (fi_idx, fm) in obj.mesh_frames.iter().enumerate() {
                let nrms = frame_fvr_normals(fm);
                s.push_str(&format!("            {fi_idx}: [{}],\n", nrms.join(", ")));
            }
            s.push_str("        } (\n            interpolation = \"faceVarying\"\n        )\n");
        }

        // Audit F20: primary `primvars:st` + named `uv_layers`.
        let mut emitted_primary_uv = false;
        if m0.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len()) {
            let st_vals: Vec<String> = m0
                .faces
                .iter()
                .flat_map(|f| f.uvs.iter().map(|uv| format!("({}, {})", uv[0], uv[1])))
                .collect();
            s.push_str(&format!(
                "        texCoord2f[] primvars:st = [{}] (\n            interpolation = \"faceVarying\"\n        )\n",
                st_vals.join(", ")
            ));
            emitted_primary_uv = true;
        }
        for (lname, per_face) in &m0.uv_layers {
            if per_face.len() == m0.faces.len()
                && per_face.iter().zip(&m0.faces).all(|(u, f)| u.len() == f.verts.len())
            {
                let uv_vals: Vec<String> = per_face
                    .iter()
                    .flat_map(|fu| fu.iter().map(|uv| format!("({}, {})", uv[0], uv[1])))
                    .collect();
                let is_act_dup = emitted_primary_uv
                    && m0.active_uv_layer.as_deref() == Some(lname.as_str());
                if !emitted_primary_uv {
                    s.push_str(&format!(
                        "        texCoord2f[] primvars:st = [{}] (\n            interpolation = \"faceVarying\"\n        )\n",
                        uv_vals.join(", ")
                    ));
                    emitted_primary_uv = true;
                }
                if !is_act_dup && lname != "st" {
                    let safe_uv = sanitize(lname);
                    s.push_str(&format!(
                        "        texCoord2f[] primvars:{safe_uv} = [{}] (\n            interpolation = \"faceVarying\"\n        )\n",
                        uv_vals.join(", ")
                    ));
                }
            }
        }

        // Audit F22: `primvars:displayColor` (`faceVarying`).
        if m0.faces.iter().all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len()) {
            let cols: Vec<String> = m0
                .faces
                .iter()
                .flat_map(|f| f.colors.iter().map(|c| format!("({}, {}, {})", c[0], c[1], c[2])))
                .collect();
            s.push_str(&format!(
                "        color3f[] primvars:displayColor = [{}] (\n            interpolation = \"faceVarying\"\n        )\n",
                cols.join(", ")
            ));
        }

        // Audit F8: SubD edge creases when present.
        if !m0.edge_creases.is_empty() {
            let mut c_idx = Vec::with_capacity(m0.edge_creases.len() * 2);
            let mut c_len = Vec::with_capacity(m0.edge_creases.len());
            let mut c_shp = Vec::with_capacity(m0.edge_creases.len());
            for (&(a, b), &w) in &m0.edge_creases {
                c_idx.push(a.to_string());
                c_idx.push(b.to_string());
                c_len.push("2".to_string());
                c_shp.push(format!("{}", w * 10.0));
            }
            s.push_str(&format!("        int[] creaseIndices = [{}]\n", c_idx.join(", ")));
            s.push_str(&format!("        int[] creaseLengths = [{}]\n", c_len.join(", ")));
            s.push_str(&format!("        float[] creaseSharpnesses = [{}]\n", c_shp.join(", ")));
        }

        if let Some((_, first_msafe)) = mat_names.first() {
            s.push_str(&format!(
                "        rel material:binding = </{safe_name}/Materials/{first_msafe}>\n"
            ));
        }
        if mat_names.len() > 1 {
            for (mid, msafe) in &mat_names {
                let face_ids: Vec<String> = m0
                    .faces
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.mat_id == *mid)
                    .map(|(i, _)| i.to_string())
                    .collect();
                if !face_ids.is_empty() {
                    s.push_str(&format!(
                        "        def GeomSubset \"Mat_{mid}\" {{\n            uniform token elementType = \"face\"\n            uniform token familyName = \"materialBind\"\n            int[] indices = [{}]\n            rel material:binding = </{safe_name}/Materials/{msafe}>\n        }}\n",
                        face_ids.join(", ")
                    ));
                }
            }
        }
        s.push_str("    }\n}\n");
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives;

    #[test]
    fn ogawa_blender_fixture_reads_by_name_with_uvs() {
        // Audit F12 regression: genuine Blender 5.3.1 Alembic export
        // (cube size 2) — kTop props-first layout, hint-u8 property
        // headers, nil-terminated array samples, `uv` GeomParam with
        // .vals/.indices, face-varying normals. The positional reader
        // previously read the UV group as normals (garbled) or failed.
        let bytes = include_bytes!("test_fixtures/blender_cube.abc");
        let archive = read_alembic_ogawa_bytes(bytes).unwrap();
        assert_eq!(archive.objects.len(), 1, "one top object expected");
        let obj = &archive.objects[0];
        assert_eq!(obj.name, "Cube");
        assert_eq!(obj.point_samples.len(), 1);
        assert_eq!(obj.point_samples[0].len(), 8, "cube has 8 points");
        for p in &obj.point_samples[0] {
            for c in p {
                assert!((*c - 1.0).abs() < 1e-6 || (*c + 1.0).abs() < 1e-6, "point {p:?}");
            }
        }
        assert_eq!(obj.face_counts, vec![4, 4, 4, 4, 4, 4]);
        assert_eq!(obj.face_indices.len(), 24);
        assert!(
            obj.face_indices.iter().all(|&i| (0..8).contains(&i)),
            "indices in range: {:?}",
            obj.face_indices
        );
        // Face-varying normals: 24 corners.
        assert_eq!(obj.normal_samples.len(), 1);
        assert_eq!(obj.normal_samples[0].len(), 24, "fvr normals per corner");
        // UV GeomParam present with remap indices.
        assert_eq!(obj.uv_samples.len(), 1, "uv sample present");
        assert!(!obj.uv_samples[0].is_empty(), "uv values present");
        assert_eq!(obj.uv_indices.len(), 24, "uv indices per corner");
        assert!(
            obj.uv_indices
                .iter()
                .all(|&i| i >= 0 && (i as usize) < obj.uv_samples[0].len()),
            "uv indices in range: {:?}",
            obj.uv_indices
        );
    }

    #[test]
    fn ogawa_corrupt_group_count_errors_without_panic() {
        // Audit F27 regression: a group header claiming u64::MAX entries
        // must Err via the bounds check, never capacity-overflow abort.
        let mut data = Vec::new();
        data.extend_from_slice(&OGAWA_MAGIC);
        data.push(0u8);
        data.extend_from_slice(&OGAWA_VERSION);
        data.extend_from_slice(&16u64.to_le_bytes()); // root group at 16
        data.extend_from_slice(&u64::MAX.to_le_bytes()); // bogus entry count
        assert!(read_alembic_ogawa_bytes(&data).is_err());
    }

    #[test]
    fn ogawa_timesampling_huge_count_errors_without_abort() {
        // Audit REG-N4 regression: a TimeSampling count of u32::MAX must
        // Err via the payload bound, never attempt a ~34GB allocation.
        fn push_data(buf: &mut Vec<u8>, payload: &[u8]) -> u64 {
            let off = buf.len() as u64;
            buf.extend_from_slice(&(payload.len() as u64).to_le_bytes());
            buf.extend_from_slice(payload);
            off | DATA_FLAG_BIT
        }
        fn push_group(buf: &mut Vec<u8>, refs: &[u64]) -> u64 {
            let off = buf.len() as u64;
            buf.extend_from_slice(&(refs.len() as u64).to_le_bytes());
            for r in refs {
                buf.extend_from_slice(&r.to_le_bytes());
            }
            off
        }
        let mut buf = Vec::new();
        buf.extend_from_slice(&OGAWA_MAGIC);
        buf.push(0u8);
        buf.extend_from_slice(&OGAWA_VERSION);
        buf.extend_from_slice(&0u64.to_le_bytes()); // root_off placeholder
        let c0 = push_data(&mut buf, &0i32.to_le_bytes());
        let c1 = push_data(&mut buf, &10_000i32.to_le_bytes());
        let meta = push_data(&mut buf, b"");
        let mut ts_payload = vec![0u8; 12];
        ts_payload.extend_from_slice(&u32::MAX.to_le_bytes());
        let ts = push_data(&mut buf, &ts_payload);
        let ktop = push_group(&mut buf, &[]);
        let extra = push_data(&mut buf, b"");
        let root_off = push_group(&mut buf, &[c0, c1, ktop, meta, ts, extra]);
        buf[8..16].copy_from_slice(&root_off.to_le_bytes());
        assert!(read_alembic_ogawa_bytes(&buf).is_err());
    }

    #[test]
    fn alembic_ogawa_and_usda_animated_export_roundtrips_frames_and_transforms() {
        let m0 = primitives::make_box(1.0, 1.0, 1.0, 0);
        let mut m1 = m0.clone();
        m1.translate(crate::math::Vec3::new(0.0, 0.0, 0.5));
        let mut m2 = m0.clone();
        m2.translate(crate::math::Vec3::new(0.0, 0.0, 1.0));

        let xf0 = identity_mat4_f64();
        let mut xf1 = identity_mat4_f64();
        xf1[12] = 0.5;
        let mut xf2 = identity_mat4_f64();
        xf2[12] = 1.0;

        let obj = AlembicObjectSample {
            name: "animated_crate",
            xform_frames: vec![xf0, xf1, xf2],
            mesh_frames: vec![&m0, &m1, &m2],
        };
        let opts = AlembicExportOptions {
            fps: 24.0,
            start_time_s: 0.0,
            yup: true,
            meters_per_unit: 1.0,
        };
        let abc_bytes = write_alembic_ogawa_bytes(&[obj.clone()], opts).expect("encode .abc");
        assert_eq!(&abc_bytes[0..5], b"Ogawa");
        assert_eq!(abc_bytes[5], 0xFF);
        assert_eq!(&abc_bytes[6..8], &[0, 1]);

        let parsed = read_alembic_ogawa_bytes(&abc_bytes).expect("parse .abc");
        assert_eq!(parsed.archive_version, 0);
        assert!(parsed.file_version >= 10000);
        assert_eq!(parsed.sample_times_s.len(), 3);
        assert!((parsed.sample_times_s[2] - 2.0 / 24.0).abs() < 1e-6);
        assert_eq!(parsed.objects.len(), 1);
        let po = &parsed.objects[0];
        assert_eq!(po.name, "animated_crate");
        assert_eq!(po.xform_samples.len(), 3);
        assert!((po.xform_samples[2][12] - 1.0).abs() < 1e-6);
        assert_eq!(po.point_samples.len(), 3);
        assert_eq!(po.face_counts.len(), m0.faces.len());
        // Z-up +1.0m offset converts to Y-up +1.0m in frame 2
        assert!((po.point_samples[2][0][1] - po.point_samples[0][0][1] - 1.0).abs() < 1e-4);

        let usda = export_usda_animation(&[obj], opts).expect("encode .usda");
        assert!(usda.contains("#usda 1.0"));
        assert!(usda.contains("points.timeSamples"));
        assert!(usda.contains("xformOp:transform.timeSamples"));
        assert!(usda.contains("primvars:normals"));
    }

    #[test]
    fn f6_f8_f20_f22_f25_alembic_and_usda_export_full_fidelity() {
        let mut m = primitives::make_box_ex(1.0, 1.0, 1.0, true, 1).unwrap();
        m.materials.push(crate::mesh::Material {
            name: "Copper".into(),
            color: [0.9, 0.45, 0.2, 1.0],
            metallic: 1.0,
            roughness: 0.25,
            ..Default::default()
        });
        m.faces[0].mat_id = 0;
        let base_uvs: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
        let lm_uvs: Vec<Vec<[f32; 2]>> = m
            .faces
            .iter()
            .map(|f| vec![[0.125, 0.875]; f.verts.len()])
            .collect();
        m.uv_layers.insert("UVMap".into(), base_uvs);
        m.uv_layers.insert("LightMap".into(), lm_uvs);
        m.active_uv_layer = Some("UVMap".into());
        for f in &mut m.faces {
            f.colors = vec![[0.3, 0.6, 0.9, 1.0]; f.verts.len()];
        }
        m.faces[0].corner_normals = vec![
            crate::math::Vec3::new(0.0, 0.0, -1.0),
            crate::math::Vec3::new(0.6, 0.0, -0.8).normalized(),
            crate::math::Vec3::new(0.0, 0.0, -1.0),
            crate::math::Vec3::new(0.0, 0.0, -1.0),
        ];
        m.edge_creases.insert((0, 1), 0.75);

        let obj = AlembicObjectSample {
            name: "hero",
            xform_frames: vec![identity_mat4_f64()],
            mesh_frames: vec![&m],
        };
        let opts = AlembicExportOptions {
            meters_per_unit: 0.01,
            ..Default::default()
        };

        // Alembic binary preserves face-varying split normals + primary & extra named UV layers
        let abc = write_alembic_ogawa_bytes(&[obj.clone()], opts).unwrap();
        let parsed = read_alembic_ogawa_bytes(&abc).unwrap();
        let po = &parsed.objects[0];
        assert_eq!(po.normal_samples[0].len(), 24, "fvr normals must match 24 corners");
        assert_eq!(po.uv_samples[0].len(), 24);
        assert!(
            po.extra_uv_layers.iter().any(|(nm, vals, _)| nm == "LightMap" && !vals[0].is_empty()),
            "expected extra LightMap UV layer: {:?}",
            po.extra_uv_layers.iter().map(|e| &e.0).collect::<Vec<_>>()
        );

        // USDA emits metersPerUnit, normals, st + LightMap, displayColor, creases, and Materials
        let usda = export_usda_animation(&[obj], opts).unwrap();
        assert!(usda.contains("metersPerUnit = 0.01"));
        assert!(usda.contains("primvars:normals"));
        assert!(usda.contains("primvars:st"));
        assert!(usda.contains("primvars:LightMap"));
        assert!(usda.contains("primvars:displayColor"));
        assert!(usda.contains("creaseSharpnesses = [7.5]"));
        assert!(usda.contains("def Material \"Copper_0\""));
    }
}
