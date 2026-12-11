//! Public DFM report, issue, option, and summary data model.
use super::prelude::*;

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
