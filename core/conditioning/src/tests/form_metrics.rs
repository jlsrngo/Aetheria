use crate::cad::flatten_base;
use crate::form::{
    audit_mesh, fair_mesh, stabilize_mesh, AuditOptions, FairOptions, StabilizeOptions,
};
use crate::io::{
    export_studio_png, export_zebra_png,
};
use crate::math::Vec3;
use crate::mesh::{generate_scan_fixture, AssetState, Mesh};
use crate::physics::compute_physics_report;
use crate::png::decode_png;
use crate::repair::{
    fix_normals, normalize, weld,
};
use crate::subdiv::{subdivide_loop, SubdivOptions};
use crate::uv::unwrap_and_pack_uvs;
use std::sync::Arc;

#[test]
fn kiln_appendix_a3_topology_metrics_valence_small_loops_and_zero_faces() {
    // 1. Clean subdivided icosphere-like / statue mesh -> small_loops == 0, zf == 0%, low val_irr
    let mut clean = generate_scan_fixture("statue", 6, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut clean, 1e-4);
    fix_normals(&mut clean);
    subdivide_loop(
        &mut clean,
        SubdivOptions {
            levels: 1,
            compensate: true,
            crease_angle_deg: None,
            wpi_iters: 8,
        },
    );
    let st_clean = clean.stats();
    assert_eq!(st_clean.small_loops, 0);
    assert_eq!(st_clean.small_loops_per_1k, 0.0);
    assert_eq!(st_clean.zero_area_tris, 0);
    assert_eq!(st_clean.zero_face_pct, 0.0);
    assert!(
        st_clean.valence_irregularity < 0.25,
        "subdivided mesh should have low valence irregularity: {:.3}",
        st_clean.valence_irregularity
    );

    // 2. Mesh with 3 small holes (3-edge / 4-edge open loops) + 2 injected zero-area degenerate triangles
    let mut bad = generate_scan_fixture("statue", 6, 0.0, 3, 0, 0.0, 1.0).unwrap();
    weld(&mut bad, 1e-4);
    fix_normals(&mut bad);
    // Inject 2 collinear zero-area triangles (area == 0 < 1e-12)
    let v0 = bad.verts.len();
    bad.verts.push(Vec3::new(0.0, 0.0, 0.0));
    bad.verts.push(Vec3::new(1.0, 0.0, 0.0));
    bad.verts.push(Vec3::new(2.0, 0.0, 0.0));
    bad.tris.push([v0, v0 + 1, v0 + 2]);
    bad.tris.push([v0, v0 + 2, v0 + 1]);

    let st_bad = bad.stats();
    assert!(
        st_bad.small_loops >= 3,
        "expected >=3 small boundary loops, got {}",
        st_bad.small_loops
    );
    assert!(
        st_bad.small_loops_per_1k > 5.0,
        "expected noticeable SL/1k, got {:.2}",
        st_bad.small_loops_per_1k
    );
    assert_eq!(st_bad.zero_area_tris, 2);
    assert!(st_bad.zero_face_pct > 0.1 && st_bad.zero_face_pct < 2.0);
}

#[test]
fn formtaste_stabilize_repairs_overhanging_cantilever_preserving_volume_and_base() {
    // Build an unstable leaning pillar with a real flat resting foot: upper mass sheared +0.65m in X.
    let mut pillar = generate_scan_fixture("statue", 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut pillar, 1e-4);
    fix_normals(&mut pillar);
    normalize(&mut pillar, Some(1.6), true, true);
    flatten_base(&mut pillar, 0.08, None);
    let z_min_before = pillar.aabb().min.z;
    for v in &mut pillar.verts {
        let t = ((v.z - z_min_before) / 1.5).clamp(0.0, 1.0);
        if t > 0.06 {
            v.x += 1.20 * (t - 0.06).powf(1.2);
        }
    }
    let pr_before = compute_physics_report(&pillar, Some(1000.0), None);
    assert!(
        !pr_before.stable,
        "leaning pillar must start unstable, margin={}",
        pr_before.support_margin
    );
    assert!(
        pr_before.tip_angle_deg < -5.0,
        "expected negative tip angle, got {}",
        pr_before.tip_angle_deg
    );

    let sr = stabilize_mesh(&mut pillar, StabilizeOptions::default());
    assert!(
        sr.stable_after,
        "stabilize_mesh must make leaning pillar stable: margin={}",
        sr.margin_after
    );
    assert!(
        sr.margin_after > 0.02,
        "expected positive support margin, got {}",
        sr.margin_after
    );
    assert!(
        sr.tip_angle_after_deg > 2.0,
        "expected positive tip angle, got {}",
        sr.tip_angle_after_deg
    );
    assert!(
        sr.volume_rel_delta < 1e-3,
        "stabilize_mesh must preserve volume: rel_delta={}",
        sr.volume_rel_delta
    );
    assert!(
        pillar.stats().watertight,
        "stabilize_mesh must preserve watertightness"
    );
    assert!(
        (pillar.aabb().min.z - z_min_before).abs() < 1e-6,
        "base grounding z_min must stay invariant"
    );
}

#[test]
fn formtaste_fair_smooths_ripples_preserves_volume_and_protects_cad_creases() {
    // 1. Subdivided curved statue with injected sinusoidal surface ripples -> fair() slashes panel RMS
    //    while preserving watertightness, UVs, grounding, and signed volume (< 0.5% drift)!
    let mut noisy = generate_scan_fixture("statue", 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut noisy, 1e-4);
    fix_normals(&mut noisy);
    normalize(&mut noisy, Some(1.8), true, true);
    subdivide_loop(
        &mut noisy,
        SubdivOptions {
            levels: 1,
            compensate: true,
            crease_angle_deg: None,
            wpi_iters: 8,
        },
    );
    unwrap_and_pack_uvs(&mut noisy, 45.0, 0.01);
    let z_min_before = noisy.aabb().min.z;
    let vn = crate::form::vertex_normals_area_weighted(&noisy.verts, &noisy.tris);
    for (i, v) in noisy.verts.iter_mut().enumerate() {
        if v.z > z_min_before + 0.15 {
            let rip = 0.012 * (v.x * 26.0 + v.y * 22.0 + v.z * 28.0).sin();
            *v = *v + vn[i] * rip;
        }
    }

    let fr = fair_mesh(&mut noisy, FairOptions::default());
    assert!(fr.iters_applied >= 1);
    assert!(
        fr.panel_rms_after_deg < fr.panel_rms_before_deg * 0.70,
        "fair_mesh must strongly reduce surface-ripple dihedral RMS: before={:.2}° after={:.2}°",
        fr.panel_rms_before_deg, fr.panel_rms_after_deg
    );
    assert!(
        fr.volume_rel_delta < 0.005,
        "volume drift must stay < 0.5%, got {:.4}%",
        fr.volume_rel_delta * 100.0
    );
    assert!(
        noisy.stats().watertight,
        "fair_mesh must preserve watertightness"
    );
    assert!(noisy.has_uvs(), "fair_mesh must preserve UVs");
    assert!(
        (noisy.aabb().min.z - z_min_before).abs() < 1e-5,
        "pin_base must keep mesh grounded"
    );

    // 2. Clean subdivided CAD crate: C0 crease protection keeps 90° edges & bbox razor-sharp!
    let mut cad = generate_scan_fixture("crate", 3, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut cad, 1e-4);
    fix_normals(&mut cad);
    normalize(&mut cad, Some(1.0), true, true);
    let bb_before = cad.aabb();
    let cfr = fair_mesh(
        &mut cad,
        FairOptions {
            crease_deg: Some(60.0),
            ..Default::default()
        },
    );
    let bb_after = cad.aabb();
    assert!(
        cfr.panel_rms_after_deg < 0.05,
        "flat CAD crate should remain dead-flat, got {:.3}°",
        cfr.panel_rms_after_deg
    );
    assert!(
        (bb_after.size() - bb_before.size()).len() < 1e-6,
        "creased CAD box bounds must stay exact"
    );
    assert!(
        cfr.volume_rel_delta < 1e-5,
        "creased CAD box volume must stay exact, got {:.6}",
        cfr.volume_rel_delta
    );
}

#[test]
fn formtaste_tier0_audit_contact_graph_floating_parts_split_si_and_symmetry() {
    // 1. Clean touching 2-part assembly: 2 components -> 1 contact island, 0 floating parts, ~0 sym_err!
    let mut base = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut base, 1e-4);
    fix_normals(&mut base);
    normalize(&mut base, Some(1.0), true, true);

    let mut lid = base.clone();
    for v in &mut lid.verts {
        v.x *= 0.6;
        v.y *= 0.6;
        v.z = v.z * 0.2 + 1.0; // rests flush at z = 1.0
    }
    let mut asm = Mesh::new("touching_asm");
    for part in [&base, &lid] {
        let off = asm.verts.len();
        asm.verts.extend_from_slice(&part.verts);
        for &t in &part.tris {
            asm.tris.push([off + t[0], off + t[1], off + t[2]]);
        }
    }
    let ar_clean = audit_mesh(&asm, AuditOptions::default());
    assert_eq!(ar_clean.num_components, 2);
    assert_eq!(
        ar_clean.contact_islands, 1,
        "touching multi-part assembly must form 1 contact island"
    );
    assert_eq!(ar_clean.floating_parts, 0);
    assert_eq!(ar_clean.within_intersections, 0);
    assert!(
        ar_clean.panel_rms_deg < 0.1,
        "flat CAD assembly must have ~0° panel RMS, got {:.3}°",
        ar_clean.panel_rms_deg
    );
    assert!(
        ar_clean.sym_err < 0.005,
        "symmetric assembly must have ~0 sym_err, got {:.5}",
        ar_clean.sym_err
    );

    // 2. Add a 0.05%-volume micro-floater AND a macro detached pod (>3% vol) -> 3 islands, 1 micro + 1 macro!
    let mut with_floaters = asm.clone();
    let mut micro = generate_scan_fixture("crate", 1, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut micro, 1e-4);
    fix_normals(&mut micro);
    normalize(&mut micro, Some(0.08), true, true); // volume ~0.0005 vs ~1.07 total (<0.5%!)
    for v in &mut micro.verts {
        v.x += 1.2;
        v.z += 0.5;
    }
    let mut macro_pod = generate_scan_fixture("crate", 1, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut macro_pod, 1e-4);
    fix_normals(&mut macro_pod);
    normalize(&mut macro_pod, Some(0.45), true, true); // volume ~0.09 (>5%!)
    for v in &mut macro_pod.verts {
        v.x -= 1.4;
        v.y += 0.9;
        v.z += 0.3;
    }
    for part in [&micro, &macro_pod] {
        let off = with_floaters.verts.len();
        with_floaters.verts.extend_from_slice(&part.verts);
        for &t in &part.tris {
            with_floaters
                .tris
                .push([off + t[0], off + t[1], off + t[2]]);
        }
    }
    let ar_flt = audit_mesh(&with_floaters, AuditOptions::default());
    assert_eq!(ar_flt.num_components, 4);
    assert_eq!(ar_flt.contact_islands, 3);
    assert_eq!(ar_flt.floating_parts, 2);
    assert_eq!(ar_flt.macro_disconnected_count, 1);
    assert_eq!(ar_flt.micro_floating_count, 1);
    assert!(
        ar_flt.min_floating_gap > 0.2,
        "expected clear gap to main island, got {:.4}",
        ar_flt.min_floating_gap
    );
    assert!(
        ar_flt.sym_err > 0.02,
        "asymmetric floating pods should increase sym_err, got {:.4}",
        ar_flt.sym_err
    );

    // 3. Cross-component interpenetrating slab -> cross_intersections > 0, within_intersections == 0, 1 island!
    let mut cross_asm = base.clone();
    let mut slab = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut slab, 1e-4);
    fix_normals(&mut slab);
    normalize(&mut slab, Some(0.3), true, true);
    for v in &mut slab.verts {
        v.x *= 5.0; // pierces cleanly through `base`
        v.z += 0.35;
    }
    let off = cross_asm.verts.len();
    cross_asm.verts.extend_from_slice(&slab.verts);
    for &t in &slab.tris {
        cross_asm.tris.push([off + t[0], off + t[1], off + t[2]]);
    }
    let ar_cross = audit_mesh(&cross_asm, AuditOptions::default());
    assert_eq!(
        ar_cross.within_intersections, 0,
        "neither component self-intersects internally"
    );
    assert!(
        ar_cross.cross_intersections > 0,
        "piercing slab must trigger cross_intersections"
    );
    assert_eq!(
        ar_cross.contact_islands, 1,
        "interpenetrating parts link in contact graph"
    );

    // 4. Upgraded Warm Studio Clay PNG + Zebra Diagnostic PNG both decode with rich contrast!
    let asset = AssetState {
        mesh: asm,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: None,
        bake_report: None,
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: Some(Arc::new(ar_clean)),
        fair_report: None,
        stabilize_report: None,
    };
    let studio = export_studio_png(&asset, 320, 240);
    let zebra = export_zebra_png(&asset, 320, 240);
    let ds = decode_png(&studio).expect("studio PNG must decode");
    let dz = decode_png(&zebra).expect("zebra PNG must decode");
    assert_eq!((ds.width, ds.height), (320, 240));
    assert_eq!((dz.width, dz.height), (320, 240));
    let max_luma_z = dz
        .rgba
        .chunks_exact(4)
        .map(|p| p[0].max(p[1]).max(p[2]))
        .max()
        .unwrap_or(0);
    assert!(
        max_luma_z > 140,
        "zebra lens should produce bright contrast highlights, got max={max_luma_z}"
    );
}

