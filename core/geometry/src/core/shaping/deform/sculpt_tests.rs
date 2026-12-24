use super::*;
use crate::core::model::primitives::{make_box, make_sphere};

#[test]
fn affected_indices_match_brute_force() {
    let mesh = make_sphere(1.0, 128, 64, 1);
    assert!(mesh.verts.len() >= 4096, "verts={}", mesh.verts.len());
    for (center, radius) in [
        (Vec3::new(0.0, 1.0, 0.0), 0.1),
        (Vec3::new(0.0, 1.0, 0.0), 0.35),
        (Vec3::new(0.3, 0.4, 0.5), 0.75),
        (Vec3::new(0.0, 0.0, 0.0), 2.0),
        (Vec3::new(5.0, 5.0, 5.0), 0.5),
        (Vec3::new(0.0, -1.0, 0.0), 0.001),
    ] {
        let grid = sculpt_affected_indices(&mesh.verts, center, radius);
        let brute: Vec<usize> = (0..mesh.verts.len())
            .filter(|&i| (mesh.verts[i] - center).len() < radius)
            .collect();
        assert_eq!(grid, brute, "center={center:?} radius={radius}");
    }
}

#[test]
fn grab_result_identical_with_grid_lookup() {
    let base = make_sphere(1.0, 128, 64, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    let radius = 0.35;
    let dir = Vec3::new(0.0, 2.0, 0.0);
    let strength = 0.5;
    let out = deform_sculpt(
        &base,
        SculptMode::Grab,
        center,
        radius,
        strength,
        dir,
        0,
        1,
    )
    .unwrap();
    let dir_u = dir.normalized();
    let falloff = SculptFalloff::WendlandC2;
    let mut displaced = 0usize;
    for (i, v) in base.verts.iter().enumerate() {
        let d = (*v - center).len();
        let want = if d < radius {
            displaced += 1;
            *v + dir_u * (strength * falloff.evaluate(d, radius))
        } else {
            *v
        };
        assert!(
            (out.verts[i] - want).len() < 1e-12,
            "vert {i}: got {:?} want {want:?} (d={d})",
            out.verts[i]
        );
    }
    assert!(displaced > 50, "expected a real affected region, got {displaced}");
}

#[test]
fn trim_preserves_named_uv_layers_and_corner_normals() {
    let mut m = make_box(2.0, 2.0, 2.0, 1);
    let mut named: Vec<Vec<[f32; 2]>> = Vec::new();
    for (fi, f) in m.faces.iter_mut().enumerate() {
        f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
        f.corner_normals = (0..f.verts.len())
            .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
            .collect();
        named.push((0..f.verts.len()).map(|c| [100.0 + c as f32, fi as f32]).collect());
    }
    m.uv_layers.insert("UVMap".to_string(), named);
    m.pivot = Some(crate::mesh::Pivot::default());
    let out = trim_mesh_plane(&m, Vec3::ZERO, Vec3::Z, 10.0, 1);
    assert!(!out.faces.is_empty());
    assert!(out.pivot.is_some(), "trim dropped the mesh pivot");
    for f in &out.faces {
        assert_eq!(f.uvs.len(), f.verts.len());
        assert_eq!(
            f.corner_normals.len(),
            f.verts.len(),
            "corner_normals stale after trim"
        );
    }
    let layers = out
        .uv_layers
        .get("UVMap")
        .expect("named uv layer dropped by trim");
    assert_eq!(layers.len(), out.faces.len());
    for (layer, f) in layers.iter().zip(&out.faces) {
        assert_eq!(layer.len(), f.verts.len());
    }
}

#[test]
fn sculpt_subdivs_above_two_are_respected_not_silently_clamped() {
    let base = make_sphere(1.0, 12, 8, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    let dir = Vec3::new(0.0, 1.0, 0.0);
    let expected3 = crate::ops::subsurf_catmull_clark(&base, 3, 1);
    let out3 = deform_sculpt(
        &base,
        SculptMode::Grab,
        center,
        0.5,
        0.5,
        dir,
        3,
        1,
    )
    .unwrap();
    assert_eq!(out3.verts.len(), expected3.verts.len());
    assert_eq!(out3.faces.len(), expected3.faces.len());
    let expected4 = crate::ops::subsurf_catmull_clark(&base, 4, 1);
    let out4 = deform_sculpt_stroke(
        &base,
        SculptMode::Grab,
        &[center],
        0.5,
        0.5,
        dir,
        4,
        SculptParams::default(),
        1,
    )
    .unwrap();
    assert_eq!(out4.verts.len(), expected4.verts.len());
    assert_eq!(out4.faces.len(), expected4.faces.len());
}

#[test]
fn snake_hook_reaches_extended_radius() {
    let base = make_sphere(1.0, 128, 64, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    let radius = 0.2;
    let dir = Vec3::new(0.0, 2.0, 0.0);
    let strength = 0.4;
    let out = deform_sculpt(
        &base,
        SculptMode::SnakeHook,
        center,
        radius,
        strength,
        dir,
        0,
        1,
    )
    .unwrap();
    let eff = radius * 1.5;
    let dir_u = dir.normalized();
    let mut in_extended_only = 0usize;
    for (i, v) in base.verts.iter().enumerate() {
        let d = (*v - center).len();
        let want = if d < eff {
            if d >= radius {
                in_extended_only += 1;
            }
            let w = SculptFalloff::WendlandC2.evaluate(d, eff);
            *v + dir_u * (strength * w)
        } else {
            *v
        };
        assert!(
            (out.verts[i] - want).len() < 1e-12,
            "vert {i}: got {:?} want {want:?} (d={d})",
            out.verts[i]
        );
    }
    assert!(in_extended_only > 0, "extended-radius band must be exercised");
}

#[test]
fn cavity_automask_protects_valleys_and_invert_targets_them() {
    let mut mesh = PolyMesh::new();
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0];
    let zs = [1.0, 0.0, -1.0, 0.0, 1.0];
    let ys = [-1.0, 0.0, 1.0, 2.0];
    for &y in &ys {
        for (&x, &z) in xs.iter().zip(&zs) {
            mesh.add_vert(Vec3::new(x, y, z));
        }
    }
    for r in 0..ys.len() - 1 {
        for c in 0..xs.len() - 1 {
            let a = r * xs.len() + c;
            mesh.add_face(smallvec::smallvec![a, a + 1, a + xs.len() + 1, a + xs.len()], 1, None);
        }
    }
    let ridge_vi = 1 * xs.len() + 0;
    let _ = ridge_vi;
    let mut wmesh = PolyMesh::new();
    let wxs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let wzs = [-1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 1.0];
    for &y in &ys {
        for (&x, &z) in wxs.iter().zip(&wzs) {
            wmesh.add_vert(Vec3::new(x, y, z));
        }
    }
    for r in 0..ys.len() - 1 {
        for c in 0..wxs.len() - 1 {
            let a = r * wxs.len() + c;
            wmesh.add_face(smallvec::smallvec![a, a + 1, a + wxs.len() + 1, a + wxs.len()], 1, None);
        }
    }
    let ridge = 1 * wxs.len() + 2;
    let valley = 1 * wxs.len() + 4;
    let center = Vec3::new(3.0, 0.5, 0.0);
    let radius = 6.0;

    let out_protect = deform_sculpt_ex(
        &wmesh,
        SculptMode::Grab,
        center,
        radius,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            cavity_automask: 1.0,
            cavity_invert: false,
            ..Default::default()
        },
        2,
    )
    .unwrap();
    let ridge_disp = (out_protect.verts[ridge] - wmesh.verts[ridge]).z;
    let valley_disp = (out_protect.verts[valley] - wmesh.verts[valley]).z;
    assert!(
        ridge_disp > valley_disp + 0.5,
        "cavity_automask must protect valley: ridge={ridge_disp}, valley={valley_disp}"
    );

    let out_invert = deform_sculpt_ex(
        &wmesh,
        SculptMode::Grab,
        center,
        radius,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            cavity_automask: 1.0,
            cavity_invert: true,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    let inv_ridge = (out_invert.verts[ridge] - wmesh.verts[ridge]).z;
    let inv_valley = (out_invert.verts[valley] - wmesh.verts[valley]).z;
    assert!(
        inv_valley > inv_ridge + 0.5,
        "inverted cavity_automask must target valley: ridge={inv_ridge}, valley={inv_valley}"
    );
}

#[test]
fn pose_target_driven_ik_and_modes_deform_limb_cleanly() {
    let mut strip = PolyMesh::new();
    for ix in 0..=6 {
        let x = ix as f64 * 0.5;
        strip.add_vert(Vec3::new(x, -0.2, 0.0));
        strip.add_vert(Vec3::new(x, 0.2, 0.0));
    }
    for ix in 0..6 {
        let b = ix * 2;
        strip.add_face(smallvec::smallvec![b, b + 2, b + 3, b + 1], 1, None);
    }
    let target = Vec3::new(2.0, 0.0, 2.0);
    let posed = deform_sculpt_ex(
        &strip,
        SculptMode::Pose,
        Vec3::new(0.0, 0.0, 0.0),
        3.5,
        0.5,
        Vec3::X,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            pose_mode: SculptPoseMode::RotateTwist,
            pose_target: Some(target),
            ..Default::default()
        },
        2,
    )
    .unwrap();
    let tip_before = strip.verts[12];
    let tip_after = posed.verts[12];
    assert!(tip_after.z > 0.5, "IK pose must swing tip toward +Z target: {tip_after:?}");
    assert!(
        (tip_after - target).len() < (tip_before - target).len(),
        "IK pose must move tip closer to target: before={} after={}",
        (tip_before - target).len(),
        (tip_after - target).len()
    );
    let stretched = deform_sculpt_ex(
        &strip,
        SculptMode::Pose,
        Vec3::ZERO,
        3.5,
        0.8,
        Vec3::X,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            pose_mode: SculptPoseMode::SquashStretch,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    assert!(stretched.verts[12].x > strip.verts[12].x + 0.5, "stretch along limb");
    assert!(stretched.verts[12].y.abs() < strip.verts[12].y.abs(), "squash perpendicular to limb");
}

#[test]
fn sculpt_scene_project_vdm_and_multires_target_modes_work() {
    let sphere_tgt = make_sphere(1.0, 16, 12, 1);
    let mut grid = PolyMesh::new();
    for &y in &[-0.3, 0.0, 0.3] {
        for &x in &[-0.3, 0.0, 0.3] {
            grid.add_vert(Vec3::new(x, y, 2.0));
        }
    }
    for j in 0..2 {
        for i in 0..2 {
            let a = j * 3 + i;
            grid.add_face(smallvec::smallvec![a, a + 1, a + 4, a + 3], 1, None);
        }
    }
    let proj = deform_sculpt_ex(
        &grid,
        SculptMode::SceneProject,
        Vec3::new(0.0, 0.0, 2.0),
        1.0,
        1.0,
        Vec3::new(0.0, 0.0, -1.0),
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            project_target: Some(&sphere_tgt),
            ..Default::default()
        },
        1,
    )
    .unwrap();
    assert!((proj.verts[4].z - 1.0).abs() < 1e-4, "center must land on sphere pole z=1: {}", proj.verts[4].z);

    let vdisp = vec![Vec3::new(0.25, 0.0, 0.5); grid.verts.len()];
    let vdm = deform_sculpt_ex(
        &grid,
        SculptMode::DrawVectorDisplacement,
        Vec3::new(0.0, 0.0, 2.0),
        1.0,
        1.0,
        Vec3::X,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            vector_displacement: Some(&vdisp),
            ..Default::default()
        },
        2,
    )
    .unwrap();
    assert!((vdm.verts[4].x - 0.25).abs() < 1e-9 && (vdm.verts[4].z - 2.5).abs() < 1e-9);

    let erased = deform_sculpt_ex(
        &vdm,
        SculptMode::MultiresDisplacementEraser,
        Vec3::new(0.0, 0.0, 2.5),
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            base_positions: Some(&grid.verts),
            ..Default::default()
        },
        3,
    )
    .unwrap();
    assert!((erased.verts[4] - grid.verts[4]).len() < 1e-9);
}

#[test]
fn geo05_new_brush_modes_move_vertices_as_documented() {
    let sphere = make_sphere(1.0, 32, 16, 1);
    let pole = sphere
        .verts
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.z.partial_cmp(&b.z).unwrap())
        .map(|(i, _)| i)
        .unwrap();
    let apply = |mode: SculptMode,
                 center: Vec3,
                 radius: f64,
                 strength: f64,
                 dir: Vec3,
                 falloff: SculptFalloff|
     -> PolyMesh {
        deform_sculpt_ex(
            &sphere,
            mode,
            center,
            radius,
            strength,
            dir,
            0,
            SculptParams {
                falloff,
                ..Default::default()
            },
            3,
        )
        .unwrap()
    };
    let finite = |m: &PolyMesh| m.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite());

    let blurred = apply(SculptMode::Blur, Vec3::new(0.0, 0.0, 1.0), 0.6, 1.0, Vec3::Z, SculptFalloff::default());
    assert!(finite(&blurred) && blurred.verts[pole].z < sphere.verts[pole].z, "blur pole z {} vs {}", blurred.verts[pole].z, sphere.verts[pole].z);

    let blobbed = apply(SculptMode::Blob, Vec3::new(0.0, 0.0, 1.0), 0.6, 0.2, Vec3::Z, SculptFalloff::default());
    assert!(finite(&blobbed) && blobbed.verts[pole].z > sphere.verts[pole].z + 0.05, "blob pole z {}", blobbed.verts[pole].z);

    let planed = apply(SculptMode::Plane, Vec3::new(0.0, 0.0, 0.5), 0.8, 1.0, Vec3::Z, SculptFalloff::Constant);
    assert!(finite(&planed));
    assert!((planed.verts[pole].z - 0.5).abs() < 1e-9, "plane pole z {}", planed.verts[pole].z);

    let smeared = apply(SculptMode::Smear, Vec3::new(0.0, 0.0, 1.0), 0.6, 0.3, Vec3::X, SculptFalloff::default());
    assert!(finite(&smeared) && smeared.verts[pole].x > 0.01, "smear pole x {}", smeared.verts[pole].x);

    let scraped = apply(SculptMode::Scrape, Vec3::new(0.0, 0.0, 0.5), 0.8, 1.0, Vec3::Z, SculptFalloff::Constant);
    assert!(finite(&scraped));
    for (i, v) in sphere.verts.iter().enumerate() {
        if (*v - Vec3::new(0.0, 0.0, 0.5)).len() < 0.8 {
            if v.z > 0.5 {
                assert!(scraped.verts[i].z <= 0.5 + 1e-9, "scrape vert {i} z {}", scraped.verts[i].z);
            } else {
                assert!((scraped.verts[i] - *v).len() < 1e-12, "scrape must not move below-plane vert {i}");
            }
        }
    }

    let trimmed = apply(SculptMode::Trim, Vec3::new(0.0, 0.0, 0.3), 0.9, 1.0, Vec3::Z, SculptFalloff::default());
    assert!(finite(&trimmed));
    let inv = crate::invariants::MeshInvariants::compute(&trimmed);
    assert!(inv.watertight, "boolean Trim on closed sphere must stay watertight: {inv:?}");
    assert!(
        trimmed.signed_volume() < sphere.signed_volume() - 0.1,
        "trim must remove cap volume: {} -> {}",
        sphere.signed_volume(),
        trimmed.signed_volume()
    );
    for v in &trimmed.verts {
        if (*v - Vec3::new(0.0, 0.0, 0.3)).len() < 0.9 {
            assert!(v.z <= 0.3 + 1e-6, "trimmed vert beyond plane: {v:?}");
        }
    }

    let simplified = apply(SculptMode::Simplify, Vec3::new(0.0, 0.0, 1.0), 0.6, 1.0, Vec3::Z, SculptFalloff::default());
    assert!(finite(&simplified));
    assert!(
        simplified.verts.len() < sphere.verts.len() && simplified.faces.len() < sphere.faces.len(),
        "simplify must collapse topology: verts {} -> {}, faces {} -> {}",
        sphere.verts.len(),
        simplified.verts.len(),
        sphere.faces.len(),
        simplified.faces.len()
    );
}

#[test]
fn trim_with_mask_does_not_panic_on_topology_change() {
    let mut tet = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ] {
        tet.add_vert(v);
    }
    for f in [[0usize, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
        tet.add_face(f.iter().copied().collect::<Vec<usize>>(), 1, None);
    }
    let mask = [0.0f32; 4];
    let mut params = SculptParams::default();
    params.mask = Some(&mask);
    let out = deform_sculpt_ex(
        &tet,
        SculptMode::Trim,
        Vec3::new(0.25, 0.25, 0.25),
        10.0,
        1.0,
        Vec3::Z,
        0,
        params,
        1,
    )
    .expect("Trim with mask must not panic or error");
    assert!(!out.faces.is_empty(), "trim result must keep geometry");
}

#[test]
fn mask_brush_accumulates_additively_and_negative_erases_gradually() {
    let base = crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
    let center = Vec3::new(0.0, 0.0, 1.0);
    let dab = |mesh: &PolyMesh, strength: f64| {
        deform_sculpt_ex(
            mesh,
            SculptMode::Mask,
            center,
            10.0,
            strength,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                ..Default::default()
            },
            1,
        )
        .unwrap()
    };
    let top_mask = |mesh: &PolyMesh| -> f32 {
        let f = mesh
            .faces
            .iter()
            .find(|f| f.verts.iter().all(|&vi| mesh.verts[vi].z == 1.0))
            .expect("top face");
        assert!(
            f.colors.is_empty(),
            "D4: Mask must store weights in PolyMesh::sculpt_mask, not overwrite face colors"
        );
        assert_eq!(mesh.sculpt_mask.len(), mesh.verts.len());
        mesh.sculpt_mask[f.verts[0]]
    };
    let once = dab(&base, 0.5);
    assert!((top_mask(&once) - 0.5).abs() < 1e-6, "first dab: {}", top_mask(&once));
    let twice = dab(&once, 0.5);
    assert!(
        (top_mask(&twice) - 1.0).abs() < 1e-6,
        "second dab accumulates to 1 (was overwrite 0.5): {}",
        top_mask(&twice)
    );
    let erased = dab(&twice, -0.3);
    assert!(
        (top_mask(&erased) - 0.7).abs() < 1e-6,
        "negative erases gradually (was hard reset 0): {}",
        top_mask(&erased)
    );
}

#[test]
fn facesets_brush_paints_only_faces_within_radius_with_persistent_ids() {
    let base = crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
    let dab = |mesh: &PolyMesh, center: Vec3| {
        deform_sculpt_ex(
            mesh,
            SculptMode::FaceSets,
            center,
            0.5,
            1.0,
            Vec3::Z,
            0,
            SculptParams::default(),
            1,
        )
        .unwrap()
    };
    let top = dab(&base, Vec3::new(0.0, 0.0, 1.0));
    let top_idx = top
        .faces
        .iter()
        .position(|f| f.verts.iter().all(|&vi| top.verts[vi].z == 1.0))
        .expect("top face");
    assert_eq!(top.faces[top_idx].face_set, 1, "first brush dab assigns id 1");
    assert!(
        top.faces
            .iter()
            .enumerate()
            .all(|(fi, f)| fi == top_idx || f.face_set == 0),
        "only faces within radius are painted"
    );
    let ids = crate::core::shaping::deform::face_set_ids(&top);
    assert_eq!(ids[top_idx], 1);
    let others: Vec<u32> = ids
        .iter()
        .enumerate()
        .filter(|(fi, _)| *fi != top_idx)
        .map(|(_, &id)| id)
        .collect();
    assert!(
        others.iter().all(|&id| id == others[0]) && others[0] != 1,
        "unpainted faces keep one derived set distinct from painted: {ids:?}"
    );
    let cloned = top.clone();
    assert_eq!(crate::core::shaping::deform::face_set_ids(&cloned), ids);
    let side = dab(&top, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(side.faces[top_idx].face_set, 1, "first set id persists");
    assert!(
        side.faces.iter().any(|f| f.face_set == 2),
        "second dab assigns id 2"
    );
}

#[test]
fn smooth_strength_scales_displacement() {
    let mut grid = PolyMesh::new();
    let n = 9usize;
    for iy in 0..n {
        for ix in 0..n {
            let z = if ix == 4 && iy == 4 { 0.4 } else { 0.0 };
            grid.add_vert(Vec3::new((ix as f64 - 4.0) * 0.25, (iy as f64 - 4.0) * 0.25, z));
        }
    }
    for iy in 0..n - 1 {
        for ix in 0..n - 1 {
            let a = iy * n + ix;
            grid.add_face(
                [a, a + 1, a + n + 1, a + n].iter().copied().collect::<Vec<usize>>(),
                1,
                None,
            );
        }
    }
    let center_idx = 4 * n + 4;
    let disp = |strength: f64| {
        let out = deform_sculpt_ex(
            &grid,
            SculptMode::Smooth,
            Vec3::new(0.0, 0.0, 0.4),
            1.0,
            strength,
            Vec3::Z,
            0,
            SculptParams::default(),
            1,
        )
        .expect("smooth dab");
        (0.4 - out.verts[center_idx].z).abs()
    };
    let d_small = disp(0.01);
    let d_full = disp(1.0);
    assert!(d_full > 0.0, "full-strength smooth must move the bump");
    assert!(
        d_small < 0.25 * d_full,
        "D3: strength ignored (disp 0.01={d_small:.5} vs 1.0={d_full:.5})"
    );
    let neg = deform_sculpt_ex(
        &grid,
        SculptMode::Smooth,
        Vec3::new(0.0, 0.0, 0.4),
        1.0,
        -1.0,
        Vec3::Z,
        0,
        SculptParams::default(),
        1,
    )
    .expect("negative smooth");
    assert!(
        neg.verts[center_idx].z >= 0.4 - 1e-9,
        "D3: negative smooth must not flatten the bump, z={}",
        neg.verts[center_idx].z
    );
}

#[test]
fn trim_stroke_with_mask_does_not_error_on_later_dabs() {
    let mut tet = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ] {
        tet.add_vert(v);
    }
    for f in [[0usize, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
        tet.add_face(f.iter().copied().collect::<Vec<usize>>(), 1, None);
    }
    let mask = [0.0f32; 4];
    let mut params = SculptParams::default();
    params.mask = Some(&mask);
    let out = deform_sculpt_stroke(
        &tet,
        SculptMode::Trim,
        &[Vec3::new(0.25, 0.25, 0.25), Vec3::new(0.3, 0.3, 0.3)],
        10.0,
        1.0,
        Vec3::Z,
        0,
        params,
        1,
    )
    .expect("Trim stroke with stale mask after dab 1 must not error");
    assert!(!out.faces.is_empty());
}

#[test]
fn trim_clips_large_face_crossing_near_brush() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(-1.0, -1.0, -1.0),
        Vec3::new(1.0, -1.0, 1.0),
        Vec3::new(30.0, 0.0, 1.0),
        Vec3::new(-1.0, 1.0, -1.0),
    ] {
        m.add_vert(v);
    }
    m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let out = deform_sculpt_ex(
        &m,
        SculptMode::Trim,
        Vec3::ZERO,
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams::default(),
        1,
    )
    .expect("trim large face");
    for v in &out.verts {
        if v.len() < 2.5 {
            assert!(v.z <= 1e-9, "BD-N8: vert beyond trim plane inside brush: {v:?}");
        }
    }
}

#[test]
fn simplify_with_mask_does_not_panic_on_topology_change() {
    let sphere = make_sphere(1.0, 24, 16, 1);
    let mask = vec![0.0f32; sphere.verts.len()];
    let mut params = SculptParams::default();
    params.mask = Some(&mask);
    let out = deform_sculpt_ex(
        &sphere,
        SculptMode::Simplify,
        Vec3::new(0.0, 0.0, 1.0),
        0.6,
        1.0,
        Vec3::Z,
        0,
        params,
        1,
    )
    .expect("Simplify with mask must not panic or error");
    assert!(out.verts.len() <= sphere.verts.len());
}

#[test]
fn crease_pinch_factor_parameterized_with_blender_default() {
    let mut mesh = PolyMesh::new();
    for y in 0..3 {
        for x in 0..3 {
            mesh.add_vert(Vec3::new(x as f64, y as f64, 0.0));
        }
    }
    for r in 0..2 {
        for c in 0..2 {
            let a = r * 3 + c;
            mesh.add_face(smallvec::smallvec![a, a + 1, a + 4, a + 3], 1, None);
        }
    }
    let run = |pf: f64| {
        deform_sculpt_ex(
            &mesh,
            SculptMode::Crease,
            Vec3::new(1.0, 1.0, 0.0),
            10.0,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                crease_pinch_factor: pf,
                ..Default::default()
            },
            1,
        )
    };
    let default = run(0.0).unwrap();
    assert!(
        (default.verts[3].x - 0.425).abs() < 1e-9
            && (default.verts[3].y - 1.0).abs() < 1e-12
            && (default.verts[3].z + 1.0).abs() < 1e-9,
        "sentinel 0 must select Blender default 0.5: {:?}",
        default.verts[3]
    );
    let explicit = run(0.5).unwrap();
    assert!((explicit.verts[3].x - default.verts[3].x).abs() < 1e-12);
    let quarter = run(0.25).unwrap();
    assert!(
        (quarter.verts[3].x - 0.2125).abs() < 1e-9,
        "factor 0.25 must quarter-pinches: {:?}",
        quarter.verts[3]
    );
    assert!(run(f64::NAN).is_err());
    assert!(run(1.5).is_err());
    assert!(run(-0.5).is_err());
}

#[test]
fn batch_g7_paint_trim_cloth_mask_winding_and_strict_validation() {
    let box_m = make_box(2.0, 2.0, 2.0, 1);
    let masked = deform_sculpt_ex(
        &box_m,
        SculptMode::Mask,
        Vec3::new(0.0, 0.0, 1.0),
        10.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            ..Default::default()
        },
        1,
    )
    .unwrap();
    let grabbed = deform_sculpt(
        &masked,
        SculptMode::Grab,
        Vec3::new(0.0, 0.0, 1.0),
        10.0,
        0.5,
        Vec3::Z,
        0,
        2,
    )
    .unwrap();
    for (a, b) in box_m.verts.iter().zip(&grabbed.verts) {
        assert!((*a - *b).len() < 1e-12, "full sculpt_mask must freeze Grab");
    }

    let trimmed_union = deform_sculpt_ex(
        &box_m,
        SculptMode::Trim,
        Vec3::new(0.0, 0.0, 1.0),
        0.5,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            trim_mode: SculptTrimMode::Union,
            trim_depth: 0.5,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    let inv_u = crate::invariants::MeshInvariants::compute(&trimmed_union);
    assert!(inv_u.watertight && trimmed_union.signed_volume() > box_m.signed_volume());
    let trimmed_join = deform_sculpt_ex(
        &box_m,
        SculptMode::Trim,
        Vec3::new(0.0, 0.0, 1.0),
        0.5,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            trim_mode: SculptTrimMode::Join,
            trim_depth: 0.5,
            ..Default::default()
        },
        4,
    )
    .unwrap();
    assert!(trimmed_join.faces.len() > box_m.faces.len());

    let painted = deform_sculpt_ex(
        &box_m,
        SculptMode::Paint,
        Vec3::new(1.0, 1.0, 1.0),
        0.5,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            brush_color: Some([0.0, 0.25, 0.5, 1.0]),
            ..Default::default()
        },
        5,
    )
    .unwrap();
    assert_eq!(painted.verts, box_m.verts);
    assert!(painted.faces.iter().any(|f| f.colors.iter().any(|c| c[0] < 0.1 && (c[2] - 0.5).abs() < 1e-5)));
    let blurred = deform_sculpt_ex(
        &painted,
        SculptMode::Blur,
        Vec3::ZERO,
        5.0,
        0.8,
        Vec3::Z,
        0,
        SculptParams {
            color_domain: true,
            falloff: SculptFalloff::Constant,
            ..Default::default()
        },
        6,
    )
    .unwrap();
    assert_eq!(blurred.verts, box_m.verts);
    let smeared = deform_sculpt_ex(
        &painted,
        SculptMode::Smear,
        Vec3::ZERO,
        5.0,
        0.8,
        Vec3::X,
        0,
        SculptParams {
            color_domain: true,
            falloff: SculptFalloff::Constant,
            ..Default::default()
        },
        7,
    )
    .unwrap();
    assert_eq!(smeared.verts, box_m.verts);

    let sphere = make_sphere(1.0, 20, 10, 1);
    for deform in [
        SculptClothDeform::Drag,
        SculptClothDeform::Push,
        SculptClothDeform::PinchPoint,
        SculptClothDeform::PinchPerpendicular,
        SculptClothDeform::Inflate,
        SculptClothDeform::Grab,
        SculptClothDeform::Expand,
        SculptClothDeform::SnakeHook,
    ] {
        let out = deform_sculpt_ex(
            &sphere,
            SculptMode::Cloth,
            Vec3::new(0.0, 0.0, 1.0),
            0.7,
            0.2,
            Vec3::X,
            0,
            SculptParams {
                cloth_deform: deform,
                cloth_pin_boundary: true,
                ..Default::default()
            },
            8,
        )
        .unwrap();
        assert_eq!(out.verts.len(), sphere.verts.len());
    }

    let mut inverted = make_box(1.0, 1.0, 1.0, 1);
    for f in &mut inverted.faces {
        f.verts.reverse();
    }
    assert!(inverted.signed_volume() < 0.0);
    let sculpted_inv = deform_sculpt(&inverted, SculptMode::Grab, Vec3::new(0.5, 0.5, 0.5), 0.6, 0.05, Vec3::Z, 0, 9).unwrap();
    assert!(sculpted_inv.signed_volume() < 0.0, "D13: sculpt must not blindly flip winding");

    assert!(deform_sculpt(&sphere, SculptMode::DrawVectorDisplacement, Vec3::Z, 0.5, 0.2, Vec3::X, 0, 10).is_err());
    assert!(deform_sculpt(&sphere, SculptMode::MultiresDisplacementEraser, Vec3::Z, 0.5, 0.2, Vec3::X, 0, 11).is_err());
    assert!(deform_sculpt(&sphere, SculptMode::MultiresDisplacementSmear, Vec3::Z, 0.5, 0.2, Vec3::X, 0, 12).is_err());
    assert!(deform_sculpt(&sphere, SculptMode::SceneProject, Vec3::Z, 0.5, 0.2, Vec3::Z, 0, 13).is_err());
}

#[test]
fn batch_g8_falloffs_plane_automasks_brush_system_pose_and_basis() {
    let sphere = make_sphere(1.0, 24, 12, 1);

    for f in [
        SculptFalloff::Smooth,
        SculptFalloff::Smoother,
        SculptFalloff::Root,
        SculptFalloff::Sharp,
        SculptFalloff::Pow4,
        SculptFalloff::InvSquare,
        SculptFalloff::Custom,
    ] {
        let v0 = f.evaluate(0.0, 1.0);
        let vmid = f.evaluate(0.5, 1.0);
        let v1 = f.evaluate(1.0, 1.0);
        assert!((v0 - 1.0).abs() < 1e-12 && vmid > 0.0 && vmid < 1.0 && v1.abs() < 1e-9, "{f:?}");
    }
    let draw_const = deform_sculpt_ex(
        &sphere,
        SculptMode::Draw,
        Vec3::new(0.0, 0.0, 1.0),
        0.8,
        0.2,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            ..Default::default()
        },
        1,
    )
    .unwrap();
    let draw_pow4 = deform_sculpt_ex(
        &sphere,
        SculptMode::Draw,
        Vec3::new(0.0, 0.0, 1.0),
        0.8,
        0.2,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Pow4,
            ..Default::default()
        },
        1,
    )
    .unwrap();
    assert_ne!(draw_const.verts, draw_pow4.verts, "D14: Draw must honor SculptParams.falloff");

    let plane_res = deform_sculpt_ex(
        &sphere,
        SculptMode::Plane,
        Vec3::ZERO,
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            plane_height: 0.4,
            plane_depth: 0.4,
            ..Default::default()
        },
        2,
    )
    .unwrap();
    for (orig, now) in sphere.verts.iter().zip(&plane_res.verts) {
        if orig.z > 0.41 {
            assert!((*orig - *now).len() < 1e-12, "D15: vert above plane_height untouched");
        }
    }

    let mut sheet = PolyMesh::new();
    for y in 0..3 {
        for x in 0..3 {
            sheet.add_vert(Vec3::new(x as f64 - 1.0, y as f64 - 1.0, 0.0));
        }
    }
    for y in 0..2 {
        for x in 0..2 {
            let a = y * 3 + x;
            let fs = if x == 0 { 1 } else { 2 };
            let mut f = crate::mesh::Face::new(smallvec::smallvec![a, a + 1, a + 4, a + 3], 1, 1);
            f.face_set = fs;
            sheet.faces.push(f);
        }
    }
    let bm = deform_sculpt_ex(
        &sheet,
        SculptMode::Grab,
        Vec3::ZERO,
        3.0,
        0.5,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            automask_flags: SculptAutomaskFlags {
                boundary_edges: true,
                ..Default::default()
            },
            ..Default::default()
        },
        3,
    )
    .unwrap();
    assert!((bm.verts[0].z).abs() < 1e-12, "D16: boundary vert protected");
    assert!(bm.verts[4].z > 0.4, "D16: interior vert moved");

    let sym = deform_sculpt_ex(
        &sphere,
        SculptMode::Grab,
        Vec3::new(0.8, 0.0, 0.6),
        0.5,
        0.2,
        Vec3::Z,
        0,
        SculptParams {
            symmetry: [true, false, false],
            ..Default::default()
        },
        4,
    )
    .unwrap();
    assert!(
        sym.verts
            .iter()
            .zip(&sphere.verts)
            .any(|(a, b)| b.x < -0.5 && (a.z - b.z).abs() > 1e-3),
        "D17: X-symmetry must displace -X hemisphere"
    );

    let inv_dir = deform_sculpt_ex(
        &sphere,
        SculptMode::Inflate,
        Vec3::new(0.0, 0.0, 1.0),
        0.6,
        0.2,
        Vec3::Z,
        0,
        SculptParams {
            direction: -1.0,
            ..Default::default()
        },
        5,
    )
    .unwrap();
    assert!(
        inv_dir.signed_volume() < sphere.signed_volume(),
        "D17: negative direction must invert Inflate"
    );

    let posed = deform_sculpt_ex(
        &sheet,
        SculptMode::Pose,
        Vec3::new(-1.0, 0.0, 0.0),
        3.0,
        0.4,
        Vec3::X,
        0,
        SculptParams {
            pose_origin: SculptPoseOrigin::FaceSetsFk,
            ..Default::default()
        },
        6,
    )
    .unwrap();
    assert!(posed.verts.iter().all(|v| v.is_finite()));

    let box_x = make_box(2.0, 2.0, 2.0, 1);
    let scraped_x = deform_sculpt(
        &box_x,
        SculptMode::MultiplaneScrape,
        Vec3::new(1.0, 0.0, 0.0),
        1.5,
        0.5,
        Vec3::X,
        0,
        7,
    )
    .unwrap();
    assert!(scraped_x.verts.iter().all(|v| v.is_finite()));

    let g1 = deform_sculpt(&sphere, SculptMode::Grab, Vec3::Z, 0.8, 0.25, Vec3::Z, 0, 8).unwrap();
    let g5 = deform_sculpt(&sphere, SculptMode::Grab, Vec3::Z, 0.8, 0.25, Vec3::new(0.0, 0.0, 5.0), 0, 8).unwrap();
    for (a, b) in g1.verts.iter().zip(&g5.verts) {
        assert!((*a - *b).len() < 1e-12, "D26: Grab dir magnitude must normalize");
    }

    let mut paint_mesh = make_box(2.0, 2.0, 2.0, 1);
    paint_mesh.color_layers.insert(
        "Col".into(),
        paint_mesh
            .faces
            .iter()
            .map(|f| vec![[0.0, 0.0, 0.0, 1.0]; f.verts.len()])
            .collect(),
    );
    paint_mesh.active_color_layer = Some("Col".into());
    let painted = deform_sculpt_ex(
        &paint_mesh,
        SculptMode::Paint,
        Vec3::new(0.0, 0.0, 1.0),
        2.0,
        0.5,
        Vec3::Z,
        0,
        SculptParams {
            direction: -1.0,
            hardness: 0.75,
            brush_color: Some([1.0, 0.0, 0.0, 1.0]),
            ..Default::default()
        },
        9,
    )
    .unwrap();
    assert_eq!(
        painted.faces[0].colors[0],
        painted.color_layers.get("Col").unwrap()[0][0],
        "Sculpt Paint must sync active color_layer"
    );
    let flat_neg = deform_sculpt_ex(
        &sphere,
        SculptMode::Flatten,
        Vec3::new(0.0, 0.0, 1.0),
        0.7,
        0.4,
        Vec3::Z,
        0,
        SculptParams {
            direction: -1.0,
            hardness: 0.5,
            ..Default::default()
        },
        10,
    )
    .unwrap();
    assert!(
        flat_neg.verts.iter().zip(&sphere.verts).any(|(a, b)| (*a - *b).len() > 1e-4),
        "Flatten with negative direction must move vertices rather than clamping to 0"
    );
    let sm_hard = deform_sculpt_ex(
        &sphere,
        SculptMode::Smooth,
        Vec3::new(0.0, 0.0, 1.0),
        0.7,
        0.5,
        Vec3::Z,
        0,
        SculptParams {
            direction: -1.0,
            hardness: 0.8,
            ..Default::default()
        },
        11,
    )
    .unwrap();
    assert!(
        sm_hard.verts.iter().zip(&sphere.verts).any(|(a, b)| (*a - *b).len() > 1e-4),
        "Smooth with negative direction must apply rather than NO-OP"
    );
}
