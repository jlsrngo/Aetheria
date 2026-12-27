
use crate::analytic::{AnalyticSurface, SurfaceRef, MIN_ANALYTIC_CURVED_SEGS};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;
use std::f64::consts::PI;

pub mod basic;
pub mod extra;
pub mod garment_fit;
pub mod hair_lock;
pub mod head_base_mesh;
pub mod head_hair;
pub mod head_hair_groom;
pub mod head_spec;
pub mod head_zones;
pub mod human_base_mesh;
pub mod loft_refine;
pub mod nurbs_patch;
pub mod sheet;
pub mod text_gear;
pub mod thread_sweep;
pub mod tube_loft;
pub mod ttf_text;

pub use basic::{
    make_box, make_box_ex, make_cone, make_cone_ex, make_cylinder, make_cylinder_ex, make_revolve,
    make_sphere, make_sphere_ex, make_torus, make_torus_ex, try_make_box, try_make_cone,
    try_make_cylinder, try_make_sphere, try_make_torus,
};
pub use extra::{make_monkey, make_quadsphere};
pub use garment_fit::{make_garment_fit, GarmentFitParams, GarmentRegion};
pub use hair_lock::{make_hair_lock, HairLockParams};
pub use head_base_mesh::{make_head_base_mesh, trim_head_bust_base, HeadBaseMeshParams};
pub use head_hair::{make_head_brows, make_head_eyes, make_head_hair_cc0_short, make_head_hair_strands};
pub use head_hair_groom::{make_head_hair_groom, HairGroomStyle, HeadHairGroomParams, HeroLockStyle};
pub use head_spec::{build_head_bust_from_json, BuiltHeadBust};
pub use head_zones::{apply_head_sculpt_layer, HeadSculptLayer, HeadSculptOp, HeadZone, HeadZoneFrame};
pub use human_base_mesh::{make_human_base_mesh, HumanBaseMeshParams};
pub use nurbs_patch::{make_nurbs_patch, make_nurbs_patch_ex, NurbsPatchOptions};
pub use sheet::{make_sheet, make_sheet_smooth, make_sheet_with_budget};
pub use text_gear::{make_gear, make_text_3d};
pub use ttf_text::{
    make_text_3d_from_ttf, make_text_3d_from_ttf_ex, TextAlignX, TextAlignY, TextOverflow,
    TtfTextOptions,
};
pub use thread_sweep::{make_sweep, make_thread, thread_ring_count};
pub use tube_loft::{
    make_arc_tube, make_extrude_2d, make_loft, make_loft_exact, make_loft_ext,
    make_loft_ext_with_budget, make_loft_smooth, make_pipe, make_tube,
};
pub(crate) use thread_sweep::add_sweep_rings;
pub use thread_sweep::{THREAD_MAX_RINGS, THREAD_RINGS_PER_PITCH};

use loft_refine::*;

pub fn make_garment_panel(
    width: f64,
    height: f64,
    thickness: f64,
    hem_width: f64,
    pleat_count: usize,
    pleat_depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !width.is_finite() || !height.is_finite() || width <= 1e-4 || height <= 1e-4 {
        return Err("garment panel width and height must be positive".into());
    }
    let cols = (pleat_count.max(1) * 4 + 8).clamp(12, 48);
    let rows = 12usize;
    let hem_frac = (hem_width / width.min(height)).clamp(0.0, 0.3);
    let p_depth = pleat_depth.clamp(-0.25, 0.25);
    let thick = thickness.abs().clamp(0.001, 0.05);

    let mut grid = Vec::with_capacity(rows);
    for r in 0..rows {
        let v = (r as f64) / ((rows - 1) as f64);
        let z = (v - 0.5) * height;
        let hem_v = if v < hem_frac || v > 1.0 - hem_frac {
            thick * 0.45
        } else {
            0.0
        };
        let mut row = Vec::with_capacity(cols);
        for c in 0..cols {
            let u = (c as f64) / ((cols - 1) as f64);
            let x = (u - 0.5) * width;
            let pleat = if pleat_count > 0 {
                let env = (1.0 - v).powf(0.8);
                (u * (pleat_count as f64) * 2.0 * PI).sin() * p_depth * env
            } else {
                0.0
            };
            let hem_u = if u < hem_frac || u > 1.0 - hem_frac {
                thick * 0.45
            } else {
                0.0
            };
            row.push(Vec3::new(x, pleat + hem_u.max(hem_v), z));
        }
        grid.push(row);
    }

    let shell = make_sheet(&grid, thick, false, op_id)?;
    Ok(shell)
}
