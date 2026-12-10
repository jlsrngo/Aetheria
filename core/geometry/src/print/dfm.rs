//! Pure-Rust Design for Manufacturing (DFM) audit covering 9 physical printability
//! checks with per-face severity classification (`FaceSeverity`).

use crate::print::bvh::TriBvh;
use crate::print::profiles::{MaterialProfile, PrinterProfile, Tech};
use crate::core::math::{Aabb, Vec3};
use crate::core::mesh::{edge_key, EdgeAdjacency};
use crate::core::spatial::clearance;
use crate::core::{MeshInvariants, PolyMesh, Scene};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FaceSeverity {
    Ok = 0,
    BedContact = 1,
    Bridge = 2,
    Warning = 3,
    Critical = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DfmCheckStatus {
    Pass,
    Warn,
    Fail,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmOptions {
    pub layer_height_mm: Option<f64>,
    pub nozzle_mm: Option<f64>,
    pub overhang_deg: Option<f64>,
    pub min_wall_mm: Option<f64>,
    pub min_clearance_mm: Option<f64>,
    pub max_bridge_mm: Option<f64>,
    pub infill_ratio: f64,
    pub wall_loops: u8,
    pub skip_wall_thickness: bool,
    pub plate_center_xy: bool,
    pub slice_step_mm: Option<f64>,
}

impl Default for DfmOptions {
    fn default() -> Self {
        Self {
            layer_height_mm: None,
            nozzle_mm: None,
            overhang_deg: None,
            min_wall_mm: None,
            min_clearance_mm: None,
            max_bridge_mm: None,
            infill_ratio: 0.15,
            wall_loops: 2,
            skip_wall_thickness: false,
            plate_center_xy: true,
            slice_step_mm: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmIssue {
    pub check: String,
    pub severity: FaceSeverity,
    pub message: String,
    pub count: usize,
    pub affected_faces: Vec<usize>,
    pub location_mm: Option<[f64; 3]>,
    pub measured_value: Option<f64>,
    pub threshold_value: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintStats {
    pub volume_mm3: f64,
    pub volume_cm3: f64,
    pub surface_area_mm2: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub size_mm: [f64; 3],
    pub com_mm: [f64; 3],
    pub bed_contact_area_mm2: f64,
    pub height_to_width_ratio: f64,
    pub overhang_face_count: usize,
    pub overhang_area_mm2: f64,
    pub bridge_face_count: usize,
    pub unsupported_ceiling_count: usize,
    pub thin_wall_face_count: usize,
    pub min_wall_measured_mm: Option<f64>,
    pub floating_island_count: usize,
    pub ams_swap_count: usize,
    pub unique_materials: usize,
    pub part_mass_g: f64,
    pub purge_mass_g: f64,
    pub total_mass_g: f64,
    pub print_time_min: f64,
    pub swap_time_min: f64,
    pub total_time_min: f64,
    pub min_part_clearance_mm: Option<f64>,
}

impl Default for PrintStats {
    fn default() -> Self {
        Self {
            volume_mm3: 0.0,
            volume_cm3: 0.0,
            surface_area_mm2: 0.0,
            bbox_min_mm: [0.0; 3],
            bbox_max_mm: [0.0; 3],
            size_mm: [0.0; 3],
            com_mm: [0.0; 3],
            bed_contact_area_mm2: 0.0,
            height_to_width_ratio: 0.0,
            overhang_face_count: 0,
            overhang_area_mm2: 0.0,
            bridge_face_count: 0,
            unsupported_ceiling_count: 0,
            thin_wall_face_count: 0,
            min_wall_measured_mm: None,
            floating_island_count: 0,
            ams_swap_count: 0,
            unique_materials: 0,
            part_mass_g: 0.0,
            purge_mass_g: 0.0,
            total_mass_g: 0.0,
            print_time_min: 0.0,
            swap_time_min: 0.0,
            total_time_min: 0.0,
            min_part_clearance_mm: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmReport {
    pub printable: bool,
    pub printer_id: String,
    pub material_id: String,
    pub checks: BTreeMap<String, DfmCheckStatus>,
    pub issues: Vec<DfmIssue>,
    pub stats: PrintStats,
    pub face_severities: Vec<FaceSeverity>,
}

/// Bounded issue view for CLI/MCP JSON serialization (omits unbounded per-face index lists).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactDfmIssue {
    pub check: String,
    pub severity: FaceSeverity,
    pub message: String,
    pub count: usize,
    pub location_mm: Option<[f64; 3]>,
    pub measured_value: Option<f64>,
    pub threshold_value: Option<f64>,
}

impl From<&DfmIssue> for CompactDfmIssue {
    fn from(iss: &DfmIssue) -> Self {
        Self {
            check: iss.check.clone(),
            severity: iss.severity,
            message: iss.message.clone(),
            count: iss.count,
            location_mm: iss.location_mm,
            measured_value: iss.measured_value,
            threshold_value: iss.threshold_value,
        }
    }
}

/// Bounded report view for CLI/MCP JSON serialization (omits `face_severities` and `affected_faces`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactDfmReport {
    pub printable: bool,
    pub printer_id: String,
    pub material_id: String,
    pub checks: BTreeMap<String, DfmCheckStatus>,
    pub issues: Vec<CompactDfmIssue>,
    pub stats: PrintStats,
}

impl From<&DfmReport> for CompactDfmReport {
    fn from(rep: &DfmReport) -> Self {
        Self {
            printable: rep.printable,
            printer_id: rep.printer_id.clone(),
            material_id: rep.material_id.clone(),
            checks: rep.checks.clone(),
            issues: rep.issues.iter().map(CompactDfmIssue::from).collect(),
            stats: rep.stats.clone(),
        }
    }
}

/// Minimal summary view for `--detail summary` CI/agent pass-fail gates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SummaryDfmReport {
    pub printable: bool,
    pub printer_id: String,
    pub material_id: String,
    pub checks: BTreeMap<String, DfmCheckStatus>,
    pub issue_count: usize,
    pub fail_count: usize,
    pub warn_count: usize,
    pub size_mm: [f64; 3],
    pub volume_cm3: f64,
    pub total_mass_g: f64,
    pub total_time_min: f64,
}

impl From<&DfmReport> for SummaryDfmReport {
    fn from(rep: &DfmReport) -> Self {
        let fail_count = rep
            .issues
            .iter()
            .filter(|i| i.severity == FaceSeverity::Critical)
            .count();
        let warn_count = rep
            .issues
            .iter()
            .filter(|i| i.severity == FaceSeverity::Warning)
            .count();
        Self {
            printable: rep.printable,
            printer_id: rep.printer_id.clone(),
            material_id: rep.material_id.clone(),
            checks: rep.checks.clone(),
            issue_count: rep.issues.len(),
            fail_count,
            warn_count,
            size_mm: rep.stats.size_mm,
            volume_cm3: rep.stats.volume_cm3,
            total_mass_g: rep.stats.total_mass_g,
            total_time_min: rep.stats.total_time_min,
        }
    }
}

#[inline]
fn bump(sevs: &mut [FaceSeverity], fi: usize, cand: FaceSeverity) {
    if fi < sevs.len() && cand > sevs[fi] {
        sevs[fi] = cand;
    }
}

#[inline]
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

pub fn audit_mesh(
    mesh: &PolyMesh,
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &DfmOptions,
) -> DfmReport {
    let mut checks = BTreeMap::new();
    let mut issues = Vec::new();
    let mut stats = PrintStats::default();
    let mut face_severities = vec![FaceSeverity::Ok; mesh.faces.len()];

    let has_oob_index = mesh
        .faces
        .iter()
        .any(|f| f.verts.iter().any(|&vi| vi >= mesh.verts.len()));
    if mesh.verts.is_empty()
        || mesh.faces.is_empty()
        || mesh.verts.iter().any(|v| !v.is_finite())
        || has_oob_index
    {
        face_severities.fill(FaceSeverity::Critical);
        checks.insert("watertight".into(), DfmCheckStatus::Fail);
        for key in [
            "build_volume",
            "overhangs",
            "floating_islands",
            "bridges",
            "wall_thickness",
            "bed_adhesion",
            "clearance",
            "material_and_swaps",
        ] {
            checks.insert(key.into(), DfmCheckStatus::Skipped);
        }
        issues.push(DfmIssue {
            check: "watertight".into(),
            severity: FaceSeverity::Critical,
            message: "mesh is empty, contains non-finite vertex coordinates, or has out-of-bounds vertex indices".into(),
            count: mesh.faces.len().max(1),
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
        return DfmReport {
            printable: false,
            printer_id: printer.id.into(),
            material_id: material.id.into(),
            checks,
            issues,
            stats,
            face_severities,
        };
    }

    let layer_h = options
        .layer_height_mm
        .unwrap_or(printer.default_layer_height_mm)
        .max(0.01);
    let nozzle_mm = options
        .nozzle_mm
        .unwrap_or(printer.default_nozzle_mm)
        .max(0.01);

    let inv = MeshInvariants::compute(mesh);
    let adj = mesh.build_adjacency();
    let n_faces = mesh.faces.len();

    let mut face_normals = Vec::with_capacity(n_faces);
    let mut face_areas = Vec::with_capacity(n_faces);
    let mut face_z_bounds = Vec::with_capacity(n_faces);
    let mut face_aabbs = Vec::with_capacity(n_faces);
    for fi in 0..n_faces {
        face_normals.push(mesh.face_normal(fi));
        face_areas.push(mesh.face_area(fi));
        let mut f_bb = Aabb::empty();
        for &vi in &mesh.faces[fi].verts {
            if vi < mesh.verts.len() {
                f_bb.include(mesh.verts[vi]);
            }
        }
        let z_pair = if f_bb.is_valid() {
            (f_bb.min.z, f_bb.max.z)
        } else {
            (0.0, 0.0)
        };
        face_z_bounds.push(z_pair);
        face_aabbs.push(f_bb);
    }

    stats.volume_mm3 = finite_or_zero(inv.volume);
    stats.volume_cm3 = stats.volume_mm3 * 1e-3;
    stats.surface_area_mm2 = finite_or_zero(inv.surface_area);
    stats.bbox_min_mm = inv.bbox_min;
    stats.bbox_max_mm = inv.bbox_max;
    stats.size_mm = inv.size;

    // -------------------------------------------------------------------------
    // Check 1: Watertight & Manifold
    // -------------------------------------------------------------------------
    let is_watertight_ok = inv.watertight
        && inv.consistent_winding
        && inv.non_manifold_edges == 0
        && inv.boundary_edges == 0
        && inv.nan_verts == 0
        && !inv.has_negligible_volume();
    if is_watertight_ok {
        checks.insert("watertight".into(), DfmCheckStatus::Pass);
    } else {
        let mut bad_faces = BTreeSet::new();
        for inc in adj.edge_faces.values() {
            if inc.len() != 2 {
                for &fi in inc {
                    bad_faces.insert(fi);
                }
            }
        }
        for (&(u, v), &cnt) in &adj.directed_counts {
            if cnt > 1 || !adj.directed_counts.contains_key(&(v, u)) {
                let ek = if u < v { (u, v) } else { (v, u) };
                if let Some(inc) = adj.edge_faces.get(&ek) {
                    for &fi in inc {
                        bad_faces.insert(fi);
                    }
                }
            }
        }
        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.verts
                .iter()
                .any(|&vi| vi >= mesh.verts.len() || !mesh.verts[vi].is_finite())
            {
                bad_faces.insert(fi);
            }
        }
        if bad_faces.is_empty() && inv.has_negligible_volume() {
            for fi in 0..n_faces {
                bad_faces.insert(fi);
            }
        }
        for &fi in &bad_faces {
            bump(&mut face_severities, fi, FaceSeverity::Critical);
        }
        let affected: Vec<usize> = bad_faces.into_iter().collect();
        checks.insert("watertight".into(), DfmCheckStatus::Fail);
        issues.push(DfmIssue {
            check: "watertight".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "mesh is not a valid watertight solid (B={}, NM={}, consistent_winding={}, nan_verts={}, signed_vol={:.3} mm^3)",
                inv.boundary_edges,
                inv.non_manifold_edges,
                inv.consistent_winding,
                inv.nan_verts,
                inv.signed_volume
            ),
            count: affected.len().max(1),
            affected_faces: affected,
            location_mm: None,
            measured_value: Some(inv.signed_volume),
            threshold_value: None,
        });
    }

    // -------------------------------------------------------------------------
    // Check 2: Build Volume & Exclusion Zones
    // -------------------------------------------------------------------------
    let usable_ox = printer.usable_origin_offset_mm[0];
    let usable_oy = printer.usable_origin_offset_mm[1];
    let usable_cx = usable_ox + 0.5 * printer.build_volume_mm[0];
    let usable_cy = usable_oy + 0.5 * printer.build_volume_mm[1];

    let (dx, dy) = if options.plate_center_xy {
        (
            usable_cx - 0.5 * (inv.bbox_min[0] + inv.bbox_max[0]),
            usable_cy - 0.5 * (inv.bbox_min[1] + inv.bbox_max[1]),
        )
    } else {
        let dx = if inv.bbox_min[0] >= 0.0 {
            0.0
        } else {
            usable_cx - 0.5 * (inv.bbox_min[0] + inv.bbox_max[0])
        };
        let dy = if inv.bbox_min[1] >= 0.0 {
            0.0
        } else {
            usable_cy - 0.5 * (inv.bbox_min[1] + inv.bbox_max[1])
        };
        (dx, dy)
    };
    let dz = -inv.bbox_min[2];

    let sx = inv.size[0];
    let sy = inv.size[1];
    let sz = inv.size[2];
    let bx = printer.build_volume_mm[0];
    let by = printer.build_volume_mm[1];
    let bz = printer.build_volume_mm[2];

    let eps_fit = 1e-4;
    let dims_fit = sx <= bx + eps_fit && sy <= by + eps_fit && sz <= bz + eps_fit;
    let mut oob_faces = BTreeSet::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for &vi in &f.verts {
            if vi >= mesh.verts.len() {
                continue;
            }
            let p = mesh.verts[vi];
            let px = p.x + dx;
            let py = p.y + dy;
            let pz = p.z + dz;
            if px < usable_ox - eps_fit
                || px > usable_ox + bx + eps_fit
                || py < usable_oy - eps_fit
                || py > usable_oy + by + eps_fit
                || pz < -eps_fit
                || pz > bz + eps_fit
            {
                oob_faces.insert(fi);
                break;
            }
        }
    }

    let mut build_vol_failed = false;
    if !dims_fit || !oob_faces.is_empty() {
        build_vol_failed = true;
        for &fi in &oob_faces {
            bump(&mut face_severities, fi, FaceSeverity::Critical);
        }
        let rot_hint = if (sx > bx || sy > by) && sy <= bx + eps_fit && sx <= by + eps_fit && sz <= bz + eps_fit {
            " (fits if rotated 90 deg around Z)"
        } else {
            ""
        };
        let affected: Vec<usize> = oob_faces.into_iter().collect();
        issues.push(DfmIssue {
            check: "build_volume".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "part dimensions [{:.2} x {:.2} x {:.2}] mm exceed usable build volume [{:.2} x {:.2} x {:.2}] mm on {}{}",
                sx, sy, sz, bx, by, bz, printer.id, rot_hint
            ),
            count: affected.len().max(1),
            affected_faces: affected,
            location_mm: None,
            measured_value: Some(sx.max(sy).max(sz)),
            threshold_value: Some(bx.min(by).min(bz)),
        });
    }

    let shift = Vec3::new(dx, dy, dz);
    for ez in printer.exclusion_zones {
        let mut hit_faces = Vec::new();
        let pad = 1e-4;
        let ez_zmax = ez
            .z_max_mm
            .unwrap_or((inv.bbox_max[2] + dz + 1.0).max(bz + 1.0))
            - pad;
        let ez_box = Aabb {
            min: Vec3::new(ez.x_min_mm + pad, ez.y_min_mm + pad, ez.z_min_mm + pad),
            max: Vec3::new(ez.x_max_mm - pad, ez.y_max_mm - pad, ez_zmax),
        };
        if !ez_box.is_valid() {
            continue;
        }
        for (fi, f_bb) in face_aabbs.iter().enumerate() {
            if !f_bb.is_valid() {
                continue;
            }
            let fx0 = f_bb.min.x + dx;
            let fx1 = f_bb.max.x + dx;
            let fy0 = f_bb.min.y + dy;
            let fy1 = f_bb.max.y + dy;
            let fz0 = f_bb.min.z + dz;
            let fz1 = f_bb.max.z + dz;
            if fx1 <= ez_box.min.x
                || fx0 >= ez_box.max.x
                || fy1 <= ez_box.min.y
                || fy0 >= ez_box.max.y
                || fz1 <= ez_box.min.z
                || fz0 >= ez_box.max.z
            {
                continue;
            }
            let overlaps = mesh.triangulate_face(fi).into_iter().any(|[ia, ib, ic]| {
                ia < mesh.verts.len()
                    && ib < mesh.verts.len()
                    && ic < mesh.verts.len()
                    && tri_overlaps_aabb(
                        mesh.verts[ia] + shift,
                        mesh.verts[ib] + shift,
                        mesh.verts[ic] + shift,
                        &ez_box,
                    )
            });
            if overlaps {
                bump(&mut face_severities, fi, FaceSeverity::Critical);
                hit_faces.push(fi);
            }
        }
        if !hit_faces.is_empty() {
            build_vol_failed = true;
            issues.push(DfmIssue {
                check: "build_volume".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "part overlaps printer exclusion zone '{}' ({})",
                    ez.name, ez.reason
                ),
                count: hit_faces.len(),
                affected_faces: hit_faces,
                location_mm: Some([
                    0.5 * (ez.x_min_mm + ez.x_max_mm),
                    0.5 * (ez.y_min_mm + ez.y_max_mm),
                    ez.z_min_mm,
                ]),
                measured_value: None,
                threshold_value: None,
            });
        }
    }

    checks.insert(
        "build_volume".into(),
        if build_vol_failed {
            DfmCheckStatus::Fail
        } else {
            DfmCheckStatus::Pass
        },
    );

    // -------------------------------------------------------------------------
    // Check 7 (early pass for bed faces): Bed Adhesion & Tipping Stability
    // -------------------------------------------------------------------------
    let bed_eval = evaluate_part_bed_adhesion(mesh, &inv, layer_h, &face_normals, &face_areas, &face_z_bounds);
    let z_min = bed_eval.z_min;
    let bed_tol = bed_eval.bed_tol;
    let is_bed_face = bed_eval.is_bed_face;
    let bed_area = bed_eval.bed_area;
    let com = bed_eval.com;
    let h_to_w = bed_eval.h_to_w;
    let com_inside = bed_eval.com_inside;

    for (fi, &is_bed) in is_bed_face.iter().enumerate() {
        if is_bed {
            bump(&mut face_severities, fi, FaceSeverity::BedContact);
        }
    }

    stats.com_mm = com.to_array();
    stats.bed_contact_area_mm2 = finite_or_zero(bed_area);
    stats.height_to_width_ratio = finite_or_zero(h_to_w);

    let mut bed_status = DfmCheckStatus::Pass;

    if printer.tech == Tech::Fdm && !com_inside {
        bed_status = DfmCheckStatus::Fail;
        issues.push(DfmIssue {
            check: "bed_adhesion".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "center of mass ({:.2}, {:.2}, {:.2}) mm projects outside bed contact footprint — part will tip",
                com.x, com.y, com.z
            ),
            count: 1,
            affected_faces: (0..n_faces).filter(|&fi| is_bed_face[fi]).collect(),
            location_mm: Some(com.to_array()),
            measured_value: Some(bed_area),
            threshold_value: None,
        });
    }

    if printer.tech == Tech::Fdm {
        if bed_area < 4.0 {
            bed_status = DfmCheckStatus::Fail;
            let bed_faces: Vec<usize> = (0..n_faces).filter(|&fi| is_bed_face[fi]).collect();
            for &fi in &bed_faces {
                bump(&mut face_severities, fi, FaceSeverity::Critical);
            }
            issues.push(DfmIssue {
                check: "bed_adhesion".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "bed contact area is {:.2} mm^2 (< 4.0 mm^2; point/edge contact requires re-orientation or raft)",
                    bed_area
                ),
                count: bed_faces.len().max(1),
                affected_faces: bed_faces,
                location_mm: Some([com.x, com.y, z_min]),
                measured_value: Some(bed_area),
                threshold_value: Some(4.0),
            });
        } else if bed_area < 100.0 {
            if bed_status == DfmCheckStatus::Pass {
                bed_status = DfmCheckStatus::Warn;
            }
            issues.push(DfmIssue {
                check: "bed_adhesion".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "low bed contact area ({:.2} mm^2 < 100.0 mm^2); consider brim or re-orientation",
                    bed_area
                ),
                count: 1,
                affected_faces: (0..n_faces).filter(|&fi| is_bed_face[fi]).collect(),
                location_mm: Some([com.x, com.y, z_min]),
                measured_value: Some(bed_area),
                threshold_value: Some(100.0),
            });
        }

        let max_aspect = if matches!(printer.kinematics, crate::print::profiles::Kinematics::Bedslinger) {
            3.0
        } else {
            4.0
        };
        if h_to_w > max_aspect {
            if bed_status == DfmCheckStatus::Pass {
                bed_status = DfmCheckStatus::Warn;
            }
            issues.push(DfmIssue {
                check: "bed_adhesion".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "tall/slender height-to-width ratio {:.2} exceeds {:.1} ({:?}); risk of wobble or bed detachment",
                    h_to_w, max_aspect, printer.kinematics
                ),
                count: 1,
                affected_faces: Vec::new(),
                location_mm: Some(com.to_array()),
                measured_value: Some(h_to_w),
                threshold_value: Some(max_aspect),
            });
        }
    }
    checks.insert("bed_adhesion".into(), bed_status);

    // -------------------------------------------------------------------------
    // Check 5: Bridge Spans vs Unsupported Ceilings
    // -------------------------------------------------------------------------
    let max_bridge_mm = options
        .max_bridge_mm
        .unwrap_or_else(|| printer.max_bridge_mm.min(material.max_bridge_mm));

    let mut is_ceiling_face = vec![false; n_faces];
    let mut is_bridge_face = vec![false; n_faces];
    for fi in 0..n_faces {
        if !is_bed_face[fi] && face_normals[fi].z < -0.98 && face_z_bounds[fi].0 > z_min + bed_tol {
            is_ceiling_face[fi] = true;
        }
    }

    let mut visited_ceiling = vec![false; n_faces];
    let mut bridge_count = 0usize;
    let mut unsupported_ceiling_count = 0usize;
    let mut bridge_status = DfmCheckStatus::Pass;

    for start_fi in 0..n_faces {
        if !is_ceiling_face[start_fi] || visited_ceiling[start_fi] {
            continue;
        }
        // BFS connected coplanar ceiling faces
        let mut cluster = Vec::new();
        let mut queue = vec![start_fi];
        visited_ceiling[start_fi] = true;
        let z_ref = mesh.face_centroid(start_fi).z;

        while let Some(cur) = queue.pop() {
            cluster.push(cur);
            let verts = &mesh.faces[cur].verts;
            for i in 0..verts.len() {
                let u = verts[i];
                let v = verts[(i + 1) % verts.len()];
                let ek = if u < v { (u, v) } else { (v, u) };
                if let Some(inc) = adj.edge_faces.get(&ek) {
                    for &nf in inc {
                        if nf != cur
                            && is_ceiling_face[nf]
                            && !visited_ceiling[nf]
                            && (mesh.face_centroid(nf).z - z_ref).abs() <= 0.1
                        {
                            visited_ceiling[nf] = true;
                            queue.push(nf);
                        }
                    }
                }
            }
        }

        let cluster_set: BTreeSet<usize> = cluster.iter().copied().collect();
        let cluster_area: f64 = cluster.iter().map(|&fi| face_areas[fi]).sum();
        if cluster_area < 1e-4 {
            continue;
        }
        let z_c = cluster.iter().map(|&fi| mesh.face_centroid(fi).z).sum::<f64>()
            / (cluster.len() as f64);

        // Classify boundary edges of cluster
        let mut support_edges: Vec<(usize, usize)> = Vec::new();
        let mut unsupported_edges: Vec<(usize, usize)> = Vec::new();
        let mut all_boundary_verts: BTreeSet<usize> = BTreeSet::new();
        let mut unsupported_verts: BTreeSet<usize> = BTreeSet::new();

        for &fi in &cluster {
            let verts = &mesh.faces[fi].verts;
            for i in 0..verts.len() {
                let u = verts[i];
                let v = verts[(i + 1) % verts.len()];
                let ek = if u < v { (u, v) } else { (v, u) };
                let Some(inc) = adj.edge_faces.get(&ek) else {
                    continue;
                };
                let in_cluster = inc.iter().filter(|f| cluster_set.contains(f)).count();
                if in_cluster != 1 {
                    continue;
                }
                all_boundary_verts.insert(u);
                all_boundary_verts.insert(v);

                let downward_supported = inc.iter().any(|&adj_f| {
                    !cluster_set.contains(&adj_f)
                        && edge_is_downward_supported_by_face(
                            mesh,
                            adj_f,
                            face_normals[adj_f],
                            u,
                            v,
                            z_c,
                            layer_h,
                        )
                });
                if downward_supported {
                    support_edges.push((u, v));
                } else {
                    unsupported_edges.push((u, v));
                    unsupported_verts.insert(u);
                    unsupported_verts.insert(v);
                }
            }
        }

        if printer.tech == Tech::Sls {
            for &fi in &cluster {
                is_bridge_face[fi] = true;
                bump(&mut face_severities, fi, FaceSeverity::Bridge);
            }
            bridge_count += cluster.len();
            continue;
        }

        let chains = build_edge_chains(&support_edges);

        // Determine whether this is an unsupported ceiling/cantilever or a bridge with a span
        let mut is_unsupported = false;
        let mut span_mm = 0.0f64;

        if chains.is_empty() {
            is_unsupported = true;
        } else if chains.len() == 1 {
            let (ref chain_verts, is_closed) = chains[0];
            if is_closed && unsupported_verts.is_empty() {
                let pts_2d: Vec<(f64, f64)> = all_boundary_verts
                    .iter()
                    .filter_map(|&vi| mesh.verts.get(vi).map(|p| (p.x, p.y)))
                    .collect();
                let hull_c = convex_hull_2d(&pts_2d);
                span_mm = if hull_c.len() >= 3 {
                    min_hull_caliper_width(&hull_c)
                } else {
                    0.0
                };
            } else if is_closed {
                is_unsupported = true;
            } else {
                // Single open chain: check if support vertices are collinear or if any free corner lies outside support hull
                let c_pts: Vec<(f64, f64)> = chain_verts
                    .iter()
                    .filter_map(|&vi| mesh.verts.get(vi).map(|p| (p.x, p.y)))
                    .collect();
                let support_hull = convex_hull_2d(&c_pts);
                let free_corner_outside_hull = support_hull.len() < 3
                    || hull_area_2d(&support_hull) < 1e-6
                    || unsupported_verts.iter().any(|&vi| {
                        mesh.verts.get(vi).is_some_and(|p| {
                            !point_in_convex_hull_2d((p.x, p.y), &support_hull, 0.5 * nozzle_mm)
                        })
                    });
                if is_nearly_collinear_2d(&c_pts, 0.5) || free_corner_outside_hull {
                    is_unsupported = true;
                } else {
                    // Multi-sided open U-shaped alcove: measure max excursion and open chord gap
                    let max_d = unsupported_verts
                        .iter()
                        .filter_map(|&vi| mesh.verts.get(vi))
                        .map(|p| min_dist_to_points_2d((p.x, p.y), &c_pts))
                        .fold(0.0f64, f64::max);
                    let chord_gap = match (c_pts.first(), c_pts.last()) {
                        (Some(a), Some(b)) => (b.0 - a.0).hypot(b.1 - a.1),
                        _ => 0.0,
                    };
                    span_mm = (2.0 * max_d).max(chord_gap);
                }
            }
        } else {
            // 2+ support chains: compute combined support hull, worst gap between chains, and worst unsupported ceiling excursion
            let chain_pts: Vec<Vec<(f64, f64)>> = chains
                .iter()
                .map(|c| {
                    c.0.iter()
                        .filter_map(|&vi| mesh.verts.get(vi).map(|p| (p.x, p.y)))
                        .collect()
                })
                .collect();
            let all_support_pts: Vec<(f64, f64)> =
                chain_pts.iter().flat_map(|c| c.iter().copied()).collect();
            let combined_hull = convex_hull_2d(&all_support_pts);
            let free_corner_outside_hull = !unsupported_verts.is_empty()
                && (combined_hull.len() < 3
                    || hull_area_2d(&combined_hull) < 1e-6
                    || unsupported_verts.iter().any(|&vi| {
                        mesh.verts.get(vi).is_some_and(|p| {
                            !point_in_convex_hull_2d((p.x, p.y), &combined_hull, 0.5 * nozzle_mm)
                        })
                    }));
            if free_corner_outside_hull {
                is_unsupported = true;
            }
            let mut max_chain_gap = 0.0f64;
            for i in 0..chain_pts.len() {
                let mut nearest_from_i = f64::INFINITY;
                for j in 0..chain_pts.len() {
                    if i == j {
                        continue;
                    }
                    let d = chain_gap_2d(&chain_pts[i], &chain_pts[j]);
                    if d < nearest_from_i {
                        nearest_from_i = d;
                    }
                }
                if nearest_from_i.is_finite() && nearest_from_i > max_chain_gap {
                    max_chain_gap = nearest_from_i;
                }
            }

            let mut max_ceiling_dist = 0.0f64;
            let dist_to_chains = |q: (f64, f64)| -> f64 {
                chain_pts
                    .iter()
                    .map(|c| min_pt_to_polyline_2d(q, c))
                    .fold(f64::INFINITY, f64::min)
            };
            for &(u, v) in &unsupported_edges {
                if u >= mesh.verts.len() || v >= mesh.verts.len() {
                    continue;
                }
                let pa = (mesh.verts[u].x, mesh.verts[u].y);
                let pb = (mesh.verts[v].x, mesh.verts[v].y);
                let elen = (pb.0 - pa.0).hypot(pb.1 - pa.1);
                let segs = if elen > 2.0 {
                    (elen / 2.0).ceil().clamp(2.0, 16.0) as usize
                } else {
                    2usize
                };
                for s in 0..=segs {
                    let t = s as f64 / segs as f64;
                    let q = (pa.0 + t * (pb.0 - pa.0), pa.1 + t * (pb.1 - pa.1));
                    let d = dist_to_chains(q);
                    if d.is_finite() && d > max_ceiling_dist {
                        max_ceiling_dist = d;
                    }
                }
            }
            for &fi in &cluster {
                for [ia, ib, ic] in mesh.triangulate_face(fi) {
                    if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                        continue;
                    }
                    let c3 = (mesh.verts[ia] + mesh.verts[ib] + mesh.verts[ic]) * (1.0 / 3.0);
                    let d = dist_to_chains((c3.x, c3.y));
                    if d.is_finite() && d > max_ceiling_dist {
                        max_ceiling_dist = d;
                    }
                }
            }
            span_mm = max_chain_gap.max(2.0 * max_ceiling_dist);
        }

        if is_unsupported {
            let sev = if cluster_area > 4.0 * nozzle_mm * nozzle_mm {
                FaceSeverity::Critical
            } else {
                FaceSeverity::Warning
            };
            for &fi in &cluster {
                bump(&mut face_severities, fi, sev);
            }
            unsupported_ceiling_count += cluster.len();
            if sev == FaceSeverity::Critical {
                bridge_status = DfmCheckStatus::Fail;
            } else if bridge_status == DfmCheckStatus::Pass {
                bridge_status = DfmCheckStatus::Warn;
            }
            let c_pt = mesh.face_centroid(cluster[0]);
            issues.push(DfmIssue {
                check: "bridges".into(),
                severity: sev,
                message: format!(
                    "unsupported downward ceiling / cantilever at z={:.2} mm (area {:.2} mm^2) requires supports",
                    z_c, cluster_area
                ),
                count: cluster.len(),
                affected_faces: cluster,
                location_mm: Some(c_pt.to_array()),
                measured_value: Some(cluster_area),
                threshold_value: Some(0.0),
            });
        } else if span_mm <= max_bridge_mm + 1e-4 {
            for &fi in &cluster {
                is_bridge_face[fi] = true;
                bump(&mut face_severities, fi, FaceSeverity::Bridge);
            }
            bridge_count += cluster.len();
        } else {
            let sev = if span_mm > 1.5 * max_bridge_mm || printer.tech == Tech::Msla {
                FaceSeverity::Critical
            } else {
                FaceSeverity::Warning
            };
            for &fi in &cluster {
                bump(&mut face_severities, fi, sev);
            }
            if sev == FaceSeverity::Critical {
                bridge_status = DfmCheckStatus::Fail;
            } else if bridge_status == DfmCheckStatus::Pass {
                bridge_status = DfmCheckStatus::Warn;
            }
            let c_pt = mesh.face_centroid(cluster[0]);
            issues.push(DfmIssue {
                check: "bridges".into(),
                severity: sev,
                message: format!(
                    "bridge span {:.2} mm exceeds safe limit {:.2} mm at z={:.2} mm",
                    span_mm, max_bridge_mm, z_c
                ),
                count: cluster.len(),
                affected_faces: cluster,
                location_mm: Some(c_pt.to_array()),
                measured_value: Some(span_mm),
                threshold_value: Some(max_bridge_mm),
            });
        }
    }
    stats.bridge_face_count = bridge_count;
    stats.unsupported_ceiling_count = unsupported_ceiling_count;
    checks.insert("bridges".into(), bridge_status);

    // -------------------------------------------------------------------------
    // Check 3: Overhang Angles
    // -------------------------------------------------------------------------
    let limit_deg = options
        .overhang_deg
        .unwrap_or_else(|| printer.default_overhang_deg.min(material.max_overhang_deg));

    if printer.tech == Tech::Sls || limit_deg >= 89.9 {
        checks.insert("overhangs".into(), DfmCheckStatus::Pass);
    } else {
        let nz_warn = -limit_deg.to_radians().sin();
        let nz_crit = -(limit_deg + 15.0).min(85.0).to_radians().sin();

        let mut oh_faces = Vec::new();
        let mut oh_area = 0.0f64;
        let mut oh_crit_area = 0.0f64;
        let mut worst_nz = 0.0f64;

        for fi in 0..n_faces {
            if is_bed_face[fi] || is_bridge_face[fi] || is_ceiling_face[fi] {
                continue;
            }
            let nz = face_normals[fi].z;
            if nz < nz_warn {
                let area = face_areas[fi];
                oh_faces.push(fi);
                oh_area += area;
                if nz < worst_nz {
                    worst_nz = nz;
                }
                if nz < nz_crit {
                    oh_crit_area += area;
                    bump(&mut face_severities, fi, FaceSeverity::Critical);
                } else {
                    bump(&mut face_severities, fi, FaceSeverity::Warning);
                }
            }
        }

        stats.overhang_face_count = oh_faces.len();
        stats.overhang_area_mm2 = finite_or_zero(oh_area);

        let min_sig_area = (layer_h * nozzle_mm).min(1.0);
        if oh_faces.is_empty() || (oh_area < 1.0 && oh_area < min_sig_area) {
            checks.insert("overhangs".into(), DfmCheckStatus::Pass);
        } else if oh_crit_area >= 4.0 {
            let worst_deg = (-worst_nz).clamp(-1.0, 1.0).asin().to_degrees();
            checks.insert("overhangs".into(), DfmCheckStatus::Fail);
            issues.push(DfmIssue {
                check: "overhangs".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "severe overhangs up to {:.1} deg from vertical (limit {:.1} deg, {:.2} mm^2 across {} faces)",
                    worst_deg,
                    limit_deg,
                    oh_area,
                    oh_faces.len()
                ),
                count: oh_faces.len(),
                affected_faces: oh_faces,
                location_mm: None,
                measured_value: Some(worst_deg),
                threshold_value: Some(limit_deg),
            });
        } else {
            let worst_deg = (-worst_nz).clamp(-1.0, 1.0).asin().to_degrees();
            checks.insert("overhangs".into(), DfmCheckStatus::Warn);
            issues.push(DfmIssue {
                check: "overhangs".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "moderate overhangs up to {:.1} deg from vertical (limit {:.1} deg, {:.2} mm^2)",
                    worst_deg, limit_deg, oh_area
                ),
                count: oh_faces.len(),
                affected_faces: oh_faces,
                location_mm: None,
                measured_value: Some(worst_deg),
                threshold_value: Some(limit_deg),
            });
        }
    }

    // -------------------------------------------------------------------------
    // Check 4: Floating Islands (Prong A Vertex-Plateau DSU + Prong B 2D Slice Contours)
    // -------------------------------------------------------------------------
    if printer.tech == Tech::Sls {
        checks.insert("floating_islands".into(), DfmCheckStatus::Pass);
    } else {
        let mut island_faces = BTreeSet::new();
        let mut island_locations: Vec<[f64; 3]> = Vec::new();
        let mut plateau_z_levels: Vec<f64> = Vec::new();

        // Prong A: Vertex-Plateau Local Z-Minima
        let n_verts = mesh.verts.len();
        let mut dsu: Vec<usize> = (0..n_verts).collect();
        for &(u, v) in adj.edge_faces.keys() {
            if u < n_verts
                && v < n_verts
                && (mesh.verts[u].z - mesh.verts[v].z).abs() <= 1e-4
            {
                dsu_union(&mut dsu, u, v);
            }
        }
        let mut plateau_verts: HashMap<usize, Vec<usize>> = HashMap::new();
        for vi in 0..n_verts {
            let root = dsu_find(&mut dsu, vi);
            plateau_verts.entry(root).or_default().push(vi);
        }

        // Build vertex->neighbors adjacency from edge keys
        let mut vert_neighbors: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
        for &(u, v) in adj.edge_faces.keys() {
            if u < n_verts && v < n_verts {
                vert_neighbors[u].push(v);
                vert_neighbors[v].push(u);
            }
        }
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
        for (fi, f) in mesh.faces.iter().enumerate() {
            for &vi in &f.verts {
                if vi < n_verts {
                    vert_faces[vi].push(fi);
                }
            }
        }

        for p_verts in plateau_verts.values() {
            let z_p = p_verts
                .iter()
                .map(|&vi| mesh.verts[vi].z)
                .fold(f64::INFINITY, f64::min);
            if z_p <= z_min + bed_tol {
                continue;
            }
            let root_p = dsu_find(&mut dsu, p_verts[0]);
            let mut has_lower_neighbor = false;
            for &vi in p_verts {
                for &nb in &vert_neighbors[vi] {
                    if dsu_find(&mut dsu, nb) != root_p && mesh.verts[nb].z < z_p - 1e-4 {
                        has_lower_neighbor = true;
                        break;
                    }
                }
                if has_lower_neighbor {
                    break;
                }
            }
            let mut has_downward_face = false;
            for &vi in p_verts {
                for &fi in &vert_faces[vi] {
                    if face_normals[fi].z < -1e-3 {
                        has_downward_face = true;
                        break;
                    }
                }
                if has_downward_face {
                    break;
                }
            }
            if !has_lower_neighbor && has_downward_face {
                plateau_z_levels.push(z_p);
                let mut sum_x = 0.0;
                let mut sum_y = 0.0;
                for &vi in p_verts {
                    sum_x += mesh.verts[vi].x;
                    sum_y += mesh.verts[vi].y;
                    for &fi in &vert_faces[vi] {
                        island_faces.insert(fi);
                    }
                }
                let inv_len = 1.0 / (p_verts.len() as f64);
                island_locations.push([sum_x * inv_len, sum_y * inv_len, z_p]);
            }
        }

        // Prong B: Custom 2D Slice-Contour Extractor & Winding-Number XY Overlap
        let z_max = inv.bbox_max[2];
        if sz > layer_h * 0.5 {
            let mut z_sched = Vec::new();
            let dz_step = options
                .slice_step_mm
                .unwrap_or_else(|| (sz / 48.0).clamp(layer_h * 2.0, 2.5))
                .max(0.05);
            z_sched.push(z_min + 0.25 * layer_h);
            let mut z_cur = z_min + dz_step;
            while z_cur < z_max - 1e-4 && z_sched.len() < 96 {
                z_sched.push(z_cur);
                z_cur += dz_step;
            }
            for &zp in &plateau_z_levels {
                let z_above = zp + 0.25 * layer_h;
                if z_above > z_min + 1e-4 && z_above < z_max - 1e-4 {
                    z_sched.push(z_above);
                }
            }
            for fi in 0..n_faces {
                if face_normals[fi].z.abs() > 0.98 {
                    let z_above = face_z_bounds[fi].0 + 0.25 * layer_h;
                    if z_above > z_min + 1e-4 && z_above < z_max - 1e-4 {
                        z_sched.push(z_above);
                    }
                }
            }
            z_sched.sort_by(|a, b| a.total_cmp(b));
            let mut dedup_z: Vec<f64> = Vec::with_capacity(z_sched.len());
            for z in z_sched {
                if dedup_z.last().is_none_or(|&prev| (z - prev).abs() > 1e-3) {
                    dedup_z.push(z);
                }
                if dedup_z.len() >= 128 {
                    break;
                }
            }

            let support_tol = (0.5 * nozzle_mm).max(0.15);
            let mut prev_z = dedup_z.first().copied().unwrap_or(z_min);
            let mut prev_loops: Vec<SliceLoop> = if let Some(&z0) = dedup_z.first() {
                extract_slice_loops(mesh, z0)
            } else {
                Vec::new()
            };

            for &zk in dedup_z.iter().skip(1) {
                let cur_loops = extract_slice_loops(mesh, zk);
                let mut refine_loops_cache: Option<Vec<SliceLoop>> = None;
                for lp in &cur_loops {
                    if lp.is_hole || lp.pts.len() < 3 {
                        continue;
                    }
                    if !is_loop_supported_by_prev(lp, &cur_loops, &prev_loops, support_tol) {
                        let supported_at_layer = if zk - prev_z > layer_h + 1e-6 {
                            let z_ref = (zk - layer_h).max(z_min + 0.25 * layer_h);
                            let ref_loops = refine_loops_cache
                                .get_or_insert_with(|| extract_slice_loops(mesh, z_ref));
                            is_loop_supported_by_prev(lp, &cur_loops, ref_loops, support_tol)
                        } else {
                            false
                        };
                        if !supported_at_layer {
                            for &fi in &lp.face_indices {
                                island_faces.insert(fi);
                            }
                            if let Some(p0) = lp.pts.first() {
                                island_locations.push([p0.0, p0.1, zk]);
                            }
                        }
                    }
                }
                prev_loops = cur_loops;
                prev_z = zk;
            }
        }

        if island_faces.is_empty() {
            checks.insert("floating_islands".into(), DfmCheckStatus::Pass);
        } else {
            for &fi in &island_faces {
                bump(&mut face_severities, fi, FaceSeverity::Critical);
            }
            let island_count = island_locations.len().max(1);
            stats.floating_island_count = island_count;
            let loc = island_locations.first().copied();
            let affected: Vec<usize> = island_faces.into_iter().collect();
            checks.insert("floating_islands".into(), DfmCheckStatus::Fail);
            issues.push(DfmIssue {
                check: "floating_islands".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "detected {} floating island region(s) disconnected from underlying layers/bed",
                    island_count
                ),
                count: island_count,
                affected_faces: affected,
                location_mm: loc,
                measured_value: Some(island_count as f64),
                threshold_value: Some(0.0),
            });
        }
    }

    // -------------------------------------------------------------------------
    // Check 6: Minimum Wall Thickness (5-Ray Cone BVH)
    // -------------------------------------------------------------------------
    let min_wall = options
        .min_wall_mm
        .unwrap_or_else(|| printer.min_wall_mm.max(material.min_wall_mm));

    if options.skip_wall_thickness {
        checks.insert("wall_thickness".into(), DfmCheckStatus::Skipped);
    } else {
        let bvh = TriBvh::build(mesh);
        let cone_angle = 12.0f64.to_radians();
        let cos_a = cone_angle.cos();
        let sin_a = cone_angle.sin();
        let cos_20 = 20.0f64.to_radians().cos();
        let edge_margin = 1.05 * min_wall;
        let large_face_area_thresh = (4.0 * min_wall).powi(2);
        let mut extra_sample_budget = 4096usize;

        let (patches, face_to_patch) =
            build_planar_patches(mesh, &adj, &face_normals, &face_areas);

        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
        for (fi, f) in mesh.faces.iter().enumerate() {
            for &vi in &f.verts {
                if vi < mesh.verts.len() {
                    vert_faces[vi].push(fi);
                }
            }
        }
        let mut vert_neighbors: Vec<Vec<(usize, f64)>> = vec![Vec::new(); mesh.verts.len()];
        for &(u, v) in adj.edge_faces.keys() {
            if u < mesh.verts.len() && v < mesh.verts.len() && u != v {
                let len = (mesh.verts[v] - mesh.verts[u]).len();
                if len.is_finite() {
                    vert_neighbors[u].push((v, len));
                    vert_neighbors[v].push((u, len));
                }
            }
        }

        let mut t_face_min = vec![f64::INFINITY; n_faces];
        let mut sample_pts: Vec<(Vec3, usize)> = Vec::with_capacity(32);

        for (patch_idx, patch) in patches.iter().enumerate() {
            let n_out = patch.normal;
            if !n_out.is_finite() || n_out.len_sq() < 0.5 || patch.area < 1e-6 {
                continue;
            }
            let inward = -n_out;
            let (u, v) = ortho_basis(inward);
            let dirs = [
                inward,
                (inward * cos_a + u * sin_a).normalized(),
                (inward * cos_a - u * sin_a).normalized(),
                (inward * cos_a + v * sin_a).normalized(),
                (inward * cos_a - v * sin_a).normalized(),
            ];

            let patch_tris = collect_patch_triangles(mesh, patch);
            if patch_tris.is_empty() {
                continue;
            }

            sample_pts.clear();

            // Tier A: Primary interior sample + interior grid samples (respecting edge_margin)
            let primary_sample = if patch.faces.len() == 1
                && mesh.faces[patch.faces[0]].verts.len() <= 4
            {
                let fi = patch.faces[0];
                (mesh.face_centroid(fi), fi)
            } else {
                let mut best_d = -1.0f64;
                let mut best_area2 = -1.0f64;
                let mut best = None;
                for tri in &patch_tris {
                    let c3 = (tri.va + tri.vb + tri.vc) * (1.0 / 3.0);
                    let c2 = (
                        (tri.a2.0 + tri.b2.0 + tri.c2.0) / 3.0,
                        (tri.a2.1 + tri.b2.1 + tri.c2.1) / 3.0,
                    );
                    let d_bnd = min_dist_to_patch_boundary_2d(c2, &patch.boundary_edges);
                    let key_d = d_bnd.min(edge_margin);
                    if key_d > best_d + 1e-9
                        || ((key_d - best_d).abs() <= 1e-9 && tri.area2 > best_area2)
                    {
                        best_d = key_d;
                        best_area2 = tri.area2;
                        best = Some((c3, tri.face_idx));
                    }
                }
                best.unwrap_or_else(|| {
                    let fi = patch.faces[0];
                    (mesh.face_centroid(fi), fi)
                })
            };
            push_unique_sample(&mut sample_pts, primary_sample.0, primary_sample.1);

            if patch.area > large_face_area_thresh && extra_sample_budget > 0 {
                let added = collect_patch_interior_samples(
                    patch,
                    &patch_tris,
                    min_wall,
                    extra_sample_budget.min(25),
                    &mut sample_pts,
                );
                extra_sample_budget = extra_sample_budget.saturating_sub(added);
            }

            // Tier B: Narrow-region or <= 20 deg convex edge per-face centroid fallback
            for &fi in &patch.faces {
                if face_areas[fi] < 1e-6 {
                    continue;
                }
                let c3 = mesh.face_centroid(fi);
                let d_vec = c3 - patch.origin;
                let c2 = (d_vec.dot(patch.u_axis), d_vec.dot(patch.v_axis));
                let Some((nearest_be, d_bnd)) =
                    nearest_patch_boundary_edge_2d(c2, &patch.boundary_edges)
                else {
                    continue;
                };
                if d_bnd < edge_margin {
                    let is_razor_convex = nearest_be.adj_face.is_some_and(|af| {
                        is_convex_boundary_edge(mesh, n_out, nearest_be, face_normals[af])
                            && n_out.dot(face_normals[af]) <= -cos_20
                    });
                    if is_razor_convex
                        || local_patch_width_2d(patch, c2, nearest_be, d_bnd) < 2.0 * min_wall
                    {
                        push_unique_sample(&mut sample_pts, c3, fi);
                    }
                }
            }

            // Tier C: Explicit < 20 deg convex razor-edge & narrow-cap blunt-razor inward probe
            for be in &patch.boundary_edges {
                let Some(af) = be.adj_face else {
                    continue;
                };
                if !is_convex_boundary_edge(mesh, n_out, be, face_normals[af]) {
                    continue;
                }
                let direct_razor = n_out.dot(face_normals[af]) <= -cos_20;
                let blunt_razor = !direct_razor
                    && is_blunt_razor_boundary_edge(
                        mesh,
                        &patches,
                        patch_idx,
                        be,
                        n_out,
                        min_wall,
                        cos_20,
                    );
                if !direct_razor && !blunt_razor {
                    continue;
                }
                let ex = be.b2.0 - be.a2.0;
                let ey = be.b2.1 - be.a2.1;
                let elen = ex.hypot(ey);
                if elen < 1e-9 {
                    continue;
                }
                let mid2 = (0.5 * (be.a2.0 + be.b2.0), 0.5 * (be.a2.1 + be.b2.1));
                let inward2 = (-ey / elen, ex / elen);
                let probe_ds = if blunt_razor {
                    [0.15 * min_wall, 0.5 * min_wall]
                } else {
                    [0.5 * min_wall, 0.15 * min_wall]
                };
                for probe_d in probe_ds {
                    let q = (mid2.0 + inward2.0 * probe_d, mid2.1 + inward2.1 * probe_d);
                    if let Some((pt3, owner_fi)) = find_pt_in_patch_tris(q, &patch_tris) {
                        push_unique_sample(&mut sample_pts, pt3, owner_fi);
                        break;
                    }
                }
            }

            // Tier D: Acute/opposing-face boundary vertex tip probes (catches < 20 deg pointed cones, pyramids & wide/chisel spearheads)
            collect_patch_vertex_tip_samples(
                mesh,
                patch_idx,
                patch,
                &patch_tris,
                &vert_faces,
                &vert_neighbors,
                &face_to_patch,
                &face_normals,
                cos_20,
                min_wall,
                32,
                &mut sample_pts,
            );

            for &(origin, owner_fi) in &sample_pts {
                for dir in dirs {
                    if let Some(hit) = bvh.raycast_min_t(origin, dir, 1e-7, Some(owner_fi)) {
                        if hit.face_idx < n_faces && face_to_patch[hit.face_idx] == patch_idx {
                            continue;
                        }
                        if dir.dot(hit.normal) <= 0.25 || n_out.dot(hit.normal) >= -0.25 {
                            continue;
                        }
                        if hit.t < min_wall
                            && is_watertight_ok
                            && inv.signed_volume > 0.0
                            && n_out.dot(hit.normal) > -cos_20
                            && (is_convex_corner_self_hit(
                                mesh,
                                &patches,
                                &face_to_patch,
                                patch_idx,
                                origin,
                                &hit,
                                min_wall,
                            ) || is_convex_apex_self_hit(
                                mesh,
                                &patches,
                                &face_to_patch,
                                patch_idx,
                                origin,
                                &hit,
                                min_wall,
                            ))
                        {
                            continue;
                        }
                        if hit.t < t_face_min[owner_fi] {
                            t_face_min[owner_fi] = hit.t;
                        }
                    }
                }
            }
        }

        let mut thin_crit_faces = Vec::new();
        let mut thin_warn_faces = Vec::new();
        let mut min_wall_measured = f64::INFINITY;

        for (fi, &t_face_min) in t_face_min.iter().enumerate() {
            if t_face_min.is_finite() {
                if t_face_min < min_wall_measured {
                    min_wall_measured = t_face_min;
                }
                if t_face_min < min_wall {
                    if t_face_min < 0.5 * min_wall {
                        bump(&mut face_severities, fi, FaceSeverity::Critical);
                        thin_crit_faces.push(fi);
                    } else {
                        bump(&mut face_severities, fi, FaceSeverity::Warning);
                        thin_warn_faces.push(fi);
                    }
                }
            }
        }

        stats.min_wall_measured_mm = if min_wall_measured.is_finite() {
            Some(min_wall_measured)
        } else {
            None
        };
        let total_thin = thin_crit_faces.len() + thin_warn_faces.len();
        stats.thin_wall_face_count = total_thin;

        if total_thin == 0 {
            checks.insert("wall_thickness".into(), DfmCheckStatus::Pass);
        } else if !thin_crit_faces.is_empty() {
            checks.insert("wall_thickness".into(), DfmCheckStatus::Fail);
            let mut all_thin = thin_crit_faces;
            all_thin.extend(thin_warn_faces);
            issues.push(DfmIssue {
                check: "wall_thickness".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "critically thin walls detected: min {:.3} mm < {:.2} mm limit ({} faces)",
                    stats.min_wall_measured_mm.unwrap_or(0.0),
                    min_wall,
                    all_thin.len()
                ),
                count: all_thin.len(),
                affected_faces: all_thin,
                location_mm: None,
                measured_value: stats.min_wall_measured_mm,
                threshold_value: Some(min_wall),
            });
        } else {
            checks.insert("wall_thickness".into(), DfmCheckStatus::Warn);
            issues.push(DfmIssue {
                check: "wall_thickness".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "thin walls detected: min {:.3} mm < {:.2} mm recommended ({} faces)",
                    stats.min_wall_measured_mm.unwrap_or(0.0),
                    min_wall,
                    thin_warn_faces.len()
                ),
                count: thin_warn_faces.len(),
                affected_faces: thin_warn_faces,
                location_mm: None,
                measured_value: stats.min_wall_measured_mm,
                threshold_value: Some(min_wall),
            });
        }
    }

    // -------------------------------------------------------------------------
    // Check 8: Clearance (single mesh -> Pass)
    // -------------------------------------------------------------------------
    checks.insert("clearance".into(), DfmCheckStatus::Pass);

    // -------------------------------------------------------------------------
    // Check 9: Material Compatibility & AMS/MMU Swaps / Purge / Mass / Time
    // -------------------------------------------------------------------------
    let mut mat_status = DfmCheckStatus::Pass;
    let mut used_mats = BTreeSet::new();
    for f in &mesh.faces {
        used_mats.insert(f.mat_id);
    }
    let unique_mats = used_mats.len().max(1);
    stats.unique_materials = unique_mats;

    if material.tech != printer.tech {
        mat_status = DfmCheckStatus::Fail;
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "material '{}' ({:?}) is incompatible with printer '{}' ({:?})",
                material.id, material.tech, printer.id, printer.tech
            ),
            count: 1,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
    }
    if material.requires_enclosure && !printer.enclosed {
        if mat_status == DfmCheckStatus::Pass {
            mat_status = DfmCheckStatus::Warn;
        }
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Warning,
            message: format!(
                "material '{}' requires an enclosed chamber to prevent warping ('{}' is open-frame)",
                material.id, printer.id
            ),
            count: 1,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
    }
    if material.requires_hardened_nozzle && !printer.hardened_nozzle {
        if mat_status == DfmCheckStatus::Pass {
            mat_status = DfmCheckStatus::Warn;
        }
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Warning,
            message: format!(
                "abrasive material '{}' requires a hardened nozzle ('{}' ships with stock brass/stainless)",
                material.id, printer.id
            ),
            count: 1,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
    }
    if unique_mats > printer.multi_material_slots as usize {
        let sev = if printer.tech == Tech::Fdm {
            if mat_status == DfmCheckStatus::Pass {
                mat_status = DfmCheckStatus::Warn;
            }
            FaceSeverity::Warning
        } else {
            mat_status = DfmCheckStatus::Fail;
            FaceSeverity::Critical
        };
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: sev,
            message: format!(
                "mesh uses {} materials, exceeding {} multi-material slot(s) on '{}'",
                unique_mats, printer.multi_material_slots, printer.id
            ),
            count: unique_mats,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: Some(unique_mats as f64),
            threshold_value: Some(printer.multi_material_slots as f64),
        });
    }

    // Z-layer band swap count
    let num_layers = ((sz / layer_h).ceil() as usize).clamp(1, 50_000);
    let eff_layer_h = if num_layers == 50_000 && sz > 0.0 {
        sz / 50_000.0
    } else {
        layer_h
    };
    let mut layer_mats: Vec<Vec<u16>> = vec![Vec::new(); num_layers];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let (fz0, fz1) = face_z_bounds[fi];
        let l0 = (((fz0 - z_min) / eff_layer_h).floor() as isize).clamp(0, (num_layers - 1) as isize)
            as usize;
        let l1 = (((fz1 - z_min) / eff_layer_h).floor() as isize).clamp(0, (num_layers - 1) as isize)
            as usize;
        for lm in &mut layer_mats[l0..=l1] {
            if !lm.contains(&f.mat_id) {
                lm.push(f.mat_id);
            }
        }
    }

    let mut swaps = 0usize;
    let mut active_mat: Option<u16> = None;
    for lm in &mut layer_mats {
        if lm.is_empty() {
            continue;
        }
        lm.sort_unstable();
        let k = lm.len();
        match active_mat {
            None => {
                swaps += k - 1;
                active_mat = lm.last().copied();
            }
            Some(cur) => {
                if lm.contains(&cur) {
                    if k > 1 {
                        swaps += k - 1;
                        // Prefer ending on another material in this layer
                        active_mat = lm.iter().copied().find(|&m| m != cur).or(Some(cur));
                    }
                } else {
                    swaps += k;
                    active_mat = lm.last().copied();
                }
            }
        }
    }
    stats.ams_swap_count = swaps;

    let (purge_vol_per_swap, swap_time_s) = if unique_mats <= 1 || !printer.purge.supported {
        (0.0, 0.0)
    } else if printer.toolheads >= unique_mats as u16 {
        (printer.purge.purge_volume_mm3_per_swap, printer.purge.swap_time_s)
    } else if printer.toolheads > 1 {
        // Multi-nozzle machine forced to use AMS for >toolheads colors
        (450.0, 55.0)
    } else {
        (printer.purge.purge_volume_mm3_per_swap, printer.purge.swap_time_s)
    };

    let purge_mass_g = swaps as f64 * purge_vol_per_swap * 1e-3 * material.density_g_cm3;
    let shell_vol = (inv.surface_area * (options.wall_loops.max(1) as f64 * nozzle_mm)).min(inv.volume);
    let extruded_vol = if printer.tech == Tech::Fdm {
        shell_vol + (inv.volume - shell_vol).max(0.0) * options.infill_ratio.clamp(0.05, 1.0)
    } else {
        inv.volume
    };
    let part_mass_g = extruded_vol * 1e-3 * material.density_g_cm3;
    let print_time_min = match printer.tech {
        Tech::Fdm => {
            extruded_vol / (material.max_volumetric_flow_mm3_s.max(1.0) * 0.65) / 60.0
                + (num_layers as f64) * 1.2 / 60.0
        }
        Tech::Msla => (num_layers as f64) * 3.5 / 60.0,
        Tech::Sls => (num_layers as f64) * 8.0 / 60.0,
    };
    let swap_time_min = (swaps as f64) * swap_time_s / 60.0;

    stats.part_mass_g = finite_or_zero(part_mass_g);
    stats.purge_mass_g = finite_or_zero(purge_mass_g);
    stats.total_mass_g = finite_or_zero(part_mass_g + purge_mass_g);
    stats.print_time_min = finite_or_zero(print_time_min);
    stats.swap_time_min = finite_or_zero(swap_time_min);
    stats.total_time_min = finite_or_zero(print_time_min + swap_time_min);

    if purge_mass_g > 0.5 * part_mass_g && swaps > 10 {
        if mat_status == DfmCheckStatus::Pass {
            mat_status = DfmCheckStatus::Warn;
        }
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Warning,
            message: format!(
                "high AMS/MMU purge waste: {:.1} g purge for {:.1} g part across {} swaps",
                purge_mass_g, part_mass_g, swaps
            ),
            count: swaps,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: Some(purge_mass_g),
            threshold_value: Some(0.5 * part_mass_g),
        });
    }
    checks.insert("material_and_swaps".into(), mat_status);

    let printable = !issues.iter().any(|iss| iss.severity == FaceSeverity::Critical);

    DfmReport {
        printable,
        printer_id: printer.id.into(),
        material_id: material.id.into(),
        checks,
        issues,
        stats,
        face_severities,
    }
}

pub fn audit_scene(
    scene: &Scene,
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &DfmOptions,
) -> DfmReport {
    let raw_parts: Vec<_> = scene
        .placed_nodes()
        .map(|node| (node.name, node.world_mesh()))
        .collect();
    if raw_parts.is_empty() {
        return audit_mesh(&PolyMesh::new(), printer, material, options);
    }

    let has_invalid_part = raw_parts.iter().any(|(_, part)| {
        part.verts.iter().any(|v| !v.is_finite())
            || part
                .faces
                .iter()
                .any(|f| f.verts.iter().any(|&vi| vi >= part.verts.len()))
    });
    if has_invalid_part {
        let total_faces: usize = raw_parts.iter().map(|(_, p)| p.faces.len()).sum();
        let mut checks = BTreeMap::new();
        checks.insert("watertight".into(), DfmCheckStatus::Fail);
        for key in [
            "build_volume",
            "overhangs",
            "floating_islands",
            "bridges",
            "wall_thickness",
            "bed_adhesion",
            "clearance",
            "material_and_swaps",
        ] {
            checks.insert(key.into(), DfmCheckStatus::Skipped);
        }
        return DfmReport {
            printable: false,
            printer_id: printer.id.into(),
            material_id: material.id.into(),
            checks,
            issues: vec![DfmIssue {
                check: "watertight".into(),
                severity: FaceSeverity::Critical,
                message: "scene contains non-finite vertex coordinates or out-of-bounds vertex indices".into(),
                count: total_faces.max(1),
                affected_faces: Vec::new(),
                location_mm: None,
                measured_value: None,
                threshold_value: None,
            }],
            stats: PrintStats::default(),
            face_severities: vec![FaceSeverity::Critical; total_faces],
        };
    }

    let mut empty_part_names: Vec<String> = Vec::new();
    let mut merged = PolyMesh::new();
    let mut parts: Vec<(&str, &PolyMesh, std::ops::Range<usize>, Aabb)> =
        Vec::with_capacity(raw_parts.len());
    for &(name, ref part) in &raw_parts {
        if part.verts.is_empty() || part.faces.is_empty() {
            empty_part_names.push(name.to_owned());
            continue;
        }
        let start = merged.faces.len();
        merged.append_mesh(part);
        let end = merged.faces.len();
        parts.push((name, part, start..end, part.aabb()));
    }

    let mut report = audit_mesh(&merged, printer, material, options);
    if !empty_part_names.is_empty() {
        report.checks.insert("watertight".into(), DfmCheckStatus::Fail);
        report.issues.push(DfmIssue {
            check: "watertight".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "scene contains empty part(s) with no vertices or faces: {}",
                empty_part_names.join(", ")
            ),
            count: empty_part_names.len(),
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
        if parts.len() < 2 {
            report.checks.insert("clearance".into(), DfmCheckStatus::Skipped);
        }
        report.printable = false;
    }
    if parts.len() < 2 {
        return report;
    }

    let min_clearance = options
        .min_clearance_mm
        .unwrap_or_else(|| printer.min_clearance_mm.max(material.min_clearance_mm));

    let mut min_dist_seen = f64::INFINITY;
    let mut clearance_status = DfmCheckStatus::Pass;

    for i in 0..parts.len() {
        for j in (i + 1)..parts.len() {
            let (ref name_a, part_a, ref range_a, ref bb_a) = parts[i];
            let (ref name_b, part_b, ref range_b, ref bb_b) = parts[j];
            if !bb_a.is_valid() || !bb_b.is_valid() {
                continue;
            }
            let gx = (bb_a.min.x - bb_b.max.x).max(bb_b.min.x - bb_a.max.x).max(0.0);
            let gy = (bb_a.min.y - bb_b.max.y).max(bb_b.min.y - bb_a.max.y).max(0.0);
            let gz = (bb_a.min.z - bb_b.max.z).max(bb_b.min.z - bb_a.max.z).max(0.0);
            let aabb_dist = (gx * gx + gy * gy + gz * gz).sqrt();
            if aabb_dist > min_clearance + 1.0 && aabb_dist > min_dist_seen {
                continue;
            }

            let rep = clearance(part_a, part_b);
            if rep.min_distance < min_dist_seen {
                min_dist_seen = rep.min_distance;
            }

            if rep.intersecting {
                clearance_status = DfmCheckStatus::Fail;
                let mut affected = Vec::new();
                collect_overlapping_faces(part_a, range_a.start, bb_b, 0.5, &mut affected);
                collect_overlapping_faces(part_b, range_b.start, bb_a, 0.5, &mut affected);
                for &fi in &affected {
                    bump(&mut report.face_severities, fi, FaceSeverity::Critical);
                }
                report.issues.push(DfmIssue {
                    check: "clearance".into(),
                    severity: FaceSeverity::Critical,
                    message: format!(
                        "parts '{}' and '{}' intersect (collision)",
                        name_a, name_b
                    ),
                    count: affected.len().max(1),
                    affected_faces: affected,
                    location_mm: Some(rep.closest_a),
                    measured_value: Some(0.0),
                    threshold_value: Some(min_clearance),
                });
            } else if rep.min_distance < min_clearance {
                let sev = if rep.min_distance < 0.5 * min_clearance {
                    clearance_status = DfmCheckStatus::Fail;
                    FaceSeverity::Critical
                } else {
                    if clearance_status == DfmCheckStatus::Pass {
                        clearance_status = DfmCheckStatus::Warn;
                    }
                    FaceSeverity::Warning
                };
                let pad = min_clearance + 0.5;
                let mut affected = Vec::new();
                collect_overlapping_faces(part_a, range_a.start, bb_b, pad, &mut affected);
                collect_overlapping_faces(part_b, range_b.start, bb_a, pad, &mut affected);
                for &fi in &affected {
                    bump(&mut report.face_severities, fi, sev);
                }
                report.issues.push(DfmIssue {
                    check: "clearance".into(),
                    severity: sev,
                    message: format!(
                        "clearance between '{}' and '{}' is {:.3} mm (< {:.2} mm limit)",
                        name_a, name_b, rep.min_distance, min_clearance
                    ),
                    count: affected.len().max(1),
                    affected_faces: affected,
                    location_mm: Some(rep.closest_a),
                    measured_value: Some(rep.min_distance),
                    threshold_value: Some(min_clearance),
                });
            }
        }
    }

    report.stats.min_part_clearance_mm = if min_dist_seen.is_finite() {
        Some(min_dist_seen)
    } else {
        None
    };
    report.checks.insert("clearance".into(), clearance_status);

    // Per-part FDM bed adhesion & CoM stability check so one wide part cannot mask another tipping part
    if printer.tech == Tech::Fdm {
        let layer_h = options
            .layer_height_mm
            .unwrap_or(printer.default_layer_height_mm)
            .max(0.01);
        let max_aspect = if matches!(printer.kinematics, crate::print::profiles::Kinematics::Bedslinger) {
            3.0
        } else {
            4.0
        };
        let mut scene_bed_status = report
            .checks
            .get("bed_adhesion")
            .copied()
            .unwrap_or(DfmCheckStatus::Pass);

        for (name_i, part_i, range_i, _) in &parts {
            if part_i.verts.is_empty()
                || part_i.faces.is_empty()
                || part_i.verts.iter().any(|v| !v.is_finite())
                || part_i
                    .faces
                    .iter()
                    .any(|f| f.verts.iter().any(|&vi| vi >= part_i.verts.len()))
            {
                continue;
            }
            let part_inv = MeshInvariants::compute(part_i);
            let pn_faces = part_i.faces.len();
            let mut p_normals = Vec::with_capacity(pn_faces);
            let mut p_areas = Vec::with_capacity(pn_faces);
            let mut p_z_bounds = Vec::with_capacity(pn_faces);
            for fi in 0..pn_faces {
                p_normals.push(part_i.face_normal(fi));
                p_areas.push(part_i.face_area(fi));
                let mut f_bb = Aabb::empty();
                for &vi in &part_i.faces[fi].verts {
                    if vi < part_i.verts.len() {
                        f_bb.include(part_i.verts[vi]);
                    }
                }
                let zp = if f_bb.is_valid() {
                    (f_bb.min.z, f_bb.max.z)
                } else {
                    (0.0, 0.0)
                };
                p_z_bounds.push(zp);
            }
            let peval = evaluate_part_bed_adhesion(
                part_i,
                &part_inv,
                layer_h,
                &p_normals,
                &p_areas,
                &p_z_bounds,
            );
            let part_bed_faces: Vec<usize> = (0..pn_faces)
                .filter(|&fi| peval.is_bed_face[fi])
                .map(|fi| range_i.start + fi)
                .collect();

            if !peval.com_inside {
                scene_bed_status = DfmCheckStatus::Fail;
                for &fi in &part_bed_faces {
                    bump(&mut report.face_severities, fi, FaceSeverity::Critical);
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Critical,
                    message: format!(
                        "part '{}' center of mass ({:.2}, {:.2}, {:.2}) mm projects outside its own bed contact footprint — part will tip",
                        name_i, peval.com.x, peval.com.y, peval.com.z
                    ),
                    count: 1,
                    affected_faces: part_bed_faces.clone(),
                    location_mm: Some(peval.com.to_array()),
                    measured_value: Some(peval.bed_area),
                    threshold_value: None,
                });
            }

            if peval.bed_area < 4.0 {
                scene_bed_status = DfmCheckStatus::Fail;
                for &fi in &part_bed_faces {
                    bump(&mut report.face_severities, fi, FaceSeverity::Critical);
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Critical,
                    message: format!(
                        "part '{}' bed contact area is {:.2} mm^2 (< 4.0 mm^2; requires re-orientation or raft)",
                        name_i, peval.bed_area
                    ),
                    count: part_bed_faces.len().max(1),
                    affected_faces: part_bed_faces,
                    location_mm: Some([peval.com.x, peval.com.y, peval.z_min]),
                    measured_value: Some(peval.bed_area),
                    threshold_value: Some(4.0),
                });
            } else if peval.bed_area < 100.0 {
                if scene_bed_status == DfmCheckStatus::Pass {
                    scene_bed_status = DfmCheckStatus::Warn;
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Warning,
                    message: format!(
                        "part '{}' has low bed contact area ({:.2} mm^2 < 100.0 mm^2); consider brim or re-orientation",
                        name_i, peval.bed_area
                    ),
                    count: 1,
                    affected_faces: part_bed_faces,
                    location_mm: Some([peval.com.x, peval.com.y, peval.z_min]),
                    measured_value: Some(peval.bed_area),
                    threshold_value: Some(100.0),
                });
            }

            if peval.h_to_w > max_aspect {
                if scene_bed_status == DfmCheckStatus::Pass {
                    scene_bed_status = DfmCheckStatus::Warn;
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Warning,
                    message: format!(
                        "part '{}' tall/slender height-to-width ratio {:.2} exceeds {:.1} ({:?})",
                        name_i, peval.h_to_w, max_aspect, printer.kinematics
                    ),
                    count: 1,
                    affected_faces: Vec::new(),
                    location_mm: Some(peval.com.to_array()),
                    measured_value: Some(peval.h_to_w),
                    threshold_value: Some(max_aspect),
                });
            }
        }

        report.checks.insert("bed_adhesion".into(), scene_bed_status);
    }

    report.printable = !report
        .issues
        .iter()
        .any(|iss| iss.severity == FaceSeverity::Critical);
    report
}

fn collect_overlapping_faces(
    part: &PolyMesh,
    offset: usize,
    other_bb: &Aabb,
    eps: f64,
    out: &mut Vec<usize>,
) {
    for (local_fi, f) in part.faces.iter().enumerate() {
        let mut f_bb = Aabb::empty();
        for &vi in &f.verts {
            if vi < part.verts.len() {
                f_bb.include(part.verts[vi]);
            }
        }
        if f_bb.is_valid() && f_bb.overlaps(other_bb, eps) {
            out.push(offset + local_fi);
        }
    }
}

// -----------------------------------------------------------------------------
// Geometry Helpers
// -----------------------------------------------------------------------------

struct PartBedEval {
    is_bed_face: Vec<bool>,
    bed_area: f64,
    com: Vec3,
    h_to_w: f64,
    com_inside: bool,
    z_min: f64,
    bed_tol: f64,
}

fn evaluate_part_bed_adhesion(
    mesh: &PolyMesh,
    inv: &MeshInvariants,
    layer_h: f64,
    face_normals: &[Vec3],
    face_areas: &[f64],
    face_z_bounds: &[(f64, f64)],
) -> PartBedEval {
    let n_faces = mesh.faces.len();
    let z_min = inv.bbox_min[2];
    let sz = inv.size[2];
    let bed_tol = (layer_h * 0.5).max(0.05);
    let mut is_bed_face = vec![false; n_faces];
    let mut bed_area = 0.0f64;
    let mut bed_pts_2d: Vec<(f64, f64)> = Vec::new();

    for fi in 0..n_faces {
        if face_normals[fi].z < -0.95 && face_z_bounds[fi].1 <= z_min + bed_tol {
            is_bed_face[fi] = true;
            bed_area += face_areas[fi];
            for &vi in &mesh.faces[fi].verts {
                if vi < mesh.verts.len() {
                    let p = mesh.verts[vi];
                    bed_pts_2d.push((p.x, p.y));
                }
            }
        }
    }
    if bed_pts_2d.is_empty() {
        for v in &mesh.verts {
            if v.z <= z_min + bed_tol {
                bed_pts_2d.push((v.x, v.y));
            }
        }
    }

    let com = compute_volumetric_com(mesh, inv);
    let hull = convex_hull_2d(&bed_pts_2d);
    let min_hull_width = if hull.len() >= 3 {
        min_hull_caliper_width(&hull)
    } else if hull.len() == 2 {
        (hull[1].0 - hull[0].0).hypot(hull[1].1 - hull[0].1)
    } else {
        0.0
    };
    let h_to_w = if min_hull_width > 1e-6 {
        sz / min_hull_width
    } else if sz > 1e-6 {
        9999.0
    } else {
        0.0
    };
    let com_inside = hull.len() >= 3
        && hull_area_2d(&hull) > 1e-6
        && point_in_convex_hull_2d((com.x, com.y), &hull, 1e-3);

    PartBedEval {
        is_bed_face,
        bed_area,
        com,
        h_to_w,
        com_inside,
        z_min,
        bed_tol,
    }
}

fn tri_overlaps_aabb(v0: Vec3, v1: Vec3, v2: Vec3, bb: &Aabb) -> bool {
    let c = (bb.min + bb.max) * 0.5;
    let h = (bb.max - bb.min) * 0.5;
    let p0 = v0 - c;
    let p1 = v1 - c;
    let p2 = v2 - c;

    if p0.x.min(p1.x).min(p2.x) > h.x || p0.x.max(p1.x).max(p2.x) < -h.x {
        return false;
    }
    if p0.y.min(p1.y).min(p2.y) > h.y || p0.y.max(p1.y).max(p2.y) < -h.y {
        return false;
    }
    if p0.z.min(p1.z).min(p2.z) > h.z || p0.z.max(p1.z).max(p2.z) < -h.z {
        return false;
    }

    let edges = [p1 - p0, p2 - p1, p0 - p2];
    for e in edges {
        // axis_X x e = (0, -e.z, e.y)
        let a0 = -p0.y * e.z + p0.z * e.y;
        let a1 = -p1.y * e.z + p1.z * e.y;
        let a2 = -p2.y * e.z + p2.z * e.y;
        let rx = h.y * e.z.abs() + h.z * e.y.abs();
        if a0.min(a1).min(a2) > rx || a0.max(a1).max(a2) < -rx {
            return false;
        }

        // axis_Y x e = (e.z, 0, -e.x)
        let b0 = p0.x * e.z - p0.z * e.x;
        let b1 = p1.x * e.z - p1.z * e.x;
        let b2 = p2.x * e.z - p2.z * e.x;
        let ry = h.x * e.z.abs() + h.z * e.x.abs();
        if b0.min(b1).min(b2) > ry || b0.max(b1).max(b2) < -ry {
            return false;
        }

        // axis_Z x e = (-e.y, e.x, 0)
        let c0 = -p0.x * e.y + p0.y * e.x;
        let c1 = -p1.x * e.y + p1.y * e.x;
        let c2 = -p2.x * e.y + p2.y * e.x;
        let rz = h.x * e.y.abs() + h.y * e.x.abs();
        if c0.min(c1).min(c2) > rz || c0.max(c1).max(c2) < -rz {
            return false;
        }
    }

    let n = edges[0].cross(edges[1]);
    let rn = h.x * n.x.abs() + h.y * n.y.abs() + h.z * n.z.abs();
    n.dot(p0).abs() <= rn
}

fn edge_is_downward_supported_by_face(
    mesh: &PolyMesh,
    adj_f: usize,
    adj_normal: Vec3,
    u: usize,
    v: usize,
    z_c: f64,
    layer_h: f64,
) -> bool {
    let fv = &mesh.faces[adj_f].verts;
    if !fv
        .iter()
        .any(|&vi| vi < mesh.verts.len() && mesh.verts[vi].z < z_c - 0.5 * layer_h)
    {
        return false;
    }
    if !adj_normal.is_finite() || adj_normal.len_sq() < 0.5 || fv.len() < 3 {
        return false;
    }
    let mut edge_ab = None;
    for i in 0..fv.len() {
        let a = fv[i];
        let b = fv[(i + 1) % fv.len()];
        if (a == u && b == v) || (a == v && b == u) {
            edge_ab = Some((a, b));
            break;
        }
    }
    let Some((a, b)) = edge_ab else {
        return false;
    };
    if a >= mesh.verts.len() || b >= mesh.verts.len() {
        return false;
    }
    let e_adj = mesh.verts[b] - mesh.verts[a];
    if e_adj.len_sq() < 1e-12 {
        return false;
    }
    let inward_adj = adj_normal.cross(e_adj).normalized();
    if !inward_adj.is_finite() || inward_adj.z >= -0.1 {
        return false;
    }
    let m = (mesh.verts[a] + mesh.verts[b]) * 0.5;
    let step = (0.5 * layer_h / (-inward_adj.z)).min(2.0 * layer_h);
    let q = m + inward_adj * step;
    let tol = 0.05 * step + 1e-3;
    let tol_sq = tol * tol;
    mesh.triangulate_face(adj_f).into_iter().any(|[ia, ib, ic]| {
        ia < mesh.verts.len()
            && ib < mesh.verts.len()
            && ic < mesh.verts.len()
            && (crate::print::bvh::closest_pt_on_tri(
                q,
                mesh.verts[ia],
                mesh.verts[ib],
                mesh.verts[ic],
            ) - q)
                .len_sq()
                <= tol_sq
    })
}

fn dsu_find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn dsu_union(parent: &mut [usize], a: usize, b: usize) {
    let ra = dsu_find(parent, a);
    let rb = dsu_find(parent, b);
    if ra != rb {
        parent[rb] = ra;
    }
}

fn compute_volumetric_com(mesh: &PolyMesh, inv: &MeshInvariants) -> Vec3 {
    let p_ref = Vec3::new(
        0.5 * (inv.bbox_min[0] + inv.bbox_max[0]),
        0.5 * (inv.bbox_min[1] + inv.bbox_max[1]),
        0.5 * (inv.bbox_min[2] + inv.bbox_max[2]),
    );
    let mut vol6_sum = 0.0f64;
    let mut com_acc = Vec3::ZERO;
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                continue;
            }
            let a = mesh.verts[ia] - p_ref;
            let b = mesh.verts[ib] - p_ref;
            let c = mesh.verts[ic] - p_ref;
            let v6 = a.dot(b.cross(c));
            if v6.is_finite() {
                vol6_sum += v6;
                com_acc += (a + b + c) * v6;
            }
        }
    }
    if vol6_sum.abs() > 1e-12 && com_acc.is_finite() {
        p_ref + com_acc / (4.0 * vol6_sum)
    } else {
        p_ref
    }
}

fn cross2(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn convex_hull_2d(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<(f64, f64)> = pts
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    sorted.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    if sorted.len() <= 2 {
        return sorted;
    }

    let mut lower = Vec::with_capacity(sorted.len());
    for &p in &sorted {
        while lower.len() >= 2 && cross2(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::with_capacity(sorted.len());
    for &p in sorted.iter().rev() {
        while upper.len() >= 2 && cross2(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn hull_area_2d(hull: &[(f64, f64)]) -> f64 {
    if hull.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..hull.len() {
        let p = hull[i];
        let q = hull[(i + 1) % hull.len()];
        a += p.0 * q.1 - q.0 * p.1;
    }
    0.5 * a.abs()
}

fn min_hull_caliper_width(hull: &[(f64, f64)]) -> f64 {
    if hull.len() < 3 {
        return 0.0;
    }
    let mut min_w = f64::INFINITY;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let ex = b.0 - a.0;
        let ey = b.1 - a.1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        // Inward/perpendicular unit normal (-ey, ex) / elen
        let nx = -ey / elen;
        let ny = ex / elen;
        let mut max_proj = 0.0f64;
        for &p in hull {
            let proj = ((p.0 - a.0) * nx + (p.1 - a.1) * ny).abs();
            if proj > max_proj {
                max_proj = proj;
            }
        }
        if max_proj < min_w {
            min_w = max_proj;
        }
    }
    if min_w.is_finite() {
        min_w
    } else {
        0.0
    }
}

fn point_in_convex_hull_2d(q: (f64, f64), hull: &[(f64, f64)], tol: f64) -> bool {
    if hull.len() < 3 {
        return false;
    }
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let ex = b.0 - a.0;
        let ey = b.1 - a.1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        // CCW hull: interior is on the left, signed distance = cross / elen >= -tol
        let dist = ((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0)) / elen;
        if dist < -tol {
            return false;
        }
    }
    true
}

fn ortho_basis(n: Vec3) -> (Vec3, Vec3) {
    let ref_v = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let u = n.cross(ref_v).normalized();
    let v = n.cross(u).normalized();
    (u, v)
}

struct PatchBoundaryEdge {
    u: usize,
    v: usize,
    a2: (f64, f64),
    b2: (f64, f64),
    adj_face: Option<usize>,
    adj_patch: Option<usize>,
}

struct PlanarPatch {
    faces: Vec<usize>,
    normal: Vec3,
    u_axis: Vec3,
    v_axis: Vec3,
    origin: Vec3,
    area: f64,
    u_min: f64,
    u_max: f64,
    v_min: f64,
    v_max: f64,
    boundary_edges: Vec<PatchBoundaryEdge>,
}

struct PatchTri {
    face_idx: usize,
    va: Vec3,
    vb: Vec3,
    vc: Vec3,
    a2: (f64, f64),
    b2: (f64, f64),
    c2: (f64, f64),
    area2: f64,
}

#[inline]
fn is_clean_manifold_edge(adj: &EdgeAdjacency, u: usize, v: usize) -> bool {
    let ek = edge_key(u, v);
    adj.edge_faces.get(&ek).is_some_and(|inc| inc.len() == 2)
        && adj.directed_counts.get(&(u, v)).copied().unwrap_or(0) == 1
        && adj.directed_counts.get(&(v, u)).copied().unwrap_or(0) == 1
}

#[inline]
fn push_unique_sample(out: &mut Vec<(Vec3, usize)>, pt: Vec3, owner_fi: usize) {
    if !out.iter().any(|&(p, _)| (p - pt).len_sq() <= 1e-12) {
        out.push((pt, owner_fi));
    }
}

fn build_planar_patches(
    mesh: &PolyMesh,
    adj: &EdgeAdjacency,
    face_normals: &[Vec3],
    face_areas: &[f64],
) -> (Vec<PlanarPatch>, Vec<usize>) {
    let n_faces = mesh.faces.len();
    let mut face_to_patch = vec![usize::MAX; n_faces];
    let mut patches: Vec<PlanarPatch> = Vec::new();
    let mut stack = Vec::new();

    for seed in 0..n_faces {
        if face_to_patch[seed] != usize::MAX {
            continue;
        }
        let n0 = face_normals[seed];
        let fv0 = &mesh.faces[seed].verts;
        if face_areas[seed] < 1e-6
            || !n0.is_finite()
            || n0.len_sq() < 0.5
            || fv0.len() < 3
            || fv0.iter().any(|&vi| vi >= mesh.verts.len())
        {
            continue;
        }

        let p0 = mesh.verts[fv0[0]];
        let pid = patches.len();
        face_to_patch[seed] = pid;
        stack.clear();
        stack.push(seed);
        let mut patch_faces = Vec::new();

        while let Some(fi) = stack.pop() {
            patch_faces.push(fi);
            let fv = &mesh.faces[fi].verts;
            for i in 0..fv.len() {
                let u = fv[i];
                let v = fv[(i + 1) % fv.len()];
                if !is_clean_manifold_edge(adj, u, v) {
                    continue;
                }
                let Some(nb) = adj.edge_faces[&edge_key(u, v)]
                    .iter()
                    .copied()
                    .find(|&f| f != fi)
                else {
                    continue;
                };
                if face_to_patch[nb] != usize::MAX {
                    continue;
                }
                let nf = face_normals[nb];
                if face_areas[nb] < 1e-6 || !nf.is_finite() || nf.len_sq() < 0.5 {
                    continue;
                }
                if n0.dot(nf) < 0.999 {
                    continue;
                }
                let nb_verts = &mesh.faces[nb].verts;
                if nb_verts.len() < 3
                    || nb_verts.iter().any(|&vi| {
                        vi >= mesh.verts.len() || (mesh.verts[vi] - p0).dot(n0).abs() > 1e-3
                    })
                {
                    continue;
                }
                face_to_patch[nb] = pid;
                stack.push(nb);
            }
        }

        patch_faces.sort_unstable();
        let (u_axis, v_axis) = ortho_basis(n0);
        let proj2 = |p: Vec3| -> (f64, f64) {
            let d = p - p0;
            (d.dot(u_axis), d.dot(v_axis))
        };

        let mut area = 0.0;
        let mut u_min = f64::INFINITY;
        let mut u_max = f64::NEG_INFINITY;
        let mut v_min = f64::INFINITY;
        let mut v_max = f64::NEG_INFINITY;
        let mut boundary_edges = Vec::new();

        for &fi in &patch_faces {
            area += face_areas[fi];
            let fv = &mesh.faces[fi].verts;
            for i in 0..fv.len() {
                let u = fv[i];
                let v = fv[(i + 1) % fv.len()];
                let q = proj2(mesh.verts[u]);
                u_min = u_min.min(q.0);
                u_max = u_max.max(q.0);
                v_min = v_min.min(q.1);
                v_max = v_max.max(q.1);

                if is_clean_manifold_edge(adj, u, v) {
                    let nb = adj.edge_faces[&edge_key(u, v)]
                        .iter()
                        .copied()
                        .find(|&f| f != fi);
                    if nb.is_some_and(|n| face_to_patch[n] == pid) {
                        continue;
                    }
                    boundary_edges.push(PatchBoundaryEdge {
                        u,
                        v,
                        a2: q,
                        b2: proj2(mesh.verts[v]),
                        adj_face: nb,
                        adj_patch: None,
                    });
                } else {
                    boundary_edges.push(PatchBoundaryEdge {
                        u,
                        v,
                        a2: q,
                        b2: proj2(mesh.verts[v]),
                        adj_face: None,
                        adj_patch: None,
                    });
                }
            }
        }

        patches.push(PlanarPatch {
            faces: patch_faces,
            normal: n0,
            u_axis,
            v_axis,
            origin: p0,
            area,
            u_min,
            u_max,
            v_min,
            v_max,
            boundary_edges,
        });
    }

    for patch in &mut patches {
        for be in &mut patch.boundary_edges {
            if let Some(af) = be.adj_face {
                let ap = face_to_patch[af];
                if ap != usize::MAX {
                    be.adj_patch = Some(ap);
                }
            }
        }
    }

    (patches, face_to_patch)
}

fn collect_patch_triangles(mesh: &PolyMesh, patch: &PlanarPatch) -> Vec<PatchTri> {
    let mut tris = Vec::with_capacity(patch.faces.len());
    let proj2 = |p: Vec3| -> (f64, f64) {
        let d = p - patch.origin;
        (d.dot(patch.u_axis), d.dot(patch.v_axis))
    };
    for &fi in &patch.faces {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                continue;
            }
            let va = mesh.verts[ia];
            let vb = mesh.verts[ib];
            let vc = mesh.verts[ic];
            let a2 = proj2(va);
            let b2 = proj2(vb);
            let c2 = proj2(vc);
            let area2 = ((b2.0 - a2.0) * (c2.1 - a2.1) - (b2.1 - a2.1) * (c2.0 - a2.0)).abs();
            if area2 < 1e-12 {
                continue;
            }
            tris.push(PatchTri {
                face_idx: fi,
                va,
                vb,
                vc,
                a2,
                b2,
                c2,
                area2,
            });
        }
    }
    tris
}

fn find_pt_in_patch_tris(q: (f64, f64), tris: &[PatchTri]) -> Option<(Vec3, usize)> {
    for tri in tris {
        let denom = (tri.b2.1 - tri.c2.1) * (tri.a2.0 - tri.c2.0)
            + (tri.c2.0 - tri.b2.0) * (tri.a2.1 - tri.c2.1);
        if denom.abs() < 1e-12 {
            continue;
        }
        let l0 = ((tri.b2.1 - tri.c2.1) * (q.0 - tri.c2.0)
            + (tri.c2.0 - tri.b2.0) * (q.1 - tri.c2.1))
            / denom;
        let l1 = ((tri.c2.1 - tri.a2.1) * (q.0 - tri.c2.0)
            + (tri.a2.0 - tri.c2.0) * (q.1 - tri.c2.1))
            / denom;
        let l2 = 1.0 - l0 - l1;
        if l0 >= -1e-9 && l1 >= -1e-9 && l2 >= -1e-9 {
            return Some((tri.va * l0 + tri.vb * l1 + tri.vc * l2, tri.face_idx));
        }
    }
    None
}

fn min_dist_to_patch_boundary_2d(q: (f64, f64), boundary_edges: &[PatchBoundaryEdge]) -> f64 {
    let mut best = f64::INFINITY;
    for be in boundary_edges {
        let d = dist_pt_seg_2d(q, be.a2, be.b2);
        if d < best {
            best = d;
        }
    }
    best
}

fn nearest_patch_boundary_edge_2d(
    q: (f64, f64),
    boundary_edges: &[PatchBoundaryEdge],
) -> Option<(&PatchBoundaryEdge, f64)> {
    let mut best_d = f64::INFINITY;
    let mut best_be = None;
    for be in boundary_edges {
        let d = dist_pt_seg_2d(q, be.a2, be.b2);
        if d < best_d {
            best_d = d;
            best_be = Some(be);
        }
    }
    best_be.map(|be| (be, best_d))
}

fn collect_patch_interior_samples(
    patch: &PlanarPatch,
    patch_tris: &[PatchTri],
    min_wall: f64,
    max_added: usize,
    out: &mut Vec<(Vec3, usize)>,
) -> usize {
    if max_added == 0 {
        return 0;
    }
    let su = patch.u_max - patch.u_min;
    let sv = patch.v_max - patch.v_min;
    if su < 1e-4 || sv < 1e-4 {
        return 0;
    }

    let ku = if su < 3.0 * min_wall {
        1usize
    } else {
        ((su / (4.0 * min_wall)).ceil() as usize).clamp(2, 5)
    };
    let kv = if sv < 3.0 * min_wall {
        1usize
    } else {
        ((sv / (4.0 * min_wall)).ceil() as usize).clamp(2, 5)
    };

    let edge_margin = 1.05 * min_wall;
    let mut added = 0usize;

    for iu in 1..=ku {
        let qu = patch.u_min + su * (iu as f64 / (ku + 1) as f64);
        for iv in 1..=kv {
            if added >= max_added {
                return added;
            }
            let qv = patch.v_min + sv * (iv as f64 / (kv + 1) as f64);
            let q = (qu, qv);

            if patch
                .boundary_edges
                .iter()
                .any(|be| dist_pt_seg_2d(q, be.a2, be.b2) < edge_margin)
            {
                continue;
            }

            if let Some((pt3, owner_fi)) = find_pt_in_patch_tris(q, patch_tris) {
                let before = out.len();
                push_unique_sample(out, pt3, owner_fi);
                if out.len() > before {
                    added += 1;
                }
            }
        }
    }
    added
}

#[inline]
fn is_convex_boundary_edge(
    mesh: &PolyMesh,
    n_out: Vec3,
    be: &PatchBoundaryEdge,
    adj_normal: Vec3,
) -> bool {
    let e_vec = mesh.verts[be.v] - mesh.verts[be.u];
    let elen = e_vec.len();
    if elen < 1e-9 {
        return false;
    }
    let e_dir = e_vec / elen;
    e_dir.cross(n_out).dot(adj_normal) > 1e-6
}

fn dist_pt_seg_3d(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let l2 = ab.len_sq();
    if l2 < 1e-12 {
        return (p - a).len();
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).len()
}

fn ray_seg_2d(o: (f64, f64), d: (f64, f64), a: (f64, f64), b: (f64, f64)) -> Option<f64> {
    let sx = b.0 - a.0;
    let sy = b.1 - a.1;
    let denom = d.0 * sy - d.1 * sx;
    if denom.abs() < 1e-12 {
        return None;
    }
    let qx = a.0 - o.0;
    let qy = a.1 - o.1;
    let t = (qx * sy - qy * sx) / denom;
    let s = (qx * d.1 - qy * d.0) / denom;
    if t > 1e-6 && (-1e-7..=1.0 + 1e-7).contains(&s) {
        Some(t)
    } else {
        None
    }
}

fn local_patch_width_2d(
    patch: &PlanarPatch,
    c2: (f64, f64),
    nearest_be: &PatchBoundaryEdge,
    d_bnd: f64,
) -> f64 {
    let ex = nearest_be.b2.0 - nearest_be.a2.0;
    let ey = nearest_be.b2.1 - nearest_be.a2.1;
    let elen = ex.hypot(ey);
    if elen < 1e-9 {
        return 0.0;
    }
    let tx = ex / elen;
    let ty = ey / elen;
    let inward = (-ty, tx);
    let tang_pos = (tx, ty);
    let tang_neg = (-tx, -ty);

    let mut t_in = f64::INFINITY;
    let mut t_pos = f64::INFINITY;
    let mut t_neg = f64::INFINITY;

    for be in &patch.boundary_edges {
        if let Some(t) = ray_seg_2d(c2, inward, be.a2, be.b2) {
            t_in = t_in.min(t);
        }
        if let Some(t) = ray_seg_2d(c2, tang_pos, be.a2, be.b2) {
            t_pos = t_pos.min(t);
        }
        if let Some(t) = ray_seg_2d(c2, tang_neg, be.a2, be.b2) {
            t_neg = t_neg.min(t);
        }
    }

    let w_normal = if t_in.is_finite() {
        d_bnd + t_in
    } else {
        f64::INFINITY
    };
    let w_along = if t_pos.is_finite() && t_neg.is_finite() {
        t_pos + t_neg
    } else {
        f64::INFINITY
    };
    w_normal.min(w_along)
}

fn patch_inward_span_2d(patch: &PlanarPatch, p2: (f64, f64), be: &PatchBoundaryEdge) -> f64 {
    let ex = be.b2.0 - be.a2.0;
    let ey = be.b2.1 - be.a2.1;
    let elen = ex.hypot(ey);
    if elen < 1e-9 {
        return 0.0;
    }
    let inward2 = (-ey / elen, ex / elen);
    let start_ek = edge_key(be.u, be.v);
    let mut best = f64::INFINITY;
    for other in &patch.boundary_edges {
        if edge_key(other.u, other.v) == start_ek {
            continue;
        }
        if let Some(t) = ray_seg_2d(p2, inward2, other.a2, other.b2) {
            best = best.min(t);
        }
    }
    if best.is_finite() {
        best
    } else {
        0.0
    }
}

fn hit_patch_inward_span(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    hit_patch_idx: usize,
    be: &PatchBoundaryEdge,
    p_edge: Vec3,
    e_dir: Vec3,
    min_wall: f64,
) -> f64 {
    let hit_patch = &patches[hit_patch_idx];
    let inward_3d = hit_patch.normal.cross(-e_dir);
    let in_len = inward_3d.len();
    if in_len < 1e-9 {
        return 0.0;
    }
    let inward_3d = inward_3d / in_len;
    let d2 = (
        inward_3d.dot(hit_patch.u_axis),
        inward_3d.dot(hit_patch.v_axis),
    );
    let d2_len = d2.0.hypot(d2.1);
    if d2_len < 1e-9 {
        return 0.0;
    }
    let inward2 = (d2.0 / d2_len, d2.1 / d2_len);
    let dp = p_edge - hit_patch.origin;
    let p2 = (dp.dot(hit_patch.u_axis), dp.dot(hit_patch.v_axis));

    let bfs_radius = 4.0 * min_wall;
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(hit_patch_idx);
    queue.push_back(hit_patch_idx);

    let mut best = f64::INFINITY;
    let start_ek = edge_key(be.u, be.v);

    while let Some(cur_pid) = queue.pop_front() {
        let cur = &patches[cur_pid];
        for hbe in &cur.boundary_edges {
            let ek = edge_key(hbe.u, hbe.v);
            if ek == start_ek {
                continue;
            }
            if let Some(ap) = hbe.adj_patch {
                if hit_patch.normal.dot(patches[ap].normal) >= 0.866 {
                    if !visited.contains(&ap)
                        && dist_pt_seg_3d(p_edge, mesh.verts[hbe.u], mesh.verts[hbe.v])
                            <= bfs_radius
                    {
                        visited.insert(ap);
                        queue.push_back(ap);
                    }
                    continue;
                }
            }
            let va = mesh.verts[hbe.u] - hit_patch.origin;
            let vb = mesh.verts[hbe.v] - hit_patch.origin;
            let a2 = (va.dot(hit_patch.u_axis), va.dot(hit_patch.v_axis));
            let b2 = (vb.dot(hit_patch.u_axis), vb.dot(hit_patch.v_axis));
            if let Some(t) = ray_seg_2d(p2, inward2, a2, b2) {
                best = best.min(t);
            }
        }
    }

    if best.is_finite() {
        best
    } else {
        bfs_radius
    }
}

fn is_convex_corner_self_hit(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    face_to_patch: &[usize],
    patch_idx: usize,
    origin: Vec3,
    hit: &crate::print::bvh::RayHit,
    min_wall: f64,
) -> bool {
    let Some(&hit_patch_idx) = face_to_patch.get(hit.face_idx) else {
        return false;
    };
    if hit_patch_idx == usize::MAX || hit_patch_idx == patch_idx {
        return false;
    }
    let patch = &patches[patch_idx];
    let hit_patch = &patches[hit_patch_idx];
    let max_edge_dist = 3.0 * min_wall;
    let min_span = 2.0 * min_wall;

    for be in &patch.boundary_edges {
        if be.adj_patch != Some(hit_patch_idx) || be.adj_face.is_none() {
            continue;
        }
        let va = mesh.verts[be.u];
        let vb = mesh.verts[be.v];
        let e_vec = vb - va;
        let e_len_sq = e_vec.len_sq();
        if e_len_sq < 1e-12 {
            continue;
        }
        let e_dir = e_vec / e_len_sq.sqrt();
        if e_dir.cross(patch.normal).dot(hit_patch.normal) <= 1e-6 {
            continue;
        }
        if dist_pt_seg_3d(origin, va, vb) > max_edge_dist
            || dist_pt_seg_3d(hit.point, va, vb) > max_edge_dist
        {
            continue;
        }

        let t_seg = ((origin - va).dot(e_vec) / e_len_sq).clamp(0.05, 0.95);
        let p_edge = va + e_vec * t_seg;
        let dp_patch = p_edge - patch.origin;
        let p2_patch = (
            dp_patch.dot(patch.u_axis),
            dp_patch.dot(patch.v_axis),
        );
        let span_patch = patch_inward_span_2d(patch, p2_patch, be);
        if span_patch < min_span {
            continue;
        }
        let span_hit =
            hit_patch_inward_span(mesh, patches, hit_patch_idx, be, p_edge, e_dir, min_wall);
        if span_hit >= min_span {
            return true;
        }
    }

    false
}

fn closest_pt_on_seg_3d(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let l2 = ab.len_sq();
    if l2 < 1e-12 {
        return a;
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    a + ab * t
}

fn is_acute_3_sided_needle(normals: &[Vec3], sin_half_limit: f64) -> bool {
    if normals.len() < 3 {
        return false;
    }
    for i in 0..normals.len() {
        let n0 = normals[i];
        if !n0.is_finite() || n0.len_sq() < 0.5 {
            continue;
        }
        for j in (i + 1)..normals.len() {
            let n1 = normals[j];
            if !n1.is_finite() || n1.len_sq() < 0.5 || n0.dot(n1) > 0.99 {
                continue;
            }
            for &n2 in &normals[(j + 1)..] {
                if !n2.is_finite() || n2.len_sq() < 0.5 {
                    continue;
                }
                let cross = (n1 - n0).cross(n2 - n0);
                let c_len = cross.len();
                if !c_len.is_finite() || c_len < 1e-6 {
                    continue;
                }
                let axis = cross / c_len;
                if n0.dot(axis).abs() > sin_half_limit {
                    continue;
                }
                let (u, v) = ortho_basis(axis);
                let p0 = (n0.dot(u), n0.dot(v));
                let p1 = (n1.dot(u), n1.dot(v));
                let p2 = (n2.dot(u), n2.dot(v));
                let c0 = p0.0 * p1.1 - p0.1 * p1.0;
                let c1 = p1.0 * p2.1 - p1.1 * p2.0;
                let c2 = p2.0 * p0.1 - p2.1 * p0.0;
                if (c0 > 1e-6 && c1 > 1e-6 && c2 > 1e-6)
                    || (c0 < -1e-6 && c1 < -1e-6 && c2 < -1e-6)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn is_blunt_razor_boundary_edge(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    patch_idx: usize,
    be: &PatchBoundaryEdge,
    n_out: Vec3,
    min_wall: f64,
    cos_20: f64,
) -> bool {
    let Some(ap) = be.adj_patch else {
        return false;
    };
    if ap == patch_idx {
        return false;
    }
    let cap = &patches[ap];
    let mid3 = (mesh.verts[be.u] + mesh.verts[be.v]) * 0.5;
    let ek_start = edge_key(be.u, be.v);
    let Some(cap_be) = cap
        .boundary_edges
        .iter()
        .find(|cbe| edge_key(cbe.u, cbe.v) == ek_start)
    else {
        return false;
    };
    let dp = mid3 - cap.origin;
    let p2_cap = (dp.dot(cap.u_axis), dp.dot(cap.v_axis));
    let cap_span = patch_inward_span_2d(cap, p2_cap, cap_be);
    let max_cap_span = 1.5 * min_wall;
    if cap_span >= max_cap_span {
        return false;
    }

    let edge_len = (mesh.verts[be.v] - mesh.verts[be.u]).len();
    let mut nearby_normals = vec![n_out];
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(patch_idx);
    visited.insert(ap);
    queue.push_back(ap);

    while let Some(cur_pid) = queue.pop_front() {
        let cur = &patches[cur_pid];
        for cbe in &cur.boundary_edges {
            let Some(opp_p) = cbe.adj_patch else {
                continue;
            };
            if opp_p == patch_idx || visited.contains(&opp_p) {
                continue;
            }
            let va = mesh.verts[cbe.u];
            let vb = mesh.verts[cbe.v];
            let closest = closest_pt_on_seg_3d(mid3, va, vb);
            if (closest - mid3).len() > max_cap_span {
                continue;
            }
            let opp_n = patches[opp_p].normal;
            if (closest - mid3).dot(-n_out) > 0.0 {
                if n_out.dot(opp_n) <= -cos_20 {
                    return true;
                }
                if n_out.dot(opp_n) < -0.25
                    && !nearby_normals.iter().any(|&existing| existing.dot(opp_n) > 0.995)
                {
                    nearby_normals.push(opp_n);
                }
            }
            if visited.len() < 16 {
                visited.insert(opp_p);
                queue.push_back(opp_p);
            }
        }
    }
    edge_len < 2.0 * min_wall && is_acute_3_sided_needle(&nearby_normals, 10.0f64.to_radians().sin())
}

struct BoundaryVertexStub {
    vert: usize,
    is_out: bool,
    dir: (f64, f64),
    pos2: (f64, f64),
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal DFM geometry helper passing precomputed mesh adjacency tables"
)]
fn has_opposing_vert_or_ridge_face(
    mesh: &PolyMesh,
    patch_idx: usize,
    patch_normal: Vec3,
    v_idx: usize,
    vert_faces: &[Vec<usize>],
    vert_neighbors: &[Vec<(usize, f64)>],
    face_to_patch: &[usize],
    face_normals: &[Vec3],
    cos_20: f64,
    min_wall: f64,
) -> bool {
    let is_opp_face = |f_opp: usize| -> bool {
        let opp_p = face_to_patch.get(f_opp).copied().unwrap_or(usize::MAX);
        opp_p != usize::MAX
            && opp_p != patch_idx
            && patch_normal.dot(face_normals[f_opp]) <= -cos_20
    };

    if vert_faces
        .get(v_idx)
        .is_some_and(|inc| inc.iter().any(|&f_opp| is_opp_face(f_opp)))
    {
        return true;
    }

    let sin_10 = 10.0f64.to_radians().sin();
    let mut apex_normals = vec![patch_normal];
    if let Some(inc) = vert_faces.get(v_idx) {
        for &f_opp in inc {
            let opp_p = face_to_patch.get(f_opp).copied().unwrap_or(usize::MAX);
            if opp_p != usize::MAX && opp_p != patch_idx {
                let fnrm = face_normals[f_opp];
                if fnrm.is_finite()
                    && fnrm.len_sq() >= 0.5
                    && patch_normal.dot(fnrm) < -0.25
                    && !apex_normals.iter().any(|&n| n.dot(fnrm) > 0.995)
                {
                    apex_normals.push(fnrm);
                }
            }
        }
    }
    if is_acute_3_sided_needle(&apex_normals, sin_10) {
        return true;
    }

    let max_dist = 1.5 * min_wall;
    if max_dist <= 0.0 || !max_dist.is_finite() || v_idx >= mesh.verts.len() {
        return false;
    }

    let v_start = mesh.verts[v_idx];
    let inward = -patch_normal;
    const MAX_VISITED: usize = 64;
    let mut best: Vec<(usize, f64)> = Vec::with_capacity(16);
    best.push((v_idx, 0.0));
    let mut expanded = [false; MAX_VISITED];

    loop {
        let mut pick_idx = None;
        let mut pick_dist = f64::INFINITY;
        for (idx, &(_, d)) in best.iter().enumerate() {
            if !expanded[idx] && d < pick_dist {
                pick_dist = d;
                pick_idx = Some(idx);
            }
        }
        let Some(cur_slot) = pick_idx else {
            break;
        };
        expanded[cur_slot] = true;
        let cur_v = best[cur_slot].0;

        if cur_v != v_idx
            && (mesh.verts[cur_v] - v_start).dot(inward) > 0.0
            && vert_faces
                .get(cur_v)
                .is_some_and(|inc| inc.iter().any(|&f_opp| is_opp_face(f_opp)))
        {
            return true;
        }

        if let Some(nbrs) = vert_neighbors.get(cur_v) {
            for &(nb, edge_len) in nbrs {
                let nd = pick_dist + edge_len;
                if nd > max_dist + 1e-9 {
                    continue;
                }
                if let Some(existing) = best.iter_mut().find(|(v, _)| *v == nb) {
                    if nd < existing.1 {
                        existing.1 = nd;
                    }
                } else if best.len() < MAX_VISITED {
                    best.push((nb, nd));
                }
            }
        }
    }

    false
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal DFM geometry helper passing precomputed mesh adjacency tables"
)]
fn collect_patch_vertex_tip_samples(
    mesh: &PolyMesh,
    patch_idx: usize,
    patch: &PlanarPatch,
    patch_tris: &[PatchTri],
    vert_faces: &[Vec<usize>],
    vert_neighbors: &[Vec<(usize, f64)>],
    face_to_patch: &[usize],
    face_normals: &[Vec3],
    cos_20: f64,
    min_wall: f64,
    max_added: usize,
    out: &mut Vec<(Vec3, usize)>,
) {
    if patch.boundary_edges.is_empty() || max_added == 0 {
        return;
    }
    let mut stubs: Vec<BoundaryVertexStub> =
        Vec::with_capacity(patch.boundary_edges.len() * 2);
    for be in &patch.boundary_edges {
        let ex = be.b2.0 - be.a2.0;
        let ey = be.b2.1 - be.a2.1;
        let elen = ex.hypot(ey);
        if elen < 1e-9 {
            continue;
        }
        let dir = (ex / elen, ey / elen);
        stubs.push(BoundaryVertexStub {
            vert: be.u,
            is_out: true,
            dir,
            pos2: be.a2,
        });
        stubs.push(BoundaryVertexStub {
            vert: be.v,
            is_out: false,
            dir: (-dir.0, -dir.1),
            pos2: be.b2,
        });
    }
    stubs.sort_unstable_by_key(|s| s.vert);

    let mut added = 0usize;
    let mut i = 0usize;
    while i < stubs.len() && added < max_added {
        let v_idx = stubs[i].vert;
        let mut j = i + 1;
        while j < stubs.len() && stubs[j].vert == v_idx {
            j += 1;
        }
        if j - i == 2 && stubs[i].is_out != stubs[i + 1].is_out {
            let (d_out, v2) = if stubs[i].is_out {
                (stubs[i].dir, stubs[i].pos2)
            } else {
                (stubs[i + 1].dir, stubs[i + 1].pos2)
            };
            let d_in = if stubs[i].is_out {
                stubs[i + 1].dir
            } else {
                stubs[i].dir
            };
            let cross = d_out.0 * d_in.1 - d_out.1 * d_in.0;
            let dot = d_out.0 * d_in.0 + d_out.1 * d_in.1;
            if cross > 1e-6 {
                let has_opposing_vert_face = dot <= 0.5
                    && has_opposing_vert_or_ridge_face(
                        mesh,
                        patch_idx,
                        patch.normal,
                        v_idx,
                        vert_faces,
                        vert_neighbors,
                        face_to_patch,
                        face_normals,
                        cos_20,
                        min_wall,
                    );
                if dot > 0.5 || has_opposing_vert_face {
                    let bx = d_out.0 + d_in.0;
                    let by = d_out.1 + d_in.1;
                    let blen = bx.hypot(by);
                    if blen > 1e-6 {
                        let bisector = (bx / blen, by / blen);
                        for probe_d in [0.15 * min_wall, 0.5 * min_wall] {
                            let q = (v2.0 + bisector.0 * probe_d, v2.1 + bisector.1 * probe_d);
                            if let Some((pt3, owner_fi)) = find_pt_in_patch_tris(q, patch_tris) {
                                let before = out.len();
                                push_unique_sample(out, pt3, owner_fi);
                                if out.len() > before {
                                    added += 1;
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }
        i = j;
    }
}

fn patch_extent_from_point(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    start_patch_idx: usize,
    apex: Vec3,
    min_wall: f64,
) -> f64 {
    let start_n = patches[start_patch_idx].normal;
    let bfs_radius = 4.0 * min_wall;
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(start_patch_idx);
    queue.push_back(start_patch_idx);
    let mut max_d = 0.0f64;

    while let Some(pid) = queue.pop_front() {
        let p = &patches[pid];
        for be in &p.boundary_edges {
            let va = mesh.verts[be.u];
            let vb = mesh.verts[be.v];
            max_d = max_d.max((va - apex).len()).max((vb - apex).len());
            if max_d >= 2.0 * min_wall {
                return max_d;
            }
            if let Some(ap) = be.adj_patch {
                if !visited.contains(&ap)
                    && start_n.dot(patches[ap].normal) >= 0.866
                    && dist_pt_seg_3d(apex, va, vb) <= bfs_radius
                    && visited.len() < 64
                {
                    visited.insert(ap);
                    queue.push_back(ap);
                }
            }
        }
    }
    max_d
}

fn is_convex_apex_self_hit(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    face_to_patch: &[usize],
    patch_idx: usize,
    origin: Vec3,
    hit: &crate::print::bvh::RayHit,
    min_wall: f64,
) -> bool {
    let Some(&hit_patch_idx) = face_to_patch.get(hit.face_idx) else {
        return false;
    };
    if hit_patch_idx == usize::MAX || hit_patch_idx == patch_idx {
        return false;
    }
    let patch = &patches[patch_idx];
    let hit_patch = &patches[hit_patch_idx];
    let delta = hit.point - origin;
    if delta.dot(patch.normal) >= -1e-6 || delta.dot(hit.normal) <= 1e-6 {
        return false;
    }

    let max_apex_dist = 3.0 * min_wall;
    let min_span = 2.0 * min_wall;

    // If patch and hit_patch share a boundary edge near the hit, is_convex_corner_self_hit
    // already evaluated whether both flanks meet the >= 2 * min_wall inward span requirement.
    if patch.boundary_edges.iter().any(|be| {
        be.adj_patch == Some(hit_patch_idx)
            && dist_pt_seg_3d(origin, mesh.verts[be.u], mesh.verts[be.v]) <= max_apex_dist
            && dist_pt_seg_3d(hit.point, mesh.verts[be.u], mesh.verts[be.v]) <= max_apex_dist
    }) {
        return false;
    }

    for be in &patch.boundary_edges {
        let v_idx = be.u;
        let v_pos = mesh.verts[v_idx];
        if (origin - v_pos).len() > max_apex_dist || (hit.point - v_pos).len() > max_apex_dist {
            continue;
        }
        let shared = hit_patch.boundary_edges.iter().any(|hbe| {
            hbe.u == v_idx || (mesh.verts[hbe.u] - v_pos).len_sq() < 1e-8
        });
        if !shared {
            continue;
        }
        if patch_extent_from_point(mesh, patches, patch_idx, v_pos, min_wall) >= min_span
            && patch_extent_from_point(mesh, patches, hit_patch_idx, v_pos, min_wall) >= min_span
        {
            return true;
        }
    }

    false
}

// -----------------------------------------------------------------------------
// Bridge Chain Helpers
// -----------------------------------------------------------------------------

fn build_edge_chains(edges: &[(usize, usize)]) -> Vec<(Vec<usize>, bool)> {
    if edges.is_empty() {
        return Vec::new();
    }
    let mut adj: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for (ei, &(u, v)) in edges.iter().enumerate() {
        adj.entry(u).or_default().push((v, ei));
        adj.entry(v).or_default().push((u, ei));
    }
    let mut used = vec![false; edges.len()];
    let mut chains = Vec::new();

    // Walk open chains starting from degree-1 endpoints first
    let mut starts: Vec<usize> = adj
        .iter()
        .filter(|(_, nbrs)| nbrs.len() == 1)
        .map(|(&v, _)| v)
        .collect();
    starts.sort_unstable();

    for s in starts {
        let mut chain_verts = vec![s];
        let mut cur = s;
        loop {
            let mut next = None;
            if let Some(nbrs) = adj.get(&cur) {
                for &(nb, ei) in nbrs {
                    if !used[ei] {
                        used[ei] = true;
                        next = Some(nb);
                        break;
                    }
                }
            }
            if let Some(nb) = next {
                chain_verts.push(nb);
                cur = nb;
            } else {
                break;
            }
        }
        if chain_verts.len() >= 2 {
            let is_closed = chain_verts.first() == chain_verts.last() && chain_verts.len() >= 4;
            chains.push((chain_verts, is_closed));
        }
    }

    // Remaining closed loops or components
    let mut all_verts: Vec<usize> = adj.keys().copied().collect();
    all_verts.sort_unstable();
    for s in all_verts {
        let has_unused = adj
            .get(&s)
            .is_some_and(|nbrs| nbrs.iter().any(|&(_, ei)| !used[ei]));
        if !has_unused {
            continue;
        }
        let mut chain_verts = vec![s];
        let mut cur = s;
        loop {
            let mut next = None;
            if let Some(nbrs) = adj.get(&cur) {
                for &(nb, ei) in nbrs {
                    if !used[ei] {
                        used[ei] = true;
                        next = Some(nb);
                        break;
                    }
                }
            }
            if let Some(nb) = next {
                chain_verts.push(nb);
                cur = nb;
                if cur == s {
                    break;
                }
            } else {
                break;
            }
        }
        if chain_verts.len() >= 2 {
            let is_closed = chain_verts.first() == chain_verts.last() && chain_verts.len() >= 4;
            chains.push((chain_verts, is_closed));
        }
    }

    chains
}

fn is_nearly_collinear_2d(pts: &[(f64, f64)], tol: f64) -> bool {
    if pts.len() <= 2 {
        return true;
    }
    let a = pts[0];
    let mut b = pts[pts.len() - 1];
    let mut max_d2 = (b.0 - a.0).powi(2) + (b.1 - a.1).powi(2);
    for &p in pts {
        let d2 = (p.0 - a.0).powi(2) + (p.1 - a.1).powi(2);
        if d2 > max_d2 {
            max_d2 = d2;
            b = p;
        }
    }
    let len = max_d2.sqrt();
    if len < 1e-6 {
        return true;
    }
    for &p in pts {
        let dist = ((b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)).abs() / len;
        if dist > tol {
            return false;
        }
    }
    true
}

fn min_dist_to_points_2d(p: (f64, f64), pts: &[(f64, f64)]) -> f64 {
    let mut best = f64::INFINITY;
    for &q in pts {
        let d = (p.0 - q.0).hypot(p.1 - q.1);
        if d < best {
            best = d;
        }
    }
    if best.is_finite() {
        best
    } else {
        0.0
    }
}

fn min_pt_to_polyline_2d(p: (f64, f64), poly: &[(f64, f64)]) -> f64 {
    if poly.is_empty() {
        return f64::INFINITY;
    }
    if poly.len() == 1 {
        return (p.0 - poly[0].0).hypot(p.1 - poly[0].1);
    }
    let mut best = f64::INFINITY;
    for i in 0..(poly.len() - 1) {
        let d = dist_pt_seg_2d(p, poly[i], poly[i + 1]);
        if d < best {
            best = d;
        }
    }
    best
}

fn chain_gap_2d(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return f64::INFINITY;
    }
    // Symmetric minimum distance between polylines A and B
    let mut min_d = f64::INFINITY;
    for &p in a {
        min_d = min_d.min(min_pt_to_polyline_2d(p, b));
    }
    for &p in b {
        min_d = min_d.min(min_pt_to_polyline_2d(p, a));
    }
    min_d
}

fn dist_pt_seg_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let l2 = vx * vx + vy * vy;
    if l2 < 1e-12 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / l2).clamp(0.0, 1.0);
    let qx = a.0 + t * vx;
    let qy = a.1 + t * vy;
    (p.0 - qx).hypot(p.1 - qy)
}

// -----------------------------------------------------------------------------
// 2D Slice Contour Extraction & Winding-Number Support Check
// -----------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct SliceSeg {
    p0: (f64, f64),
    p1: (f64, f64),
    face_idx: usize,
}

#[derive(Clone)]
struct SliceLoop {
    pts: Vec<(f64, f64)>,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    is_hole: bool,
    face_indices: Vec<usize>,
}

fn extract_slice_loops(mesh: &PolyMesh, z: f64) -> Vec<SliceLoop> {
    let mut segs: Vec<SliceSeg> = Vec::new();
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                continue;
            }
            let v = [mesh.verts[ia], mesh.verts[ib], mesh.verts[ic]];
            let d = [v[0].z - z, v[1].z - z, v[2].z - z];
            let above = [d[0] >= 0.0, d[1] >= 0.0, d[2] >= 0.0];
            let cnt = above.iter().filter(|&&b| b).count();
            if cnt == 0 || cnt == 3 {
                continue;
            }
            let mut pts = [(0.0, 0.0); 2];
            let mut k = 0usize;
            for i in 0..3 {
                let j = (i + 1) % 3;
                if above[i] != above[j] {
                    let t = d[i] / (d[i] - d[j]);
                    let p = v[i].lerp(v[j], t);
                    if k < 2 {
                        pts[k] = (p.x, p.y);
                        k += 1;
                    }
                }
            }
            if k == 2 {
                let len = (pts[1].0 - pts[0].0).hypot(pts[1].1 - pts[0].1);
                if len > 1e-8 {
                    let n = (v[1] - v[0]).cross(v[2] - v[0]);
                    let dx = pts[1].0 - pts[0].0;
                    let dy = pts[1].1 - pts[0].1;
                    let (p0, p1) = if dy * n.x - dx * n.y >= 0.0 {
                        (pts[0], pts[1])
                    } else {
                        (pts[1], pts[0])
                    };
                    segs.push(SliceSeg {
                        p0,
                        p1,
                        face_idx: fi,
                    });
                }
            }
        }
    }

    if segs.is_empty() {
        return Vec::new();
    }

    #[inline]
    fn qkey(p: (f64, f64)) -> (i64, i64) {
        ((p.0 * 1e4).round() as i64, (p.1 * 1e4).round() as i64)
    }

    let mut start_map: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(segs.len());
    for (idx, s) in segs.iter().enumerate() {
        start_map.entry(qkey(s.p0)).or_default().push(idx);
    }

    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();

    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let origin = segs[start].p0;
        let mut cur = segs[start].p1;
        let mut pts = vec![origin, cur];
        let mut face_set = BTreeSet::new();
        face_set.insert(segs[start].face_idx);

        for _ in 0..segs.len() {
            if (cur.0 - origin.0).powi(2) + (cur.1 - origin.1).powi(2) < 1e-8 {
                break;
            }
            let mut next_idx = None;
            let mut best_d2 = 1e-6;
            let (qx, qy) = qkey(cur);
            for ox in -1..=1 {
                for oy in -1..=1 {
                    if let Some(cands) =
                        start_map.get(&(qx.saturating_add(ox), qy.saturating_add(oy)))
                    {
                        for &j in cands {
                            if used[j] {
                                continue;
                            }
                            let d2 =
                                (segs[j].p0.0 - cur.0).powi(2) + (segs[j].p0.1 - cur.1).powi(2);
                            if d2 < best_d2 {
                                best_d2 = d2;
                                next_idx = Some(j);
                            }
                        }
                    }
                }
            }
            if next_idx.is_none() {
                let mut fb_d2 = 1e-4;
                for (j, seg) in segs.iter().enumerate() {
                    if used[j] {
                        continue;
                    }
                    let d2 = (seg.p0.0 - cur.0).powi(2) + (seg.p0.1 - cur.1).powi(2);
                    if d2 < fb_d2 {
                        fb_d2 = d2;
                        next_idx = Some(j);
                    }
                }
            }
            if let Some(ni) = next_idx {
                used[ni] = true;
                cur = segs[ni].p1;
                pts.push(cur);
                face_set.insert(segs[ni].face_idx);
            } else {
                break;
            }
        }

        if pts.len() >= 3
            && pts.last().is_some_and(|last| {
                (last.0 - pts[0].0).powi(2) + (last.1 - pts[0].1).powi(2) < 1e-6
            })
        {
            pts.pop();
        }
        if pts.len() < 3 {
            continue;
        }

        let mut area2 = 0.0f64;
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            area2 += a.0 * b.1 - b.0 * a.1;
            min_x = min_x.min(a.0);
            min_y = min_y.min(a.1);
            max_x = max_x.max(a.0);
            max_y = max_y.max(a.1);
        }
        let area = 0.5 * area2;
        if area.abs() <= 1e-5 {
            continue;
        }
        loops.push(SliceLoop {
            pts,
            min_x,
            min_y,
            max_x,
            max_y,
            is_hole: area < 0.0,
            face_indices: face_set.into_iter().collect(),
        });
    }

    loops
}

#[inline]
fn is_left(a: (f64, f64), b: (f64, f64), q: (f64, f64)) -> f64 {
    (b.0 - a.0) * (q.1 - a.1) - (q.0 - a.0) * (b.1 - a.1)
}

fn winding_number_loop(q: (f64, f64), lp: &SliceLoop) -> i32 {
    if q.0 < lp.min_x - 1e-6
        || q.0 > lp.max_x + 1e-6
        || q.1 < lp.min_y - 1e-6
        || q.1 > lp.max_y + 1e-6
    {
        return 0;
    }
    let mut wn = 0i32;
    let n = lp.pts.len();
    for i in 0..n {
        let a = lp.pts[i];
        let b = lp.pts[(i + 1) % n];
        if a.1 <= q.1 {
            if b.1 > q.1 && is_left(a, b, q) > 0.0 {
                wn += 1;
            }
        } else if b.1 <= q.1 && is_left(a, b, q) < 0.0 {
            wn -= 1;
        }
    }
    wn
}

fn point_in_slice_solid(q: (f64, f64), prev_loops: &[SliceLoop]) -> bool {
    let mut w_sum = 0i32;
    for lp in prev_loops {
        w_sum += winding_number_loop(q, lp);
    }
    w_sum > 0
}

fn interior_point_of_loop(lp: &SliceLoop) -> Option<(f64, f64)> {
    let y_mid = 0.5 * (lp.min_y + lp.max_y);
    let mut xs = Vec::new();
    let n = lp.pts.len();
    for i in 0..n {
        let a = lp.pts[i];
        let b = lp.pts[(i + 1) % n];
        if (a.1 <= y_mid && b.1 > y_mid) || (b.1 <= y_mid && a.1 > y_mid) {
            let t = (y_mid - a.1) / (b.1 - a.1);
            xs.push(a.0 + t * (b.0 - a.0));
        }
    }
    xs.sort_by(|a, b| a.total_cmp(b));
    if xs.len() >= 2 {
        Some((0.5 * (xs[0] + xs[1]), y_mid))
    } else {
        let cx = lp.pts.iter().map(|p| p.0).sum::<f64>() / (n as f64);
        let cy = lp.pts.iter().map(|p| p.1).sum::<f64>() / (n as f64);
        Some((cx, cy))
    }
}

fn segs_intersect_2d(
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
    d: (f64, f64),
) -> bool {
    let ab_max_x = a.0.max(b.0);
    let ab_min_x = a.0.min(b.0);
    let cd_max_x = c.0.max(d.0);
    let cd_min_x = c.0.min(d.0);
    if ab_max_x < cd_min_x - 1e-6 || cd_max_x < ab_min_x - 1e-6 {
        return false;
    }
    let ab_max_y = a.1.max(b.1);
    let ab_min_y = a.1.min(b.1);
    let cd_max_y = c.1.max(d.1);
    let cd_min_y = c.1.min(d.1);
    if ab_max_y < cd_min_y - 1e-6 || cd_max_y < ab_min_y - 1e-6 {
        return false;
    }
    let d1 = is_left(c, d, a);
    let d2 = is_left(c, d, b);
    let d3 = is_left(a, b, c);
    let d4 = is_left(a, b, d);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn is_loop_supported_by_prev(
    lp: &SliceLoop,
    cur_loops: &[SliceLoop],
    prev_loops: &[SliceLoop],
    support_tol: f64,
) -> bool {
    let mut aabb_overlap_prev = Vec::new();
    for (idx, prev) in prev_loops.iter().enumerate() {
        if !prev.is_hole
            && lp.max_x >= prev.min_x - support_tol
            && lp.min_x <= prev.max_x + support_tol
            && lp.max_y >= prev.min_y - support_tol
            && lp.min_y <= prev.max_y + support_tol
        {
            aabb_overlap_prev.push(idx);
        }
    }
    if aabb_overlap_prev.is_empty() {
        return false;
    }

    // Sample up to 32 vertices + 1 scanline interior point
    let step = (lp.pts.len() / 32).max(1);
    let mut samples: Vec<(f64, f64)> = lp.pts.iter().step_by(step).copied().collect();
    if let Some(ip) = interior_point_of_loop(lp) {
        samples.push(ip);
    }

    for &q in &samples {
        if point_in_slice_solid(q, prev_loops) {
            return true;
        }
        for &pi in &aabb_overlap_prev {
            let prev = &prev_loops[pi];
            for i in 0..prev.pts.len() {
                let a = prev.pts[i];
                let b = prev.pts[(i + 1) % prev.pts.len()];
                if dist_pt_seg_2d(q, a, b) <= support_tol {
                    return true;
                }
            }
        }
    }

    // Check whether any solid point of prev_loops supports lp from underneath (covers wide flanges & hollow flanged pipes)
    for &pi in &aabb_overlap_prev {
        let prev = &prev_loops[pi];
        let p_step = (prev.pts.len() / 32).max(1);
        let mut p_samples: Vec<(f64, f64)> = prev.pts.iter().step_by(p_step).copied().collect();
        if let Some(ip) = interior_point_of_loop(prev) {
            if point_in_slice_solid(ip, prev_loops) {
                p_samples.push(ip);
            }
        }
        for &q in &p_samples {
            if winding_number_loop(q, lp) > 0 && point_in_slice_solid(q, cur_loops) {
                return true;
            }
        }
    }

    // Check crossing edges (thin crossing ribs)
    for &pi in &aabb_overlap_prev {
        let prev = &prev_loops[pi];
        for i in 0..lp.pts.len() {
            let a = lp.pts[i];
            let b = lp.pts[(i + 1) % lp.pts.len()];
            for j in 0..prev.pts.len() {
                let c = prev.pts[j];
                let d = prev.pts[(j + 1) % prev.pts.len()];
                if segs_intersect_2d(a, b, c, d) {
                    return true;
                }
            }
        }
    }

    false
}

#[cfg(test)]
mod tests;
