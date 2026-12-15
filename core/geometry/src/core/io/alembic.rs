//! Native Animation Interchange Exporters: Alembic Ogawa (`.abc`) & USD ASCII (`.usda`)
//! (`geometry::core::io::alembic`, roadmap M44).
//!
//! Writes uncompressed, little-endian Ogawa `.abc` archives (`"Ogawa\xFF\x00\x01"`) containing:
//! - Archive header, global metadata, `TimeSampling` table (`fps`, frame count, seconds per sample)
//! - Object DAG (`kTop` -> `AbcGeom_Xform_v3` transform nodes -> `AbcGeom_PolyMesh_v1` shapes)
//! - Per-frame animated `Xform` `4x4` `f64` matrices, deforming `PolyMesh` `P` vertex positions,
//!   `faceVertexCounts`, `faceVertexIndices`, `.selfBnds`, optional normals `N`, and `uv`
//! - Companion roundtrip Ogawa parser (`read_alembic_ogawa_bytes`) and time-sampled `.usda` writer.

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
}

impl Default for AlembicExportOptions {
    fn default() -> Self {
        Self {
            fps: 24.0,
            start_time_s: 0.0,
            yup: true,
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
    pub normal_samples: Vec<Vec<[f32; 3]>>,
    /// Face-varying UV values from the `uv` GeomParam (audit F12);
    /// empty when the file carries no UV param.
    pub uv_samples: Vec<Vec<[f32; 2]>>,
    /// Optional `.indices` remap for `uv_samples` (empty = direct
    /// per-corner order). Stored aligned with the (winding-reversed)
    /// `face_indices` corner order.
    pub uv_indices: Vec<i32>,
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
    // size_hint = 2 => u32 lengths/indices (`INT_BASED_ON_SIZE_HINT`)
    let mut info: u32 = (prop_type as u32) & 0x3;
    info |= (2u32 & 0x3) << 2;
    info |= ((pod as u32) & 0xF) << 4;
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
        out.extend_from_slice(&time_sampling_idx.to_le_bytes());
        out.extend_from_slice(&num_samples.to_le_bytes());
        if !first_zero {
            out.extend_from_slice(&1u32.to_le_bytes()); // first_changed_index
            out.extend_from_slice(&(num_samples.saturating_sub(1)).to_le_bytes()); // last_changed_index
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

fn write_array_property_samples(ogawa: &mut OgawaBuilder, samples: &[Vec<u8>], counts: &[u64]) -> u64 {
    let mut children = Vec::with_capacity(samples.len() * 2);
    for (s_bytes, &elem_cnt) in samples.iter().zip(counts.iter()) {
        let data_ref = ogawa.write_hashed_data(s_bytes);
        let dim_ref = ogawa.write_data(&elem_cnt.to_le_bytes());
        children.push(data_ref);
        children.push(dim_ref);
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
                .map(|p| to_alembic_pt([p.x, p.y, p.z], opts.yup))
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

            let nrms = compute_mesh_vertex_normals(frame_mesh, opts.yup);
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
            "",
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
            "",
        );
        encode_property_header(
            &mut geom_hdr,
            PropType::Array,
            PodType::Float32,
            3,
            n_mesh_samples,
            mesh_ts_idx,
            "N",
            "interpretation=normal",
        );
        let geom_hdr_ref = ogawa.write_data(&geom_hdr);
        let geom_compound_grp =
            ogawa.write_group(&[p_grp, fc_grp, fi_grp, bnds_grp, n_grp, geom_hdr_ref]);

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
            "schema=AbcGeom_PolyMesh_v1;schemaObjTitle=AbcGeom_PolyMesh_v1:.geom",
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
            .map(|&m| pack_f64_slice(&convert_xform_to_yup(m, opts.yup)))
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
            "schema=AbcGeom_PolyMesh_v1;schemaObjTitle=AbcGeom_PolyMesh_v1:.geom",
        );
        let xf_children_hdr_ref = ogawa.write_data(&xf_children_hdrs);
        let xf_obj_grp = ogawa.write_group(&[shape_obj_grp, xf_props_grp, xf_children_hdr_ref]);
        top_child_groups.push(xf_obj_grp);

        encode_object_header(
            &mut top_obj_headers,
            obj.name,
            "schema=AbcGeom_Xform_v3;schemaObjTitle=AbcGeom_Xform_v3:.xform",
        );
    }

    // kTop Object Group: [child Xform objects..., top .prop, child ObjectHeaders]
    let top_props_hdr_ref = ogawa.write_data(&[]);
    let top_props_grp = ogawa.write_group(&[top_props_hdr_ref]);
    let top_obj_hdr_ref = ogawa.write_data(&top_obj_headers);
    let mut ktop_children = top_child_groups;
    ktop_children.push(top_props_grp);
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
        let changed = (info >> 9) & 1 == 1;
        let first_zero = (info >> 11) & 1 == 1;
        let meta_idx = (info >> 20) & 0xFF;
        if ptype != 0 {
            read_sized(hdr, &mut cur, width);
            read_sized(hdr, &mut cur, width);
            if changed && !first_zero {
                read_sized(hdr, &mut cur, width);
                read_sized(hdr, &mut cur, width);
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
        } else if hdr.len() - cur >= 32 {
            cur += 32; // object guid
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
    let mut selected: Vec<(String, u64)> = Vec::new();
    for &cref in ktop_body {
        if cref == 0 || cref & DATA_FLAG_BIT != 0 {
            continue;
        }
        if let Ok((_, Some(hdr))) = ogawa_group_body(data, cref) {
            let own = parse_object_header_names(&hdr);
            if let Some(nm) = own.first() {
                if top_names.iter().any(|t| t == nm) {
                    selected.push((nm.clone(), cref));
                }
            }
        }
    }
    if selected.len() != top_names.len() || top_names.is_empty() {
        let n = ktop_body.len().saturating_sub(1);
        selected = (0..n)
            .map(|i| {
                (
                    top_names.get(i).cloned().unwrap_or_default(),
                    ktop_body[i],
                )
            })
            .collect();
    }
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

        // Xform `.vals` samples by name (optional; absent = identity).
        let mut xform_samples = Vec::new();
        if let Some((xf_ref, xf_names)) = find_compound_with_names(data, obj_ref, &[".vals"]) {
            if let Ok(map) = compound_child_map(data, xf_ref, &xf_names) {
                if let Some(&vals_ref) = map.get(".vals") {
                    if let Ok(vals_grp) = read_ogawa_group(data, vals_ref) {
                        for &sref in &vals_grp {
                            if sref == OGAWA_NIL_REF || sref & DATA_FLAG_BIT == 0 {
                                continue;
                            }
                            let raw = read_ogawa_data(data, sref)?;
                            if raw.len() >= 16 + 128 {
                                let mut m = [0.0f64; 16];
                                for j in 0..16 {
                                    m[j] = f64::from_le_bytes(
                                        raw[16 + j * 8..16 + j * 8 + 8].try_into().unwrap(),
                                    );
                                }
                                xform_samples.push(m);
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
        let read_i32_first = |grp: &[u64]| -> Result<Vec<i32>, String> {
            let Some(&r) = grp
                .iter()
                .find(|&&r| r != OGAWA_NIL_REF && r & DATA_FLAG_BIT != 0)
            else {
                return Ok(Vec::new());
            };
            let raw = read_ogawa_data(data, r)?;
            if raw.len() < 16 {
                return Err("Ogawa sample payload shorter than 16-byte header".into());
            }
            Ok(raw[16..]
                .chunks_exact(4)
                .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
                .collect())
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
        let face_counts = match prop_ref(".faceCounts", 1) {
            Some(fref) => read_i32_first(&read_ogawa_group(data, fref)?)?,
            None => Vec::new(),
        };
        let mut face_indices = match prop_ref(".faceIndices", 2) {
            Some(fref) => read_i32_first(&read_ogawa_group(data, fref)?)?,
            None => Vec::new(),
        };

        // Face-varying UV GeomParam (`uv` compound: .vals + optional
        // .indices), located by name in the geometry compound.
        let mut uv_samples: Vec<Vec<[f32; 2]>> = Vec::new();
        let mut uv_indices: Vec<i32> = Vec::new();
        if let Some(&uv_ref) = geom_map.get("uv") {
            if let Ok((_, Some(uhdr))) = ogawa_group_body(data, uv_ref) {
                let unames = parse_property_header_names(&uhdr);
                if let Ok(umap) = compound_child_map(data, uv_ref, &unames) {
                    if let Some(&vref) = umap.get(".vals") {
                        let vgrp = read_ogawa_group(data, vref)?;
                        for &r in &array_sample_refs(&vgrp) {
                            let raw = read_ogawa_data(data, r)?;
                            if raw.len() < 16 {
                                return Err(
                                    "Ogawa sample payload shorter than 16-byte header".into()
                                );
                            }
                            uv_samples.push(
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
                        uv_indices = read_i32_first(&read_ogawa_group(data, iref)?)?;
                    }
                }
            }
        }

        // Audit F3: Alembic stores clockwise winding; reverse each face
        // segment back to engine CCW (mirrors Blender abc_reader_mesh.cc).
        // UV indices are per-corner and reverse with their face segment.
        {
            let mut off = 0usize;
            for &cnt in &face_counts {
                let c = cnt.max(0) as usize;
                if off + c <= face_indices.len() {
                    face_indices[off..off + c].reverse();
                }
                if off + c <= uv_indices.len() {
                    uv_indices[off..off + c].reverse();
                }
                off += c;
            }
        }

        parsed_objects.push(ParsedAlembicMesh {
            name: obj_name,
            xform_samples,
            point_samples,
            face_counts,
            face_indices,
            normal_samples,
            uv_samples,
            uv_indices,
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
    s.push_str("#usda 1.0\n(\n");
    s.push_str(&format!("    upAxis = \"{}\"\n", if opts.yup { "Y" } else { "Z" }));
    s.push_str("    metersPerUnit = 1\n");
    s.push_str("    startTimeCode = 0\n");
    s.push_str(&format!("    endTimeCode = {}\n", max_frames.saturating_sub(1)));
    s.push_str(&format!("    timeCodesPerSecond = {fps:.3}\n)\n\n"));

    for obj in objects {
        if obj.mesh_frames.is_empty() {
            continue;
        }
        let m0 = obj.mesh_frames[0];
        let safe_name: String = obj
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
            .collect();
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
        s.push_str(&format!("    def Mesh \"{safe_name}Shape\" {{\n"));
        let fc: Vec<String> = m0.faces.iter().map(|f| f.verts.len().to_string()).collect();
        let fi: Vec<String> = m0
            .faces
            .iter()
            .flat_map(|f| f.verts.iter().map(|v| v.to_string()))
            .collect();
        s.push_str(&format!("        int[] faceVertexCounts = [{}]\n", fc.join(", ")));
        s.push_str(&format!("        int[] faceVertexIndices = [{}]\n", fi.join(", ")));
        s.push_str("        point3f[] points.timeSamples = {\n");
        for (fi, fm) in obj.mesh_frames.iter().enumerate() {
            let pts: Vec<String> = fm
                .verts
                .iter()
                .map(|p| {
                    let q = to_alembic_pt([p.x, p.y, p.z], opts.yup);
                    format!("({:.6}, {:.6}, {:.6})", q[0], q[1], q[2])
                })
                .collect();
            s.push_str(&format!("            {fi}: [{}],\n", pts.join(", ")));
        }
        s.push_str("        }\n    }\n}\n");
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
    }
}
