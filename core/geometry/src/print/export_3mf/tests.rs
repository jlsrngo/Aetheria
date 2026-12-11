use super::*;
use crate::core::primitives::make_box;
use crate::core::{Material, PolyMesh, Scene};
use crate::print::profiles::{get_material, get_printer};
use super::deflate::{CL_ORDER, DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};
use crate::core::math::Vec3;
use crate::print::PrintError;
use std::collections::BTreeMap;
use std::fmt::Write as _;

// ------------------------------------------------------------------------
// Pure-Rust RFC-1951 Inflate + ZIP Parser for Independent Test Verification
// ------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bitbuf: u64,
    bitcnt: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bitbuf: 0,
            bitcnt: 0,
        }
    }

    fn ensure(&mut self, n: u8) {
        while self.bitcnt < n && self.byte_pos < self.data.len() {
            self.bitbuf |= u64::from(self.data[self.byte_pos]) << self.bitcnt;
            self.byte_pos += 1;
            self.bitcnt += 8;
        }
    }

    fn read_bits(&mut self, n: u8) -> u32 {
        if n == 0 {
            return 0;
        }
        self.ensure(n);
        assert!(self.bitcnt >= n, "unexpected EOF in deflate stream");
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let v = (self.bitbuf as u32) & mask;
        self.bitbuf >>= n;
        self.bitcnt -= n;
        v
    }

    fn align_byte(&mut self) {
        let skip = self.bitcnt % 8;
        if skip > 0 {
            self.bitbuf >>= skip;
            self.bitcnt -= skip;
        }
    }

    fn read_u16_aligned(&mut self) -> u16 {
        let lo = self.read_bits(8) as u8;
        let hi = self.read_bits(8) as u8;
        u16::from_le_bytes([lo, hi])
    }
}

struct HuffTree {
    table: BTreeMap<(u8, u16), usize>,
    max_len: u8,
}

impl HuffTree {
    fn from_lengths(lens: &[u8]) -> Self {
        let max_len = *lens.iter().max().unwrap_or(&0);
        let mut bl_count = vec![0u32; usize::from(max_len) + 1];
        for &l in lens {
            if l > 0 {
                bl_count[usize::from(l)] += 1;
            }
        }
        let mut code = 0u32;
        let mut next_code = vec![0u32; usize::from(max_len) + 1];
        for bits in 1..=usize::from(max_len) {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }
        let mut table = BTreeMap::new();
        for (sym, &l) in lens.iter().enumerate() {
            if l > 0 {
                let c = next_code[usize::from(l)] as u16;
                next_code[usize::from(l)] += 1;
                table.insert((l, c), sym);
            }
        }
        Self { table, max_len }
    }

    fn decode(&self, r: &mut BitReader<'_>) -> usize {
        let mut code = 0u16;
        for len in 1..=self.max_len {
            code = (code << 1) | (r.read_bits(1) as u16);
            if let Some(&sym) = self.table.get(&(len, code)) {
                return sym;
            }
        }
        panic!("invalid Huffman symbol in deflate stream");
    }
}

pub(crate) fn inflate_rfc1951(comp: &[u8]) -> Vec<u8> {
    let mut r = BitReader::new(comp);
    let mut out = Vec::new();
    loop {
        let bfinal = r.read_bits(1);
        let btype = r.read_bits(2);
        match btype {
            0 => {
                r.align_byte();
                let len = r.read_u16_aligned();
                let nlen = r.read_u16_aligned();
                assert_eq!(len, !nlen, "stored block len/nlen mismatch");
                for _ in 0..len {
                    out.push(r.read_bits(8) as u8);
                }
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    let mut ll = vec![0u8; 288];
                    for b in &mut ll[0..=143] {
                        *b = 8;
                    }
                    for b in &mut ll[144..=255] {
                        *b = 9;
                    }
                    for b in &mut ll[256..=279] {
                        *b = 7;
                    }
                    for b in &mut ll[280..=287] {
                        *b = 8;
                    }
                    let dl = vec![5u8; 32];
                    (HuffTree::from_lengths(&ll), HuffTree::from_lengths(&dl))
                } else {
                    let hlit = r.read_bits(5) as usize + 257;
                    let hdist = r.read_bits(5) as usize + 1;
                    let hclen = r.read_bits(4) as usize + 4;
                    let mut cl_lens = [0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = r.read_bits(3) as u8;
                    }
                    let cl_tree = HuffTree::from_lengths(&cl_lens);
                    let total = hlit + hdist;
                    let mut combined = Vec::with_capacity(total);
                    while combined.len() < total {
                        let sym = cl_tree.decode(&mut r);
                        match sym {
                            0..=15 => combined.push(sym as u8),
                            16 => {
                                let prev = *combined.last().expect("code 16 at start");
                                let rep = r.read_bits(2) as usize + 3;
                                combined.resize(combined.len() + rep, prev);
                            }
                            17 => {
                                let rep = r.read_bits(3) as usize + 3;
                                combined.resize(combined.len() + rep, 0);
                            }
                            18 => {
                                let rep = r.read_bits(7) as usize + 11;
                                combined.resize(combined.len() + rep, 0);
                            }
                            _ => unreachable!(),
                        }
                    }
                    (
                        HuffTree::from_lengths(&combined[..hlit]),
                        HuffTree::from_lengths(&combined[hlit..]),
                    )
                };

                loop {
                    let sym = lit_tree.decode(&mut r);
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let li = sym - 257;
                        let len = usize::from(LEN_BASE[li]) + r.read_bits(LEN_EXTRA[li]) as usize;
                        let dsym = dist_tree.decode(&mut r);
                        let dist =
                            usize::from(DIST_BASE[dsym]) + r.read_bits(DIST_EXTRA[dsym]) as usize;
                        for _ in 0..len {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            other => panic!("invalid deflate BTYPE {other}"),
        }
        if bfinal == 1 {
            break;
        }
    }
    out
}

struct ZipEntry {
    name: String,
    method: u16,
    dos_date: u16,
    crc: u32,
    comp_size: u32,
    uncomp_size: u32,
    data: Vec<u8>,
}

fn parse_and_verify_zip(zip: &[u8]) -> BTreeMap<String, ZipEntry> {
    let eocd_off = zip
        .windows(4)
        .rposition(|w| w == 0x0605_4B50u32.to_le_bytes())
        .expect("missing EOCD");
    let entries_total = u16::from_le_bytes([zip[eocd_off + 10], zip[eocd_off + 11]]) as usize;
    let cd_off = u32::from_le_bytes(zip[eocd_off + 16..eocd_off + 20].try_into().unwrap()) as usize;

    let mut map = BTreeMap::new();
    let mut p = cd_off;
    for _ in 0..entries_total {
        assert_eq!(&zip[p..p + 4], &0x0201_4B50u32.to_le_bytes());
        let method = u16::from_le_bytes([zip[p + 10], zip[p + 11]]);
        let dos_date = u16::from_le_bytes([zip[p + 14], zip[p + 15]]);
        let crc = u32::from_le_bytes(zip[p + 16..p + 20].try_into().unwrap());
        let comp_size = u32::from_le_bytes(zip[p + 20..p + 24].try_into().unwrap());
        let uncomp_size = u32::from_le_bytes(zip[p + 24..p + 28].try_into().unwrap());
        let name_len = u16::from_le_bytes([zip[p + 28], zip[p + 29]]) as usize;
        let extra_len = u16::from_le_bytes([zip[p + 30], zip[p + 31]]) as usize;
        let comment_len = u16::from_le_bytes([zip[p + 32], zip[p + 33]]) as usize;
        let lfh_off = u32::from_le_bytes(zip[p + 42..p + 46].try_into().unwrap()) as usize;
        let name = String::from_utf8(zip[p + 46..p + 46 + name_len].to_vec()).unwrap();
        p += 46 + name_len + extra_len + comment_len;

        assert_eq!(&zip[lfh_off..lfh_off + 4], &0x0403_4B50u32.to_le_bytes());
        let l_method = u16::from_le_bytes([zip[lfh_off + 8], zip[lfh_off + 9]]);
        let l_name_len = u16::from_le_bytes([zip[lfh_off + 26], zip[lfh_off + 27]]) as usize;
        let l_extra_len = u16::from_le_bytes([zip[lfh_off + 28], zip[lfh_off + 29]]) as usize;
        assert_eq!(l_method, method);

        let data_start = lfh_off + 30 + l_name_len + l_extra_len;
        let comp_bytes = &zip[data_start..data_start + comp_size as usize];
        let uncomp = if method == 8 {
            inflate_rfc1951(comp_bytes)
        } else {
            comp_bytes.to_vec()
        };
        assert_eq!(uncomp.len(), uncomp_size as usize);
        assert_eq!(zip_crc32(&uncomp), crc);

        map.insert(
            name.clone(),
            ZipEntry {
                name,
                method,
                dos_date,
                crc,
                comp_size,
                uncomp_size,
                data: uncomp,
            },
        );
    }
    map
}

#[test]
fn test_deflate_roundtrip_and_compression_ratio() {
    // 1. Empty
    let c_empty = deflate_rfc1951(&[]);
    assert_eq!(inflate_rfc1951(&c_empty), b"");

    // 2. 1-byte
    let c_one = deflate_rfc1951(b"Z");
    assert_eq!(inflate_rfc1951(&c_one), b"Z");

    // 3. Multi-block (>100 KB) XML payload asserting >= 5x compression
    let mut big_xml = String::with_capacity(140_000);
    for i in 0..3500 {
        let _ = write!(
            big_xml,
            "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>",
            i % 120,
            (i + 1) % 120,
            (i + 2) % 120
        );
    }
    assert!(big_xml.len() > 100_000);
    let c_xml = deflate_rfc1951(big_xml.as_bytes());
    assert!(
        big_xml.len() >= c_xml.len() * 5,
        "expected >=5x compression: raw={}, comp={}",
        big_xml.len(),
        c_xml.len()
    );
    assert_eq!(inflate_rfc1951(&c_xml), big_xml.as_bytes());

    // 4. Deterministic pseudo-random incompressible bytes (triggers BTYPE=00 stored fallback)
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut rand_bytes = vec![0u8; 40_000];
    for b in &mut rand_bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *b = (state & 0xFF) as u8;
    }
    let c_rand = deflate_rfc1951(&rand_bytes);
    assert!(c_rand.len() <= rand_bytes.len() + 32);
    assert_eq!(inflate_rfc1951(&c_rand), rand_bytes);
}

#[test]
fn test_zip_headers_crc_and_method8() {
    let mut b = make_box(20.0, 20.0, 20.0, 1);
    b.translate(Vec3::new(0.0, 0.0, 10.0));
    let printer = get_printer("bambu_p1s").unwrap();
    let mat = get_material("PLA").unwrap();
    let bytes = export_3mf_bytes(&b, printer, mat, &Export3mfOptions::default()).unwrap();

    let entries = parse_and_verify_zip(&bytes);
    assert_eq!(entries.len(), 8);
    for expected in [
        "[Content_Types].xml",
        "_rels/.rels",
        "3D/3dmodel.model",
        "Metadata/model_settings.config",
        "Metadata/project_settings.config",
        "Metadata/plate_1.json",
        "Metadata/Slic3r_PE_model.config",
        "Metadata/plate_1.png",
    ] {
        let e = entries.get(expected).expect(expected);
        assert_eq!(e.name, expected);
        assert_eq!(e.method, 8, "entry {expected} not Deflate method 8");
        assert_ne!(e.dos_date, 0, "entry {expected} has invalid dos_date 0");
        assert!(e.uncomp_size > 0);
        assert!(e.comp_size > 0);
        assert_eq!(zip_crc32(&e.data), e.crc);
    }
}

#[test]
fn test_3mf_unit_scaling_and_namespaces() {
    let mut meter_box = make_box(0.04, 0.03, 0.02, 1);
    meter_box.translate(Vec3::new(0.0, 0.0, 0.01));
    let printer = get_printer("bambu_p1s").unwrap();
    let mat = get_material("PLA").unwrap();
    let opts = Export3mfOptions {
        scale_to_mm: 1000.0,
        ..Default::default()
    };
    let bytes = export_3mf_bytes(&meter_box, printer, mat, &opts).unwrap();
    let entries = parse_and_verify_zip(&bytes);

    let model = std::str::from_utf8(&entries["3D/3dmodel.model"].data).unwrap();
    assert!(model.contains(r#"unit="millimeter""#));
    assert!(model.contains("http://schemas.microsoft.com/3dmanufacturing/material/2015/05"));
    assert!(model.contains("<basematerials id=\"1\">"));
    assert!(model.contains("<m:colorgroup id=\"2\">"));
    assert!(model.contains(r#"x="20.000000""#));
    assert!(model.contains(r#"y="15.000000""#));
    assert!(model.contains(r#"z="20.000000""#));

    let ct = std::str::from_utf8(&entries["[Content_Types].xml"].data).unwrap();
    assert!(ct.contains(r#"Extension="png""#));
    assert!(ct.contains(r#"Extension="config""#));
    assert!(ct.contains(r#"Extension="json""#));

    let rels = std::str::from_utf8(&entries["_rels/.rels"].data).unwrap();
    assert!(rels.contains("/3D/3dmodel.model"));
    assert!(rels.contains("/Metadata/plate_1.png"));
}

#[test]
fn test_3mf_multi_material_submeshes_and_slicer_metadata() {
    let mut m = make_box(20.0, 20.0, 20.0, 1);
    m.translate(Vec3::new(0.0, 0.0, 10.0));
    m.assign_material(
        Material {
            name: "base & mat".into(),
            color: [0.8, 0.2, 0.2, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            ..Default::default()
        },
        None,
    );
    m.assign_material(
        Material {
            name: "top <accent>".into(),
            color: [0.2, 0.8, 0.3, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            ..Default::default()
        },
        Some("top"),
    );

    let printer = get_printer("bambu_p1s").unwrap();
    let mat = get_material("PLA").unwrap();
    let opts = Export3mfOptions {
        part_name: r#"a & b <1> "test""#.into(),
        ..Default::default()
    };
    let bytes = export_3mf_bytes(&m, printer, mat, &opts).unwrap();
    let entries = parse_and_verify_zip(&bytes);

    let model = std::str::from_utf8(&entries["3D/3dmodel.model"].data).unwrap();
    assert!(model.contains("a &amp; b &lt;1&gt; &quot;test&quot;"));
    assert!(model.contains("base &amp; mat"));
    assert!(model.contains("top &lt;accent&gt;"));
    assert!(model.contains(r#"pindex="0""#));
    assert!(model.contains(r#"pindex="1""#));
    assert!(model.contains("<components>"));

    let ms = std::str::from_utf8(&entries["Metadata/model_settings.config"].data).unwrap();
    assert!(ms.contains(r#"key="extruder" value="1""#));
    assert!(ms.contains(r#"key="extruder" value="2""#));
    assert!(ms.contains("subtype=\"normal_part\""));

    let prusa = std::str::from_utf8(&entries["Metadata/Slic3r_PE_model.config"].data).unwrap();
    // Box has 6 quad faces = 12 tris: 5 faces (10 tris: 0..=9) + 1 top face (2 tris: 10..=11)
    assert!(prusa.contains(r#"firstid="0" lastid="9""#), "{prusa}");
    assert!(prusa.contains(r#"firstid="10" lastid="11""#), "{prusa}");

    let proj: serde_json::Value =
        serde_json::from_slice(&entries["Metadata/project_settings.config"].data).unwrap();
    assert_eq!(proj["printer_id"], "bambu_p1s");
    assert_eq!(proj["filament_colour"].as_array().unwrap().len(), 2);

    let plate: serde_json::Value =
        serde_json::from_slice(&entries["Metadata/plate_1.json"].data).unwrap();
    assert_eq!(plate["plate_id"], 1);
    assert_eq!(plate["printer_id"], "bambu_p1s");
}

#[test]
fn test_3mf_scene_and_256px_thumbnail() {
    let mut scene = Scene::new();
    let mut part_a = make_box(20.0, 20.0, 20.0, 1);
    part_a.translate(Vec3::new(-20.0, 0.0, 10.0));
    let mut part_b = make_box(15.0, 15.0, 10.0, 2);
    part_b.translate(Vec3::new(20.0, 0.0, 5.0));
    scene.set_part("body", part_a).unwrap();
    scene.set_part("enforcer", part_b).unwrap();

    let printer = get_printer("prusa_mk4s").unwrap();
    let mat = get_material("PETG").unwrap();
    let opts = Export3mfOptions {
        modifier_parts: vec!["enforcer".into()],
        ..Default::default()
    };
    let bytes = export_3mf_scene_bytes(&scene, printer, mat, &opts).unwrap();
    let entries = parse_and_verify_zip(&bytes);

    let model = std::str::from_utf8(&entries["3D/3dmodel.model"].data).unwrap();
    assert!(model.contains(r#"name="body""#));
    assert!(model.contains(r#"name="enforcer""#));

    let ms = std::str::from_utf8(&entries["Metadata/model_settings.config"].data).unwrap();
    assert!(ms.contains(r#"subtype="modifier_part""#));
    assert!(ms.contains(r#"subtype="normal_part""#));

    let prusa = std::str::from_utf8(&entries["Metadata/Slic3r_PE_model.config"].data).unwrap();
    assert!(prusa.contains(r#"value="ParameterModifier""#));
    assert!(prusa.contains(r#"value="ModelPart""#));

    let png = &entries["Metadata/plate_1.png"].data;
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert_eq!((w, h), (256, 256));
}

#[test]
fn scene_3mf_build_items_reference_both_placed_pins() {
    let script =
        "body=box(10,10,10)\n_pin=box(2,2,2)\ninst(_pin, at=[(20,0,0),(40,0,0)], name=\"pin\")";
    let loaded = crate::print::load_sculta_script(script, "assembly").unwrap();
    let bytes = loaded
        .export_3mf(
            get_printer("bambu_p1s").unwrap(),
            get_material("PLA").unwrap(),
            &Export3mfOptions::default(),
        )
        .unwrap();
    let entries = parse_and_verify_zip(&bytes);
    let model = std::str::from_utf8(&entries["3D/3dmodel.model"].data).unwrap();
    assert_eq!(model.matches("<item objectid=").count(), 3);
    for name in ["body", "pin_0", "pin_1"] {
        let object = model
            .split("<object id=\"")
            .skip(1)
            .find(|entry| {
                entry
                    .split('>')
                    .next()
                    .unwrap()
                    .contains(&format!("name=\"{name}\""))
            })
            .expect("placed object in 3MF resources");
        let id = object.split('"').next().unwrap();
        assert!(model.contains(&format!("<item objectid=\"{id}\"/>")));
    }
    assert!(model.contains("<vertex x=\"41.000000\""));
}

#[test]
fn test_step_mm_export_and_guards() {
    let mut m = make_box(40.0, 30.0, 20.0, 1);
    m.translate(Vec3::new(0.0, 0.0, 10.0));
    let step_bytes = export_step_mm_bytes(&m).unwrap();
    let step = String::from_utf8(step_bytes).unwrap();
    assert!(step.starts_with("ISO-10303-21;"));
    assert!(step.contains("SI_UNIT(.MILLI.,.METRE.)"));
    assert!(step.contains("CLOSED_SHELL"));
    assert!(step.contains("MANIFOLD_SOLID_BREP"));
    assert!(step.contains("20.000000"));
    assert!(step.trim_end().ends_with("END-ISO-10303-21;"));

    // Scaled meters -> mm (box + analytic cylinder check)
    let meter_box = make_box(0.04, 0.03, 0.02, 1);
    let scaled_step =
        String::from_utf8(export_step_scaled_mm_bytes(&meter_box, 1000.0).unwrap()).unwrap();
    assert!(scaled_step.contains("20.000000"));
    assert!(scaled_step.contains("15.000000"));

    let meter_cyl = crate::core::primitives::make_cylinder(0.01, 0.02, 32, 1);
    let cyl_step =
        String::from_utf8(export_step_scaled_mm_bytes(&meter_cyl, 1000.0).unwrap()).unwrap();
    assert!(cyl_step.contains("CYLINDRICAL_SURFACE"));
    assert!(cyl_step.contains("CIRCLE"));
    assert!(cyl_step.contains("10.00000000"));

    // Empty / NaN / OOB / invalid scale guards
    assert!(matches!(
        export_step_mm_bytes(&PolyMesh::new()),
        Err(PrintError::InvalidMesh(_))
    ));
    let mut nan_mesh = m.clone();
    nan_mesh.verts[0].x = f64::NAN;
    assert!(matches!(
        export_step_mm_bytes(&nan_mesh),
        Err(PrintError::InvalidMesh(_))
    ));
    let mut oob_mesh = m.clone();
    oob_mesh.add_face(vec![0, 1, 999], 2, None);
    assert!(matches!(
        export_step_mm_bytes(&oob_mesh),
        Err(PrintError::InvalidMesh(_))
    ));
    assert!(matches!(
        export_step_scaled_mm_bytes(&m, 0.0),
        Err(PrintError::InvalidUnit(_))
    ));

    let mut overflow_mesh = m.clone();
    overflow_mesh.verts[0].x = 1e306;
    assert!(matches!(
        export_step_scaled_mm_bytes(&overflow_mesh, 1000.0),
        Err(PrintError::InvalidMesh(_))
    ));
}

#[test]
fn test_3mf_no_thumbnail_and_step_zero_length_edge() {
    let mut m = make_box(20.0, 20.0, 10.0, 1);
    m.translate(Vec3::new(0.0, 0.0, 5.0));
    let printer = get_printer("bambu_p1s").unwrap();
    let mat = get_material("PLA").unwrap();
    let opts = Export3mfOptions {
        include_thumbnail: false,
        ..Default::default()
    };
    let bytes = export_3mf_bytes(&m, printer, mat, &opts).unwrap();
    let entries = parse_and_verify_zip(&bytes);
    assert_eq!(entries.len(), 7);
    assert!(!entries.contains_key("Metadata/plate_1.png"));
    let rels = std::str::from_utf8(&entries["_rels/.rels"].data).unwrap();
    assert!(!rels.contains("plate_1.png"));

    // Mesh with two distinct vertex indices sharing identical coordinates (zero-length edge)
    let mut deg = make_box(10.0, 10.0, 10.0, 1);
    let v0 = deg.faces[0].verts[0];
    let duplicate = deg.add_vert(deg.verts[v0]);
    deg.faces[0].verts.insert(1, duplicate);
    let step = String::from_utf8(export_step_mm_bytes(&deg).unwrap()).unwrap();
    assert!(!step.contains("DIRECTION('',(0.00000000,0.00000000,0.00000000))"));
    assert_eq!(step.matches("=EDGE_CURVE(").count(), 12);
    assert_eq!(step.matches("=ADVANCED_FACE(").count(), 6);

    // A single planar polygon, even with valid edges, cannot form a STEP solid.
    deg.faces.truncate(1);
    assert!(export_step_mm_bytes(&deg).is_err());
}

#[test]
fn test_3mf_rejects_huge_nonfinite_area_and_collinear_degenerate_meshes() {
    let printer = get_printer("bambu_p1s").unwrap();
    let mat = get_material("PLA").unwrap();
    let opts = Export3mfOptions::default();

    // 1. Huge triangle (1e308) -> face_area overflows to Inf -> InvalidMesh
    let mut huge = PolyMesh::new();
    let h0 = huge.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let h1 = huge.add_vert(Vec3::new(1e308, 0.0, 0.0));
    let h2 = huge.add_vert(Vec3::new(0.0, 1e308, 0.0));
    huge.add_face(vec![h0, h1, h2], 0, None);
    assert!(matches!(
        export_3mf_bytes(&huge, printer, mat, &opts),
        Err(PrintError::InvalidMesh(_))
    ));

    // 2. All-zero-area collinear triangle -> InvalidMesh
    let mut col = PolyMesh::new();
    let c0 = col.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let c1 = col.add_vert(Vec3::new(10.0, 0.0, 0.0));
    let c2 = col.add_vert(Vec3::new(20.0, 0.0, 0.0));
    col.add_face(vec![c0, c1, c2], 0, None);
    assert!(matches!(
        export_3mf_bytes(&col, printer, mat, &opts),
        Err(PrintError::InvalidMesh(_))
    ));

    // 3. Scene with 1 valid box + 1 empty part still exports valid part safely
    let mut sc = Scene::new();
    sc.strict_manifold = false;
    let mut valid = make_box(20.0, 20.0, 20.0, 1);
    valid.translate(Vec3::new(0.0, 0.0, 10.0));
    sc.set_part("valid", valid).unwrap();
    sc.set_part("empty", PolyMesh::new()).unwrap();
    let bytes = export_3mf_scene_bytes(&sc, printer, mat, &opts).unwrap();
    let entries = parse_and_verify_zip(&bytes);
    assert_eq!(entries.len(), 8);
}
