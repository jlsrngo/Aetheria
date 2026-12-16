//! 3MF document/slicer-metadata export and mm-scaled STEP wrappers.
use crate::core::math::{Aabb, Vec3};
use crate::core::render::render_quad_png_bytes;
use crate::core::{Material, PolyMesh, Scene};
use crate::print::profiles::{MaterialProfile, PrinterProfile};
use crate::print::units::scale_mesh_to_mm;
use crate::print::PrintError;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use super::zip::write_zip;

/// Options controlling `.3mf` export scaling, slicer metadata, and thumbnail embedding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Export3mfOptions {
    /// Part/model display name used in 3MF object metadata and slicer configs.
    pub part_name: String,
    /// Unit scale factor applied to input coordinates before export (default `1.0` = already mm;
    /// pass `1000.0` or `UnitScale::scale_to_mm` when exporting raw meter-unit meshes).
    pub scale_to_mm: f64,
    /// Optional layer height override in mm (defaults to `printer.default_layer_height_mm`).
    pub layer_height_mm: Option<f64>,
    /// Optional nozzle diameter override in mm (defaults to `printer.default_nozzle_mm`).
    pub nozzle_mm: Option<f64>,
    /// Scene part names that should be tagged as `subtype="modifier_part"` in Bambu/Orca
    /// and `volume_type="ParameterModifier"` in PrusaSlicer.
    pub modifier_parts: Vec<String>,
    /// Whether to render and embed the 256x256 `Metadata/plate_1.png` thumbnail (default `true`).
    pub include_thumbnail: bool,
}

impl Default for Export3mfOptions {
    fn default() -> Self {
        Self {
            part_name: "sculta_part".into(),
            scale_to_mm: 1.0,
            layer_height_mm: None,
            nozzle_mm: None,
            modifier_parts: Vec::new(),
            include_thumbnail: true,
        }
    }
}

// ============================================================================
// 3MF Document & Slicer Metadata Export
// ============================================================================

fn validate_mesh_bounds(mesh: &PolyMesh, label: &str) -> crate::print::Result<()> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err(PrintError::InvalidMesh(format!(
            "cannot export empty mesh '{label}'"
        )));
    }
    if mesh.verts.iter().any(|v| !v.is_finite()) {
        return Err(PrintError::InvalidMesh(format!(
            "mesh '{label}' contains non-finite vertex coordinates"
        )));
    }
    if mesh
        .faces
        .iter()
        .any(|f| f.verts.iter().any(|&vi| vi >= mesh.verts.len()))
    {
        return Err(PrintError::InvalidMesh(format!(
            "mesh '{label}' contains out-of-bounds vertex index"
        )));
    }
    Ok(())
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

#[inline]
fn rgba_u8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

struct SubMeshInfo {
    sub_obj_id: usize,
    name: String,
    extruder_1based: usize,
    tri_start: usize,
    tri_end: usize,
    is_modifier: bool,
}

struct AssemblyInfo {
    asm_obj_id: usize,
    part_name: String,
    bbox: Aabb,
    area_mm2: f64,
    submeshes: Vec<SubMeshInfo>,
}

fn export_3mf_parts(
    parts: &[(String, PolyMesh)],
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &Export3mfOptions,
) -> crate::print::Result<Vec<u8>> {
    if parts.is_empty() {
        return Err(PrintError::InvalidMesh(
            "cannot export empty scene to 3MF".into(),
        ));
    }
    for (name, mesh) in parts {
        validate_mesh_bounds(mesh, name)?;
        let area_mm2: f64 = (0..mesh.faces.len()).map(|fi| mesh.face_area(fi)).sum();
        let has_valid_face = (0..mesh.faces.len()).any(|fi| {
            let fnrm = mesh.face_normal(fi);
            fnrm.is_finite() && fnrm.len_sq() >= 0.5 && mesh.face_area(fi).is_finite()
        });
        if !has_valid_face || !area_mm2.is_finite() || area_mm2 <= 0.0 {
            return Err(PrintError::InvalidMesh(format!(
                "mesh '{name}' has no valid finite non-degenerate faces for 3MF export"
            )));
        }
    }

    // Step 1: Global material deduplication across all parts
    let mut global_mats: Vec<(String, [u8; 4])> = Vec::new();
    let mut mat_lookup: HashMap<(String, [u8; 4]), usize> = HashMap::new();
    let mut part_slot_groups: Vec<BTreeMap<usize, Vec<usize>>> = Vec::with_capacity(parts.len());

    let default_rgba = rgba_u8(Material::default().color);
    for (_, mesh) in parts {
        for m in &mesh.materials {
            let key = (m.name.clone(), rgba_u8(m.color));
            if !mat_lookup.contains_key(&key) {
                let s = global_mats.len();
                mat_lookup.insert(key.clone(), s);
                global_mats.push(key);
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (fi, f) in mesh.faces.iter().enumerate() {
            let (mname, mrgba) = if mesh.materials.is_empty() {
                (material.id.to_string(), default_rgba)
            } else {
                let idx = (f.mat_id as usize).min(mesh.materials.len() - 1);
                let m = &mesh.materials[idx];
                (m.name.clone(), rgba_u8(m.color))
            };
            let key = (mname, mrgba);
            let slot = if let Some(&s) = mat_lookup.get(&key) {
                s
            } else {
                let s = global_mats.len();
                mat_lookup.insert(key.clone(), s);
                global_mats.push(key);
                s
            };
            groups.entry(slot).or_default().push(fi);
        }
        part_slot_groups.push(groups);
    }

    // Step 2: Build 3D/3dmodel.model XML with <basematerials id="1">, <m:colorgroup id="2">,
    // per-mat_id compacted sub-meshes, and parent assembly <components>.
    let mut model_xml = String::with_capacity(4096);
    model_xml.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:m="http://schemas.microsoft.com/3dmanufacturing/material/2015/05"><metadata name="Application">sculta-print</metadata><resources>"#,
    );

    model_xml.push_str(r#"<basematerials id="1">"#);
    for (mname, rgba) in &global_mats {
        if rgba[3] == 255 {
            let _ = write!(
                model_xml,
                r##"<base name="{}" displaycolor="#{:02X}{:02X}{:02X}"/>"##,
                xml_escape(mname),
                rgba[0],
                rgba[1],
                rgba[2]
            );
        } else {
            let _ = write!(
                model_xml,
                r##"<base name="{}" displaycolor="#{:02X}{:02X}{:02X}{:02X}"/>"##,
                xml_escape(mname),
                rgba[0],
                rgba[1],
                rgba[2],
                rgba[3]
            );
        }
    }
    model_xml.push_str("</basematerials>");

    model_xml.push_str(r#"<m:colorgroup id="2">"#);
    for (_, rgba) in &global_mats {
        let _ = write!(
            model_xml,
            r##"<m:color color="#{:02X}{:02X}{:02X}{:02X}"/>"##,
            rgba[0], rgba[1], rgba[2], rgba[3]
        );
    }
    model_xml.push_str("</m:colorgroup>");

    let max_slots = usize::from(printer.multi_material_slots.max(1));
    let mut next_obj_id = 3usize;
    let mut assemblies: Vec<AssemblyInfo> = Vec::with_capacity(parts.len());

    for ((part_name, mesh), groups) in parts.iter().zip(part_slot_groups.iter()) {
        let mut submeshes = Vec::new();
        let mut tri_offset = 0usize;
        let is_mod = options.modifier_parts.iter().any(|m| m == part_name);

        for (&slot, face_indices) in groups {
            let mut remap = vec![usize::MAX; mesh.verts.len()];
            let mut sub_verts: Vec<Vec3> = Vec::new();
            let mut sub_tris: Vec<[usize; 3]> = Vec::new();

            for &fi in face_indices {
                for [a, b, c] in mesh.triangulate_face(fi) {
                    let mut map_v = |vi: usize| -> usize {
                        if remap[vi] == usize::MAX {
                            remap[vi] = sub_verts.len();
                            sub_verts.push(mesh.verts[vi]);
                        }
                        remap[vi]
                    };
                    let ra = map_v(a);
                    let rb = map_v(b);
                    let rc = map_v(c);
                    sub_tris.push([ra, rb, rc]);
                }
            }
            if sub_tris.is_empty() {
                continue;
            }

            let sub_obj_id = next_obj_id;
            next_obj_id += 1;

            let _ = write!(
                model_xml,
                r#"<object id="{sub_obj_id}" type="model" pid="1" pindex="{slot}"><mesh><vertices>"#
            );
            for v in &sub_verts {
                let _ = write!(
                    model_xml,
                    r#"<vertex x="{:.6}" y="{:.6}" z="{:.6}"/>"#,
                    v.x, v.y, v.z
                );
            }
            model_xml.push_str("</vertices><triangles>");
            for [a, b, c] in &sub_tris {
                let _ = write!(model_xml, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
            }
            model_xml.push_str("</triangles></mesh></object>");

            let tri_count = sub_tris.len();
            submeshes.push(SubMeshInfo {
                sub_obj_id,
                name: format!("{part_name}_slot{}", slot + 1),
                extruder_1based: (slot % max_slots) + 1,
                tri_start: tri_offset,
                tri_end: tri_offset + tri_count - 1,
                is_modifier: is_mod,
            });
            tri_offset += tri_count;
        }

        if submeshes.is_empty() {
            return Err(PrintError::Export(format!(
                "part '{part_name}' produced zero triangles for 3MF export"
            )));
        }

        let asm_obj_id = next_obj_id;
        next_obj_id += 1;
        let _ = write!(
            model_xml,
            r#"<object id="{asm_obj_id}" type="model" name="{}"><components>"#,
            xml_escape(part_name)
        );
        for sm in &submeshes {
            let _ = write!(model_xml, r#"<component objectid="{}"/>"#, sm.sub_obj_id);
        }
        model_xml.push_str("</components></object>");

        let area_mm2: f64 = (0..mesh.faces.len()).map(|fi| mesh.face_area(fi)).sum();
        assemblies.push(AssemblyInfo {
            asm_obj_id,
            part_name: part_name.clone(),
            bbox: mesh.aabb(),
            area_mm2,
            submeshes,
        });
    }

    model_xml.push_str("</resources><build>");
    for asm in &assemblies {
        let _ = write!(model_xml, r#"<item objectid="{}"/>"#, asm.asm_obj_id);
    }
    model_xml.push_str("</build></model>");

    // Step 3: OPC [Content_Types].xml & _rels/.rels
    let content_types = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>"#,
        r#"<Default Extension="png" ContentType="image/png"/>"#,
        r#"<Default Extension="config" ContentType="text/plain"/>"#,
        r#"<Default Extension="json" ContentType="application/json"/>"#,
        r#"</Types>"#
    );

    let mut rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>"#,
    );
    if options.include_thumbnail {
        rels.push_str(
            r#"<Relationship Target="/Metadata/plate_1.png" Id="rel1" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/>"#,
        );
    }
    rels.push_str("</Relationships>");

    // Step 4: Bambu Studio / OrcaSlicer Metadata/model_settings.config
    let mut model_settings = String::from(r#"<?xml version="1.0" encoding="UTF-8"?><config>"#);
    for asm in &assemblies {
        let first_ext = asm.submeshes.first().map_or(1, |s| s.extruder_1based);
        let _ = write!(
            model_settings,
            r#"<object id="{}"><metadata key="name" value="{}"/><metadata key="extruder" value="{}"/>"#,
            asm.asm_obj_id,
            xml_escape(&asm.part_name),
            first_ext
        );
        for sm in &asm.submeshes {
            let subtype = if sm.is_modifier {
                "modifier_part"
            } else {
                "normal_part"
            };
            let _ = write!(
                model_settings,
                r#"<part id="{}" subtype="{subtype}"><metadata key="name" value="{}"/><metadata key="extruder" value="{}"/></part>"#,
                sm.sub_obj_id,
                xml_escape(&sm.name),
                sm.extruder_1based
            );
        }
        model_settings.push_str("</object>");
    }
    model_settings.push_str(
        r#"<plate><metadata key="plater_id" value="1"/><metadata key="plater_name" value=""/>"#,
    );
    for asm in &assemblies {
        let _ = write!(
            model_settings,
            r#"<model_instance><metadata key="object_id" value="{}"/><metadata key="instance_id" value="0"/></model_instance>"#,
            asm.asm_obj_id
        );
    }
    model_settings.push_str("</plate></config>");

    // Step 5: PrusaSlicer / SuperSlicer Metadata/Slic3r_PE_model.config
    let mut prusa_config = String::from(r#"<?xml version="1.0" encoding="UTF-8"?><config>"#);
    for asm in &assemblies {
        let _ = write!(
            prusa_config,
            r#"<object id="{}" instances_count="1"><metadata type="object" key="name" value="{}"/>"#,
            asm.asm_obj_id,
            xml_escape(&asm.part_name)
        );
        for sm in &asm.submeshes {
            let vtype = if sm.is_modifier {
                "ParameterModifier"
            } else {
                "ModelPart"
            };
            let _ = write!(
                prusa_config,
                r#"<volume firstid="{}" lastid="{}"><metadata type="volume" key="name" value="{}"/><metadata type="volume" key="extruder" value="{}"/><metadata type="volume" key="volume_type" value="{vtype}"/></volume>"#,
                sm.tri_start,
                sm.tri_end,
                xml_escape(&sm.name),
                sm.extruder_1based
            );
        }
        prusa_config.push_str("</object>");
    }
    prusa_config.push_str("</config>");

    // Step 6: Metadata/project_settings.config (JSON)
    let nozzle = options
        .nozzle_mm
        .unwrap_or(printer.default_nozzle_mm)
        .max(0.01);
    let layer_h = options
        .layer_height_mm
        .unwrap_or(printer.default_layer_height_mm)
        .max(0.01);
    let nozzle_temp = material
        .nozzle_temp_c
        .map_or(0, |[lo, hi]| ((u32::from(lo) + u32::from(hi)) / 2) as u16);
    let bed_temp = material
        .bed_temp_c
        .map_or(0, |[lo, hi]| ((u32::from(lo) + u32::from(hi)) / 2) as u16);

    let filament_colours: Vec<String> = global_mats
        .iter()
        .map(|(_, rgba)| format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]))
        .collect();
    let filament_types: Vec<String> = vec![material.id.to_string(); global_mats.len()];
    let filament_densities: Vec<String> =
        vec![format!("{:.2}", material.density_g_cm3); global_mats.len()];

    let bx = printer.build_volume_mm[0];
    let by = printer.build_volume_mm[1];
    let bz = printer.build_volume_mm[2];
    let project_settings_json = json!({
        "printer_model": printer.name,
        "printer_id": printer.id,
        "nozzle_diameter": [format!("{nozzle:.2}")],
        "layer_height": format!("{layer_h:.2}"),
        "initial_layer_print_height": format!("{layer_h:.2}"),
        "printable_area": [
            "0x0",
            format!("{bx:.1}x0"),
            format!("{bx:.1}x{by:.1}"),
            format!("0x{by:.1}")
        ],
        "printable_height": format!("{bz:.1}"),
        "nozzle_temperature": [nozzle_temp],
        "hot_plate_temp": [bed_temp],
        "filament_colour": filament_colours,
        "filament_type": filament_types,
        "filament_density": filament_densities,
    });
    let project_settings = serde_json::to_string_pretty(&project_settings_json)
        .map_err(|e| PrintError::Export(e.to_string()))?;

    // Step 7: Metadata/plate_1.json
    let mut full_bb = Aabb::empty();
    for asm in &assemblies {
        if asm.bbox.is_valid() {
            full_bb.include(asm.bbox.min);
            full_bb.include(asm.bbox.max);
        }
    }
    let bbox_objects: Vec<serde_json::Value> = assemblies
        .iter()
        .map(|asm| {
            json!({
                "id": asm.asm_obj_id,
                "name": asm.part_name,
                "bbox": [
                    asm.bbox.min.x,
                    asm.bbox.min.y,
                    asm.bbox.max.x,
                    asm.bbox.max.y
                ],
                "layer_height": layer_h,
                "area": asm.area_mm2
            })
        })
        .collect();
    let plate_json_val = json!({
        "plate_id": 1,
        "printer_id": printer.id,
        "build_volume_mm": printer.build_volume_mm,
        "bbox_min_mm": full_bb.min.to_array(),
        "bbox_max_mm": full_bb.max.to_array(),
        "bbox_objects": bbox_objects,
        "filament_ids": filament_types,
        "filament_colors": filament_colours,
        "nozzle_diameter": nozzle,
        "is_seq_print": false,
    });
    let plate_json = serde_json::to_string_pretty(&plate_json_val)
        .map_err(|e| PrintError::Export(e.to_string()))?;

    // Step 8: Optional 256x256 Metadata/plate_1.png thumbnail
    let thumb_png = if options.include_thumbnail {
        let mut merged = PolyMesh::new();
        for (_, m) in parts {
            merged.append_mesh(m);
        }
        Some(render_quad_png_bytes(&merged, 256).map_err(PrintError::Render)?)
    } else {
        None
    };

    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", model_xml.as_bytes()),
        ("Metadata/model_settings.config", model_settings.as_bytes()),
        (
            "Metadata/project_settings.config",
            project_settings.as_bytes(),
        ),
        ("Metadata/plate_1.json", plate_json.as_bytes()),
        ("Metadata/Slic3r_PE_model.config", prusa_config.as_bytes()),
    ];
    if let Some(ref png) = thumb_png {
        entries.push(("Metadata/plate_1.png", png.as_slice()));
    }

    write_zip(&entries)
}

/// Export a single [`PolyMesh`] to an OPC Deflate `.3mf` archive (`unit="millimeter"`)
/// with `<basematerials>`, `<m:colorgroup>`, per-`mat_id` sub-meshes, slicer
/// `Metadata/*`, and optional 256x256 `Metadata/plate_1.png` thumbnail.
pub fn export_3mf_bytes(
    mesh: &PolyMesh,
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &Export3mfOptions,
) -> crate::print::Result<Vec<u8>> {
    if !options.scale_to_mm.is_finite() || options.scale_to_mm <= 0.0 {
        return Err(PrintError::InvalidUnit(format!(
            "scale_to_mm must be finite and > 0, got {}",
            options.scale_to_mm
        )));
    }
    validate_mesh_bounds(mesh, &options.part_name)?;
    let scaled = scale_mesh_to_mm(mesh, options.scale_to_mm);
    let name = if options.part_name.trim().is_empty() {
        "sculta_part".to_string()
    } else {
        options.part_name.clone()
    };
    export_3mf_parts(&[(name, scaled)], printer, material, options)
}

/// Export a multi-part [`Scene`] to an OPC Deflate `.3mf` archive (`unit="millimeter"`),
/// preserving all non-empty named parts and placed instances.
pub fn export_3mf_scene_bytes(
    scene: &Scene,
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &Export3mfOptions,
) -> crate::print::Result<Vec<u8>> {
    if !options.scale_to_mm.is_finite() || options.scale_to_mm <= 0.0 {
        return Err(PrintError::InvalidUnit(format!(
            "scale_to_mm must be finite and > 0, got {}",
            options.scale_to_mm
        )));
    }
    let mut parts = Vec::new();
    for node in scene.placed_nodes() {
        if node.mesh.verts.is_empty() || node.mesh.faces.is_empty() {
            continue;
        }
        let mut part = node.world_mesh().into_owned();
        if options.scale_to_mm != 1.0 {
            part.scale(Vec3::splat(options.scale_to_mm));
        }
        parts.push((node.name.to_owned(), part));
    }
    export_3mf_parts(&parts, printer, material, options)
}

// ============================================================================
// mm-Scaled Analytic B-Rep AP214 STEP Exporter
// ============================================================================

/// Export a [`PolyMesh`] assumed to already be in **millimeters** to an analytic
/// B-Rep ISO-10303-21 AP214 `.step` byte buffer (`SI_UNIT(.MILLI.,.METRE.)`),
/// delegating to `crate::core::export::write_step_bytes_with_unit`.
pub fn export_step_mm_bytes(mesh: &PolyMesh) -> crate::print::Result<Vec<u8>> {
    export_step_scaled_mm_bytes(mesh, 1.0)
}

/// Scale `mesh` (and its analytic surface table) by `scale_to_mm` and export to
/// an analytic B-Rep ISO-10303-21 AP214 `.step` byte buffer
/// (`SI_UNIT(.MILLI.,.METRE.)`) with finiteness and bounds guards.
pub fn export_step_scaled_mm_bytes(
    mesh: &PolyMesh,
    scale_to_mm: f64,
) -> crate::print::Result<Vec<u8>> {
    if !scale_to_mm.is_finite() || scale_to_mm <= 0.0 {
        return Err(PrintError::InvalidUnit(format!(
            "scale_to_mm must be finite and > 0, got {scale_to_mm}"
        )));
    }
    validate_mesh_bounds(mesh, "step_part")?;
    let mut scaled = scale_mesh_to_mm(mesh, scale_to_mm);
    validate_mesh_bounds(&scaled, "step_part")?;
    // Repeated corners cannot define an EDGE_CURVE. Keep the first vertex of each run.
    let same_point = |a: usize, b: usize| (scaled.verts[a] - scaled.verts[b]).len_sq() <= 1e-18;
    for face in &mut scaled.faces {
        face.verts.dedup_by(|a, b| same_point(*a, *b));
        if face.verts.len() > 1 && same_point(face.verts[0], face.verts[face.verts.len() - 1]) {
            face.verts.pop();
        }
    }
    crate::core::export::write_step_solid_bytes_with_unit(&scaled, crate::core::Unit::Millimeter)
        .map_err(PrintError::Export)
}
