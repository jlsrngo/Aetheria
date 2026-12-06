//! Universal Strand & Groom Planner (`groom.rs`) executing 100% through `forma-core`.
//!
//! Generates layered organic strand assemblies (anime hair bangs, side locks, cascading back hair,
//! twintails/ponytails, animal fur/tail tufts, tassels, foliage/grass clusters) strictly by
//! planning 3D guide curves, elliptical ribbon cross-sections, and non-linear taper profiles,
//! then calling `forma_core::enhanced::sweep::make_tapered_curve_sweep`.
//!
//! ZERO mesh geometry is constructed manually outside `forma-core`.

use forma_core::enhanced::surfaces::apply_box_face_uvs;
use forma_core::enhanced::sweep::make_tapered_curve_sweep;
use forma_core::math::Vec3;
use forma_core::mesh::{Material, PolyMesh};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

/// Declarative layer of organic tapered strands distributed around an anchor dome/ring.
/// Works in Forma Z-up coordinates (`+Z` = up, `-Y` = front/forward, `+X` = right).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrandLayerSpec {
    pub name: String,
    /// Anchor sphere/ellipsoid center in Forma Z-up coordinates.
    pub origin: [f64; 3],
    /// Radius at which strand roots attach around `origin` (horizontal X/Y).
    pub anchor_radius_xy: f64,
    /// Vertical offset of root attachment relative to `origin.z`.
    pub root_z_offset: f64,
    /// Starting azimuth angle in degrees (`0°` = front `-Y`, `90°` = right `+X`, `180°` = back `+Y`).
    pub azimuth_start_deg: f64,
    /// Ending azimuth angle in degrees.
    pub azimuth_end_deg: f64,
    /// Number of distinct layered strands across the azimuth span.
    pub strand_count: usize,
    /// Total hanging/sweeping arc length of each strand.
    pub length: f64,
    /// Outward flare distance at mid/tip so strands clear the underlying head/body smoothly.
    pub outward_flare: f64,
    /// Cross-section width at widest point (horizontal ribbon width).
    pub width: f64,
    /// Cross-section thickness (flatness of ribbon).
    pub thickness: f64,
    /// Gentle spiral curl/wave amplitude near lower half of strand.
    pub wave_amp: f64,
    /// Tip pinch sharpness (`0.08..0.35`, smaller = sharper anime tip).
    pub tip_scale: f64,
    /// Optional RGBA material color assigned to each generated `PolyMesh`.
    pub color: [f32; 4],
}

/// Complete declarative multi-layer groom specification.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroomSpec {
    pub layers: Vec<StrandLayerSpec>,
    /// Number of segments around each elliptical strand cross-section (`6..16`).
    pub profile_segs: usize,
    /// Number of guide curve stations along each strand (`5..16`).
    pub curve_steps: usize,
}

impl Default for GroomSpec {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            profile_segs: 8,
            curve_steps: 7,
        }
    }
}

/// Plans all strand guide curves and executes every strand strictly through
/// `forma_core::enhanced::sweep::make_tapered_curve_sweep`, returning named watertight `PolyMesh`es.
pub fn plan_and_build_groom(spec: &GroomSpec) -> Result<Vec<(String, PolyMesh)>, String> {
    let segs = spec.profile_segs.clamp(6, 16);
    let steps = spec.curve_steps.clamp(4, 16);
    let mut out = Vec::new();
    let mut op_id = 10u32;

    for layer in &spec.layers {
        let count = layer.strand_count.clamp(1, 48);
        let rx = (layer.width * 0.5).max(0.004);
        let ry = (layer.thickness * 0.5).max(0.002);
        let profile_2d: Vec<(f64, f64)> = (0..segs)
            .map(|i| {
                let th = (i as f64 / segs as f64) * TAU;
                // Slightly crescent/ribbon cross-section for crisp anime hair lock speculars
                (rx * th.cos(), ry * th.sin())
            })
            .collect();

        let tip_s = layer.tip_scale.clamp(0.05, 0.50);
        // Non-linear organic anime strand taper: snug root -> full mid-body -> crisp tapered point
        let scale_keys = vec![
            (0.00, 0.58),
            (0.18, 1.00),
            (0.55, 0.88),
            (0.84, 0.44),
            (1.00, tip_s),
        ];

        for i in 0..count {
            let frac = if count == 1 {
                0.5
            } else {
                i as f64 / (count - 1) as f64
            };
            let az_deg = layer.azimuth_start_deg
                + (layer.azimuth_end_deg - layer.azimuth_start_deg) * frac;
            let az = az_deg.to_radians();
            // Azimuth 0° = front (-Y in Forma Z-up), +90° = right (+X), 180° = back (+Y)
            let dir_x = az.sin();
            let dir_y = -az.cos();
            let tan_x = az.cos();
            let tan_y = az.sin();

            // Deterministic slight length & phase variation between neighboring locks for organic flow
            let jitter = ((i as f64 * 1.618_033_9).sin()) * 0.08;
            let len = (layer.length * (1.0 + jitter)).max(0.03);
            let mut path = Vec::with_capacity(steps);

            for s in 0..steps {
                let t = s as f64 / (steps - 1) as f64;
                // Smooth arched drape: leaves scalp outward cleanly then falls downward along -Z
                let arch_out = layer.anchor_radius_xy
                    + layer.outward_flare * (0.28 + 0.72 * (t * PI * 0.75).sin().max(0.0))
                    + 0.18 * layer.outward_flare * t * t;
                let z_drop = layer.root_z_offset - len * (0.15 * t + 0.85 * t.powf(1.22));
                let wave = layer.wave_amp * t * t * (t * PI * 1.5 + i as f64 * 0.9).sin();

                let px = layer.origin[0] + dir_x * arch_out + tan_x * wave;
                let py = layer.origin[1] + dir_y * arch_out + tan_y * wave;
                let pz = layer.origin[2] + z_drop;
                path.push(Vec3::new(px, py, pz));
            }

            let twist_deg = (wave_sign(i) * layer.wave_amp * 120.0).clamp(-35.0, 35.0);
            let mut mesh = make_tapered_curve_sweep(&profile_2d, &path, &scale_keys, twist_deg, false, op_id)?;
            apply_box_face_uvs(&mut mesh);
            let mut mat = Material::default();
            mat.name = format!("{}_mat", layer.name);
            mat.color = layer.color;
            mat.roughness = 0.42;
            mat.metallic = 0.02;
            mesh.materials = vec![mat];
            op_id += 1;

            out.push((format!("{}_{:02}", layer.name, i), mesh));
        }
    }

    Ok(out)
}

#[inline]
fn wave_sign(i: usize) -> f64 {
    if i % 2 == 0 { 1.0 } else { -1.0 }
}
