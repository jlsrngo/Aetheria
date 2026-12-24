
use super::super::*;
use crate::core::primitives::make_box;
use crate::core::verify::mesh_deterministic_hash;

#[test]
fn modifier_stack_evaluates_non_destructively_and_preserves_base_mesh() {
    let base = make_box(0.4, 0.4, 0.8, 1);
    let base_hash = mesh_deterministic_hash(&base);
    let mut stack = ModifierStack::new();
    stack.push(
        "bevel1",
        ModifierKind::Bevel {
            width: 0.02,
            segments: 1,
            selector: "all".into(),
            super_r: 2.0,
            miter_outer: crate::core::ops::BevelMiter::Sharp,
            miter_inner: crate::core::ops::BevelMiter::Sharp,
            clamp_overlap: true,
            vertex_only: false,
            amount_type: "offset".into(),
            harden_normals: false,
            loop_slide: false,
            material: -1, mark_sharp: false, mark_seam: false, spread: 0.0,
        },
    );
    stack.push(
        "subsurf1",
        ModifierKind::Subsurf {
            levels: 1,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: None,
            adaptive: false,
            subdivision_type: Default::default(),
            use_limit_surface: true,
            use_creases: true,
            boundary_smooth: Default::default(),
            uv_smooth: Default::default(),
            quality: 3,
            vertex_creases: Vec::new(),
            dicing_rate: 1.0,
        },
    );

    let out = stack.evaluate(&base, 100).expect("modifier stack eval");
    assert!(out.faces.len() > base.faces.len());
    assert_eq!(mesh_deterministic_hash(&base), base_hash);

    assert!(stack.set_enabled("subsurf1", false));
    let bevel_only = stack.evaluate(&base, 100).expect("bevel only eval");
    assert!(bevel_only.faces.len() < out.faces.len());
    assert!(bevel_only.faces.len() > base.faces.len());
}

#[test]
fn array_curve_symmetrize_modifiers_garment_and_new_sculpt_brushes_work() {
    use crate::core::deform::{deform_sculpt, screw_profile, SculptMode};
    use crate::core::invariants::MeshInvariants;
    use crate::core::primitives::make_garment_panel;

    let base = make_box(0.3, 0.3, 0.6, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "arr",
        ModifierKind::Array {
            count: 2,
            step: [0.5, 0.0, 0.0],
            union_all: false,
            fit_length: None,
            curve_points: Vec::new(),
            curve_closed: false,
            relative_scale: None,
        },
    );
    stack.push(
        "sym",
        ModifierKind::Symmetrize {
            axis: MirrorAxis::X,
            positive_to_negative: true,
        },
    );
    stack.push(
        "curve",
        ModifierKind::Curve {
            path: vec![[0.0, 0.0, 0.0], [0.0, 0.1, 0.5], [0.2, 0.15, 1.0]],
            axis: 'z',
            axis_negative: false,
            radii: Vec::new(),
            tilts_deg: Vec::new(),
            stretch: true,
        },
    );
    let out = stack.evaluate(&base, 200).expect("extended stack eval");
    assert!(out.faces.len() >= base.faces.len());

    let clay = deform_sculpt(
        &base,
        SculptMode::ClayStrips,
        Vec3::new(0.0, 0.0, 0.3),
        0.35,
        0.04,
        Vec3::ZERO,
        0,
        10,
    )
    .unwrap();
    let layer = deform_sculpt(
        &base,
        SculptMode::Layer,
        Vec3::new(0.0, 0.0, 0.3),
        0.35,
        0.03,
        Vec3::ZERO,
        0,
        11,
    )
    .unwrap();
    let fold = deform_sculpt(
        &base,
        SculptMode::ClothFold,
        Vec3::new(0.0, 0.0, 0.3),
        0.35,
        0.02,
        Vec3::Z,
        0,
        12,
    )
    .unwrap();
    let scrape = deform_sculpt(
        &base,
        SculptMode::MultiplaneScrape,
        Vec3::new(0.0, 0.0, 0.3),
        0.35,
        0.5,
        Vec3::X,
        0,
        13,
    )
    .unwrap();
    assert_eq!(clay.verts.len(), base.verts.len());
    assert_eq!(layer.verts.len(), base.verts.len());
    assert_eq!(fold.verts.len(), base.verts.len());
    assert_eq!(scrape.verts.len(), base.verts.len());

    let garment = make_garment_panel(0.8, 0.6, 0.015, 0.04, 4, 0.02, 50).expect("garment panel");
    let g_inv = MeshInvariants::compute(&garment);
    assert!(
        g_inv.watertight && g_inv.non_manifold_edges == 0,
        "garment panel must be watertight: {:?}",
        g_inv
    );

    let helix = screw_profile(
        &[(0.2, 0.0), (0.3, 0.0), (0.3, 0.08), (0.2, 0.08)],
        16,
        1.0,
        0.3,
        60,
    )
    .expect("screw profile");
    let h_inv = MeshInvariants::compute(&helix);
    assert!(h_inv.faces > 20 && h_inv.verts > 20);
}

#[test]
fn extended_modifiers_screw_cast_smooth_triangulate_wave_hook_displace_edgesplit() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);

    let mut stack = ModifierStack::new();
    stack.push(
        "screw",
        ModifierKind::Screw {
            axis: 'z',
            angle_deg: 360.0,
            steps: 8,
            screw_offset: 2.0,
            merge_vertices: false,
        },
    );
    let screwed = stack.evaluate(&base, 10).unwrap();
    assert!(screwed.verts.len() > base.verts.len() * 4);
    let z_span = screwed
        .verts
        .iter()
        .map(|v| v.z)
        .fold(f64::NEG_INFINITY, f64::max)
        - screwed
            .verts
            .iter()
            .map(|v| v.z)
            .fold(f64::INFINITY, f64::min);
    assert!(
        z_span > 3.5,
        "screw advance should extend Z span to ~4, got {z_span}"
    );

    let mut cast_stack = ModifierStack::new();
    cast_stack.push(
        "cast",
        ModifierKind::Cast {
            factor: 1.0,
            radius: 5.0,
            use_x: true,
            use_y: true,
            use_z: true,
        },
    );
    let cast = cast_stack.evaluate(&base, 10).unwrap();
    for v in &cast.verts {
        assert!(
            (v.len() - 5.0).abs() < 1e-6,
            "cast vertex radius {}",
            v.len()
        );
    }

    let mut spiked = base.clone();
    spiked.verts[0].z += 1.0;
    let mut smooth_stack = ModifierStack::new();
    smooth_stack.push(
        "smooth",
        ModifierKind::Smooth {
            factor: 1.0,
            iterations: 3,
        },
    );
    let smoothed = smooth_stack.evaluate(&spiked, 10).unwrap();
    assert!(smoothed.verts[0].z < spiked.verts[0].z);
    let mut corr_stack = ModifierStack::new();
    corr_stack.push(
        "corr",
        ModifierKind::CorrectiveSmooth {
            factor: 0.25,
            iterations: 3,
            scale: 1.0,
            length_weighted: false,
            rest: None,
        },
    );
    let corrected = corr_stack.evaluate(&spiked, 10).unwrap();
    assert!(
        corrected.verts[0].z > smoothed.verts[0].z,
        "corrective keeps more original shape"
    );

    let mut tri_stack = ModifierStack::new();
    tri_stack.push("tri", ModifierKind::Triangulate);
    let tris = tri_stack.evaluate(&base, 10).unwrap();
    assert!(tris.faces.iter().all(|f| f.verts.len() == 3));
    assert!(tris.faces.len() > base.faces.len());

    let mut wave_stack = ModifierStack::new();
    wave_stack.push(
        "wave",
        ModifierKind::Wave {
            height: 0.5,
            width: 2.0,
            speed: 0.0,
            time_offset: 0.0,
            center: [0.0, 0.0],
        },
    );
    let waved = wave_stack.evaluate(&base, 10).unwrap();
    assert!(waved
        .verts
        .iter()
        .zip(base.verts.iter())
        .any(|(a, b)| (a.z - b.z).abs() > 1e-3));

    let mut hook_stack = ModifierStack::new();
    hook_stack.push(
        "hook",
        ModifierKind::Hook {
            center: [0.0, 0.0, 1.0],
            falloff_radius: 3.0,
            translation: [0.5, 0.0, 0.0],
            falloff: HookFalloff::Cosine,
            matrix: None,
            vgroup: None,
        },
    );
    let hooked = hook_stack.evaluate(&base, 10).unwrap();
    assert!(hooked
        .verts
        .iter()
        .zip(base.verts.iter())
        .all(|(a, b)| a.x >= b.x - 1e-9));
    assert!(hooked
        .verts
        .iter()
        .zip(base.verts.iter())
        .any(|(a, b)| a.x > b.x + 0.05));

    let mut disp_stack = ModifierStack::new();
    disp_stack.push(
        "disp",
        ModifierKind::Displace {
            strength: 0.4,
            mid_level: 0.5,
            direction: "normal".into(),
        },
    );
    let displaced = disp_stack.evaluate(&base, 10).unwrap();
    assert!(displaced
        .verts
        .iter()
        .zip(base.verts.iter())
        .any(|(a, b)| (a.x - b.x).abs() > 1e-3
            || (a.y - b.y).abs() > 1e-3
            || (a.z - b.z).abs() > 1e-3));

    let mut split_stack = ModifierStack::new();
    split_stack.push(
        "split",
        ModifierKind::EdgeSplit {
            split_angle_deg: 10.0,
        },
    );
    let split = split_stack.evaluate(&base, 10).unwrap();
    assert!(
        split.verts.len() > base.verts.len(),
        "sharp box edges must split verts: {} vs {}",
        split.verts.len(),
        base.verts.len()
    );
    let mut nosplit_stack = ModifierStack::new();
    nosplit_stack.push(
        "nosplit",
        ModifierKind::EdgeSplit {
            split_angle_deg: 120.0,
        },
    );
    let nosplit = nosplit_stack.evaluate(&base, 10).unwrap();
    assert!(
        split.verts.len() > nosplit.verts.len(),
        "sharp split {} vs welded {}",
        split.verts.len(),
        nosplit.verts.len()
    );
}

#[test]
fn weighted_normal_mode_and_weight_change_corner_normals() {
    use crate::mesh::WeightedNormalMode;
    let mut mesh = crate::PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ] {
        mesh.add_vert(v);
    }
    mesh.add_face(smallvec::smallvec![0, 1, 2], 1, None);
    mesh.add_face(smallvec::smallvec![0, 3, 1], 1, None);
    let run = |mode: WeightedNormalMode, weight: f64| -> Vec3 {
        let mut stack = ModifierStack::new();
        stack.push(
            "wn",
            ModifierKind::WeightedNormal {
                weight,
                mode,
                thresh: 0.01,
                keep_sharp: false,
                vgroup: None,
                invert_vertex_group: false,
            },
        );
        let edited = stack
            .evaluate_evaluated(EvaluatedMesh::from_mesh(mesh.clone()), 10)
            .unwrap();
        edited.corner_custom_normals.expect("weighted normals stored")[0]
    };
    let face1 = run(WeightedNormalMode::Face, 1.0);
    let angle1 = run(WeightedNormalMode::Angle, 1.0);
    let face10 = run(WeightedNormalMode::Face, 10.0);
    assert!(
        face1.z > angle1.z + 0.1,
        "E17: FACE mode must be more area-dominant than ANGLE (face={face1:?} angle={angle1:?})"
    );
    assert!(
        face10.z > face1.z,
        "E17: weight=10 must downweight the small face further (w1={face1:?} w10={face10:?})"
    );
}

#[test]
fn subsurf_preserves_uvs_and_layers() {
    use crate::core::model::primitives::make_box;
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    let pat = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    for f in &mut base.faces {
        f.uvs = (0..f.verts.len()).map(|i| pat[i % 4]).collect();
    }
    base.uv_layers.insert(
        "L0".to_string(),
        base.faces.iter().map(|f| (0..f.verts.len()).map(|i| pat[i % 4]).collect()).collect(),
    );
    let mut stack = ModifierStack::new();
    stack.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 1,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: None,
            adaptive: false,
            subdivision_type: Default::default(),
            use_limit_surface: true,
            use_creases: true,
            boundary_smooth: Default::default(),
            uv_smooth: Default::default(),
            quality: 3,
            vertex_creases: Vec::new(),
            dicing_rate: 1.0,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert!(
        out.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
        "C7: subsurf must preserve per-corner UVs on every output face"
    );
    let layer = out.uv_layers.get("L0").expect("C7: named uv layer must survive subsurf");
    assert_eq!(layer.len(), out.faces.len(), "C7: uv layer must align with output faces");
    assert!(layer.iter().all(|uvs| uvs.len() == 4));
    assert!(out
        .faces
        .iter()
        .flat_map(|f| f.uvs.iter())
        .any(|uv| (uv[0] - 0.5).abs() < 1e-6 && (uv[1] - 0.5).abs() < 1e-6));
}

#[test]
fn subsurf_invalid_faces_do_not_panic() {
    use crate::core::model::primitives::make_box;
    let mut m = make_box(2.0, 2.0, 2.0, 1);
    let bogus = m.verts.len() + 5;
    m.faces.push(crate::mesh::Face::new(
        smallvec::smallvec![0, 1, bogus],
        1,
        1,
    ));
    let out = crate::core::ops::subsurf_catmull_clark(&m, 1, 1);
    assert_eq!(out.faces.len(), 24, "invalid face dropped, box subdivides cleanly");
}

#[test]
fn subsurf_digon_face_not_emitted_degenerate() {
    use crate::core::model::primitives::make_box;
    let mut m = make_box(2.0, 2.0, 2.0, 1);
    m.faces.push(crate::mesh::Face::new(smallvec::smallvec![0, 1], 1, 1));
    let out = crate::core::ops::subsurf_catmull_clark(&m, 1, 1);
    assert_eq!(out.faces.len(), 24);
    assert!(
        out.faces.iter().all(|f| {
            let mut s = std::collections::BTreeSet::new();
            f.verts.iter().all(|v| s.insert(*v))
        }),
        "no emitted face may repeat a vertex"
    );
}

#[test]
fn subsurf_preserves_colors_corner_normals_and_vertex_layers() {
    use crate::core::mesh::SkinVertex;
    use crate::core::model::primitives::make_box;
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    for (fi, f) in base.faces.iter_mut().enumerate() {
        f.colors = (0..f.verts.len()).map(|c| [c as f32, fi as f32, 0.25, 1.0]).collect();
        f.corner_normals = (0..f.verts.len())
            .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
            .collect();
    }
    base.vertex_normals = base
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
        .collect();
    base.skin_vertices = base
        .verts
        .iter()
        .map(|_| SkinVertex {
            radius: [0.4, 0.4],
            root: false,
        })
        .collect();
    let n0 = base.verts.len();
    let mut stack = ModifierStack::new();
    stack.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 1,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: None,
            adaptive: false,
            subdivision_type: Default::default(),
            use_limit_surface: true,
            use_creases: true,
            boundary_smooth: Default::default(),
            uv_smooth: Default::default(),
            quality: 3,
            vertex_creases: Vec::new(),
            dicing_rate: 1.0,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert!(
        out.faces.iter().all(|f| f.colors.len() == f.verts.len()),
        "C7 residual: subsurf must preserve per-corner colors"
    );
    assert!(
        out.faces.iter().all(|f| f.corner_normals.len() == f.verts.len()),
        "C7 residual: subsurf must preserve per-corner normals"
    );
    assert_eq!(out.vertex_normals.len(), out.verts.len());
    assert_eq!(out.skin_vertices.len(), out.verts.len());
    assert_eq!(&out.vertex_normals[..n0], &base.vertex_normals[..]);
    assert!(out.faces.iter().any(|f| {
        f.colors.first() == Some(&[0.0, 0.0, 0.25, 1.0])
            && f.corner_normals
                .first()
                .map(|n| n.x == 0.0 && n.y == 0.0)
                .unwrap_or(false)
    }));
}

#[test]
fn subsurf_crease_writeback_inverts_sqrt_mapping() {
    use crate::core::model::primitives::make_box;
    use std::collections::BTreeSet;
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    let mut edges = BTreeSet::new();
    for f in &base.faces {
        for w in f.verts.windows(2) {
            edges.insert((w[0].min(w[1]), w[0].max(w[1])));
        }
        let n = f.verts.len();
        edges.insert((f.verts[n - 1].min(f.verts[0]), f.verts[n - 1].max(f.verts[0])));
    }
    for e in edges {
        base.set_edge_crease(e.0, e.1, 0.5);
    }
    let mut stack = ModifierStack::new();
    stack.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 1,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: None,
            adaptive: false,
            subdivision_type: Default::default(),
            use_limit_surface: true,
            use_creases: true,
            boundary_smooth: Default::default(),
            uv_smooth: Default::default(),
            quality: 3,
            vertex_creases: Vec::new(),
            dicing_rate: 1.0,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert!(!out.edge_creases.is_empty(), "child creases must be written back");
    let want = (1.5f64 / 10.0).sqrt() as f32;
    for &w in out.edge_creases.values() {
        assert!((w - want).abs() < 1e-6, "crease write-back {w} != {want}");
    }
}

#[test]
fn multires_level_zero_shows_base_mesh() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "mr0",
        ModifierKind::Multires {
            levels: 0,
            strength: 1.0,
            apply_displacements: true,
        },
    );
    assert_eq!(stack.evaluate(&base, 10).unwrap().faces.len(), base.faces.len());
}

#[test]
fn subsurf_level_zero_disables_in_stack() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "sub0",
        ModifierKind::Subsurf {
            levels: 0,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: None,
            adaptive: false,
            subdivision_type: Default::default(),
            use_limit_surface: true,
            use_creases: true,
            boundary_smooth: Default::default(),
            uv_smooth: Default::default(),
            quality: 3,
            vertex_creases: Vec::new(),
            dicing_rate: 1.0,
        },
    );
    assert_eq!(stack.evaluate(&base, 10).unwrap().faces.len(), base.faces.len());

    let mut rstack = ModifierStack::new();
    rstack.push(
        "subr0",
        ModifierKind::Subsurf {
            levels: 2,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: Some(0),
            adaptive: true,
            subdivision_type: Default::default(),
            use_limit_surface: true,
            use_creases: true,
            boundary_smooth: Default::default(),
            uv_smooth: Default::default(),
            quality: 3,
            vertex_creases: Vec::new(),
            dicing_rate: 1.0,
        },
    );
    assert_eq!(rstack.evaluate_render(&base, 10).unwrap().faces.len(), base.faces.len());
}

#[test]
fn screw_unique_edges_no_duplicate_walls() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "screw",
        ModifierKind::Screw {
            axis: 'z',
            angle_deg: 90.0,
            steps: 1,
            screw_offset: 0.0,
            merge_vertices: false,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert_eq!(out.faces.len(), 12, "one wall per unique box edge");
}

#[test]
fn screw_full_turn_merge_seam_and_layers() {
    use crate::core::model::primitives::make_box;
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    base.vertex_normals = base
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64 + 1.0, 0.0, 0.0))
        .collect();
    let mut stack = ModifierStack::new();
    stack.push(
        "screw",
        ModifierKind::Screw {
            axis: 'z',
            angle_deg: 360.0,
            steps: 4,
            screw_offset: 0.0,
            merge_vertices: true,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert_eq!(out.faces.len(), 48, "12 unique edges x 4 steps of walls");
    assert_eq!(out.verts.len(), 32, "seam spliced: 4 rings, no duplicate seam verts");
    assert_eq!(out.vertex_normals.len(), out.verts.len());
}

#[test]
fn screw_steps_validated() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    for steps in [0usize, 257] {
        let mut stack = ModifierStack::new();
        stack.push(
            "screw",
            ModifierKind::Screw {
                axis: 'z',
                angle_deg: 90.0,
                steps,
                screw_offset: 0.0,
                merge_vertices: false,
            },
        );
        assert!(stack.evaluate(&base, 10).is_err(), "steps={steps} must error");
    }
}

#[test]
fn screw_walls_carry_source_uvs_and_layers() {
    use crate::core::model::primitives::make_box;
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    let pat = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    for f in &mut base.faces {
        f.uvs = (0..f.verts.len()).map(|i| pat[i % 4]).collect();
    }
    base.uv_layers.insert(
        "L0".to_string(),
        base.faces.iter().map(|f| (0..f.verts.len()).map(|i| pat[i % 4]).collect()).collect(),
    );
    let mut stack = ModifierStack::new();
    stack.push(
        "screw",
        ModifierKind::Screw {
            axis: 'z',
            angle_deg: 90.0,
            steps: 2,
            screw_offset: 0.5,
            merge_vertices: false,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert!(!out.faces.is_empty());
    assert!(
        out.faces.iter().all(|f| f.uvs.len() == 4),
        "AC-N3: every screw wall must carry 4 corner UVs (got lens {:?})",
        out.faces.iter().map(|f| f.uvs.len()).collect::<Vec<_>>()
    );
    let layer = out.uv_layers.get("L0").expect("AC-N3: named layer must survive screw");
    assert_eq!(layer.len(), out.faces.len(), "AC-N3: layer must align with screw walls");
}

#[test]
fn boolean_solver_and_collection_through_stack() {
    use crate::core::model::primitives::make_box;
    let a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 2);
    for v in b.verts.iter_mut() {
        v.x += 1.0;
    }
    let mut exact_stack = ModifierStack::new();
    exact_stack.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "union".into(),
            use_self: false,
            solver: "exact".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let exact = exact_stack.evaluate(&a, 10).unwrap();
    assert!(
        (exact.signed_volume().abs() - 12.0).abs() < 1e-6,
        "exact union volume {}",
        exact.signed_volume()
    );
    let mut manifold_stack = ModifierStack::new();
    manifold_stack.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "union".into(),
            use_self: false,
            solver: "manifold".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let manifold = manifold_stack.evaluate(&a, 10).unwrap();
    assert!(
        (manifold.signed_volume().abs() - 12.0).abs() < 1e-6,
        "manifold union volume {}",
        manifold.signed_volume()
    );
    let mut bad_stack = ModifierStack::new();
    bad_stack.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "union".into(),
            use_self: false,
            solver: "bogus_solver".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let err = bad_stack.evaluate(&a, 10).unwrap_err();
    assert!(err.contains("unknown solver"), "got: {err}");
    for (solver_name, want_ok) in [("exact", true), ("float", false)] {
        let mut self_stack = ModifierStack::new();
        self_stack.push(
            "bool",
            ModifierKind::Boolean {
                other: Box::new(b.clone()),
                op: "union".into(),
                use_self: true,
                solver: solver_name.into(),
                collection: Vec::new(),
                material_mode: "transfer".into(),
                hole_tolerant: false,
                double_threshold: 1e-6,
            },
        );
        let res = self_stack.evaluate(&a, 10);
        assert_eq!(res.is_ok(), want_ok, "use_self with solver={solver_name}: {:?}", res.err());
    }
    let mut c2 = make_box(2.0, 2.0, 2.0, 3);
    for v in c2.verts.iter_mut() {
        v.x += 3.0;
    }
    let mut coll_stack = ModifierStack::new();
    coll_stack.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(make_box(0.5, 0.5, 0.5, 9)),
            op: "union".into(),
            use_self: false,
            solver: "auto".into(),
            collection: vec![Box::new(b.clone()), Box::new(c2)],
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let united = coll_stack.evaluate(&a, 10).unwrap();
    let max_x = united.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
    assert!(max_x > 3.9, "collection operand must extend union: max_x={max_x}");
    assert!(
        (united.signed_volume().abs() - 20.0).abs() < 1e-3,
        "union volume {}",
        united.signed_volume()
    );
}

#[test]
fn boolean_material_mode_index_through_stack() {
    use crate::core::model::primitives::make_box;
    use crate::mesh::Material;
    let mat = |name: &str| Material {
        name: name.to_string(),
        ..Default::default()
    };
    let mut a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    a.materials = vec![mat("red")];
    b.materials = vec![mat("red"), mat("blue")];
    for f in &mut b.faces[1..] {
        f.mat_id = 1;
    }
    let mut stack = ModifierStack::new();
    stack.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "union".into(),
            use_self: false,
            solver: "exact".into(),
            collection: Vec::new(),
            material_mode: "index".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let out = stack.evaluate(&a, 10).unwrap();
    assert_eq!(out.materials.len(), 1, "index mode keeps base palette only");
    assert!(out.faces.iter().all(|f| f.mat_id == 0));
    let mut bad = ModifierStack::new();
    bad.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b),
            op: "union".into(),
            use_self: false,
            solver: "auto".into(),
            collection: Vec::new(),
            material_mode: "bogus".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    assert!(bad
        .evaluate(&a, 10)
        .unwrap_err()
        .contains("material_mode"));
}

#[test]
fn bevel_stack_exposes_amount_type_and_harden() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "bev",
        ModifierKind::Bevel {
            width: 20.0,
            segments: 2,
            selector: "all".into(),
            super_r: 2.0,
            miter_outer: crate::core::ops::BevelMiter::Sharp,
            miter_inner: crate::core::ops::BevelMiter::Sharp,
            clamp_overlap: true,
            vertex_only: false,
            amount_type: "percent".into(),
            harden_normals: true,
            loop_slide: false,
            material: -1, mark_sharp: false, mark_seam: false, spread: 0.0,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert!(
        out.faces.iter().any(|f| f.has_tag("flat_shaded")),
        "harden_normals from the stack must reach the kernel"
    );
    let mut bad = ModifierStack::new();
    bad.push(
        "bev",
        ModifierKind::Bevel {
            width: 0.2,
            segments: 2,
            selector: "all".into(),
            super_r: 2.0,
            miter_outer: crate::core::ops::BevelMiter::Sharp,
            miter_inner: crate::core::ops::BevelMiter::Sharp,
            clamp_overlap: true,
            vertex_only: false,
            amount_type: "bogus".into(),
            harden_normals: false,
            loop_slide: false,
            material: -1, mark_sharp: false, mark_seam: false, spread: 0.0,
        },
    );
    assert!(bad.evaluate(&base, 10).unwrap_err().contains("amount_type"));
}

#[test]
fn deform_simple_stretch_through_stack() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "def",
        ModifierKind::DeformSimple {
            kind: SimpleDeformKind::Stretch,
            amount: 1.0,
            axis: 'z',
            origin: None,
            limits: [0.0, 1.0],
            lock_axes: [false; 3],
            vgroup: None,
            amount_is_radians: false,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    let sz = out.aabb().size();
    assert!((sz.z - 3.0).abs() < 1e-9, "axial stretch 1.5x on z: size {sz:?}");
    assert!((sz.x - 2.0).abs() < 1e-9, "waist scale 1 at center height keeps width: {sz:?}");
}

#[test]
fn bevel_stack_rejects_zero_segments() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "bev",
        ModifierKind::Bevel {
            width: 0.2,
            segments: 0,
            selector: "all".into(),
            super_r: 2.0,
            miter_outer: crate::core::ops::BevelMiter::Sharp,
            miter_inner: crate::core::ops::BevelMiter::Sharp,
            clamp_overlap: true,
            vertex_only: false,
            amount_type: "offset".into(),
            harden_normals: false,
            loop_slide: false,
            material: -1, mark_sharp: false, mark_seam: false, spread: 0.0,
        },
    );
    assert!(stack.evaluate(&base, 10).is_err());
}

#[test]
fn bevel_stack_rejects_segments_above_kernel_max() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mk = |segments: usize, vertex_only: bool| {
        let mut s = ModifierStack::new();
        s.push(
            "bev",
            ModifierKind::Bevel {
                width: 0.2,
                segments,
                selector: "all".into(),
                super_r: 2.0,
                miter_outer: crate::core::ops::BevelMiter::Sharp,
                miter_inner: crate::core::ops::BevelMiter::Sharp,
                clamp_overlap: true,
                vertex_only,
                amount_type: "offset".into(),
                harden_normals: false,
                loop_slide: false,
                material: -1, mark_sharp: false, mark_seam: false, spread: 0.0,
            },
        );
        s
    };
    let err = mk(129, false).evaluate(&base, 10).unwrap_err();
    assert!(err.contains("segments"), "{err}");
    assert!(mk(129, true).evaluate(&base, 10).is_err(), "vertex_only path too");
    assert!(mk(12, false).evaluate(&base, 10).is_ok());
    assert!(mk(1, true).evaluate(&base, 10).is_ok());
}

#[test]
fn hook_falloff_types_match_documented_curves() {
    let mut src = crate::core::PolyMesh::new();
    src.add_vert(Vec3::new(1.0, 0.0, 0.0));
    src.add_vert(Vec3::new(0.0, 0.0, 0.0));
    src.add_vert(Vec3::new(4.0, 0.0, 0.0));
    let run = |falloff: HookFalloff| {
        let mut s = ModifierStack::new();
        s.push(
            "hook",
            ModifierKind::Hook {
                center: [0.0, 0.0, 0.0],
                falloff_radius: 4.0,
                translation: [1.0, 0.0, 0.0],
                falloff,
                matrix: None,
                vgroup: None,
            },
        );
        s.evaluate(&src, 1).unwrap()
    };
    assert!((run(HookFalloff::Smooth).verts[0].x - 1.84375).abs() < 1e-12);
    assert!((run(HookFalloff::InverseSquare).verts[0].x - 1.9375).abs() < 1e-12);
    assert!((run(HookFalloff::Sharp).verts[0].x - 1.5625).abs() < 1e-12);
    assert!((run(HookFalloff::Linear).verts[0].x - 1.75).abs() < 1e-12);
    assert!((run(HookFalloff::Constant).verts[0].x - 2.0).abs() < 1e-12);
    let cos_x = run(HookFalloff::Cosine).verts[0].x;
    let expect_cos = 1.0 + 0.5 * (1.0 + (std::f64::consts::PI * 0.25).cos());
    assert!((cos_x - expect_cos).abs() < 1e-12, "legacy cosine: {cos_x}");
    for f in [
        HookFalloff::Smooth,
        HookFalloff::Linear,
        HookFalloff::Constant,
        HookFalloff::Cosine,
    ] {
        let o = run(f);
        assert!((o.verts[1].x - 1.0).abs() < 1e-12, "center vert full weight");
        assert_eq!(o.verts[2].x, 4.0, "vert at falloff radius untouched");
    }
    assert_eq!(HookFalloff::default(), HookFalloff::Smooth);
}

#[test]
fn boolean_hole_tolerant_through_stack() {
    use crate::core::model::primitives::make_box;
    let mut a = make_box(2.0, 2.0, 2.0, 1);
    a.faces.remove(0);
    let mut b = make_box(3.0, 3.0, 3.0, 1);
    for v in &mut b.verts {
        v.z += 0.5;
    }
    let mut strict = ModifierStack::new();
    strict.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "union".into(),
            use_self: false,
            solver: "exact".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let err = strict.evaluate(&a, 10).unwrap_err();
    assert!(err.contains("watertight"), "got: {err}");
    let mut tolerant = ModifierStack::new();
    tolerant.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b),
            op: "union".into(),
            use_self: false,
            solver: "exact".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: true,
            double_threshold: 1e-6,
        },
    );
    let out = tolerant.evaluate(&a, 10).unwrap();
    assert!(!out.faces.is_empty());
}

#[test]
fn boolean_shrinkwrap_wireframe_decimate_remesh_weightednormal() {
    use crate::core::model::primitives::{make_box, make_sphere};

    let a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 2);
    for v in b.verts.iter_mut() {
        v.x += 1.0;
    }
    let mut bool_stack = ModifierStack::new();
    bool_stack.push(
        "bool",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "union".into(),
            use_self: false,
            solver: "auto".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let united = bool_stack.evaluate(&a, 10).unwrap();
    assert!(!united.faces.is_empty());

    let mut typo_stack = ModifierStack::new();
    typo_stack.push(
        "bool_typo",
        ModifierKind::Boolean {
            other: Box::new(b.clone()),
            op: "intersec".into(),
            use_self: false,
            solver: "auto".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
        },
    );
    let typo_err = typo_stack.evaluate(&a, 10).unwrap_err();
    assert!(typo_err.contains("unknown op"), "got: {typo_err}");
    let max_x = united
        .verts
        .iter()
        .map(|v| v.x)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        max_x > 1.5,
        "union must extend to second box: max_x={max_x}"
    );

    let sphere = make_sphere(3.0, 24, 12, 5);
    let small = make_box(1.0, 1.0, 1.0, 1);
    let mut wrap_stack = ModifierStack::new();
    wrap_stack.push(
        "wrap",
        ModifierKind::Shrinkwrap {
            target: Box::new(sphere.clone()),
            offset: 0.1,
            method: ShrinkwrapMethod::NearestSurface,
            snap_mode: ShrinkwrapSnapMode::OnSurface,
            project_axis: None,
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: false,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Off,
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    let wrapped = wrap_stack.evaluate(&small, 10).unwrap();
    for v in &wrapped.verts {
        let r = v.len();
        assert!(
            (r - 3.1).abs() < 0.3,
            "wrapped vert radius {r} should sit near sphere+offset"
        );
    }

    let mut wire_stack = ModifierStack::new();
    wire_stack.push(
        "wire",
        ModifierKind::Wireframe {
            thickness: 0.1,
            offset: 0.0,
        },
    );
    let wired = wire_stack.evaluate(&a, 10).unwrap();
    assert!(wired.verts.len() > a.verts.len() * 4);
    assert!(wired.faces.len() > a.faces.len());

    let dense = make_sphere(1.0, 24, 12, 1);
    let mut dec_stack = ModifierStack::new();
    dec_stack.push(
        "dec",
        ModifierKind::Decimate {
            ratio: 0.25,
            mode: DecimateMode::Collapse,
        },
    );
    let decimated = dec_stack.evaluate(&dense, 10).unwrap();
    assert!(
        decimated.verts.len() < dense.verts.len(),
        "{} vs {}",
        decimated.verts.len(),
        dense.verts.len()
    );
    assert!(!decimated.faces.is_empty());

    let mut remesh_stack = ModifierStack::new();
    remesh_stack.push(
        "remesh",
        ModifierKind::Remesh {
            voxel_size: 0.3,
            mode: crate::core::remesh::RemeshMode::Voxel,
            adaptivity: 0.0,
            smooth_iters: 0,
            octree_depth: 0,
        },
    );
    let remeshed = remesh_stack.evaluate(&a, 10).unwrap();
    assert!(remeshed.verts.len() > a.verts.len());
    assert!(!remeshed.faces.is_empty());

    let mut wn_stack = ModifierStack::new();
    wn_stack.push(
        "wn",
        ModifierKind::WeightedNormal {
            weight: 1.0,
            mode: Default::default(),
            thresh: 0.01,
            keep_sharp: false,
            vgroup: None,
            invert_vertex_group: false,
        },
    );
    let wn = wn_stack.evaluate(&a, 10).unwrap();
    assert!(wn.weighted_normals);
}

#[test]
fn weighted_normal_keep_sharp_and_vgroup_through_stack() {
    use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
    use crate::core::model::primitives::make_box;
    use crate::mesh::WeightedNormalMode;
    let base_mesh = make_box(2.0, 2.0, 2.0, 1);
    let weights: Vec<f64> = base_mesh
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| if i < 4 { 1.0 } else { 0.0 })
        .collect();
    let mut evaluated = EvaluatedMesh::from_mesh(base_mesh.clone());
    evaluated
        .attributes
        .set(
            &evaluated.mesh,
            0,
            NamedAttribute::new(
                "g",
                AttributeDomain::Point,
                AttributeStorage::Float(weights),
            ),
        )
        .unwrap();
    let mut stack = ModifierStack::new();
    stack.push(
        "wn",
        ModifierKind::WeightedNormal {
            weight: 1.0,
            mode: WeightedNormalMode::FaceAngle,
            thresh: 0.01,
            keep_sharp: true,
            vgroup: Some("g".to_string()),
            invert_vertex_group: false,
        },
    );
    let out = stack.evaluate_evaluated(evaluated, 10).unwrap();
    let cn = out.corner_custom_normals.as_ref().expect("weighted normals stored");
    assert_eq!(cn.len(), out.total_corners());
    assert!(cn.iter().all(|n| n.is_finite() && n.len_sq() > 1e-18));
}

#[test]
fn build_explode_warp_uvproject_shapekey_datatransfer_skin() {
    use crate::core::model::primitives::{make_box, make_sphere};
    let base = make_box(2.0, 2.0, 2.0, 1);

    let mut build_stack = ModifierStack::new();
    build_stack.push("build", ModifierKind::Build { factor: 0.5 });
    let built = build_stack.evaluate(&base, 10).unwrap();
    assert_eq!(built.faces.len(), 3, "half the cube faces revealed");
    assert!(
        built
            .verts
            .iter()
            .all(|v| v.x.abs() <= 1.0 + 1e-9 && v.y.abs() <= 1.0 + 1e-9 && v.z.abs() <= 1.0 + 1e-9),
        "revealed verts stay on the original cube corners"
    );

    let mut explode_stack = ModifierStack::new();
    explode_stack.push("explode", ModifierKind::Explode { factor: 1.0 });
    let exploded = explode_stack.evaluate(&base, 10).unwrap();
    assert!(exploded.verts.len() > base.verts.len());
    assert_eq!(exploded.faces.len(), base.faces.len());

    let mut warp_stack = ModifierStack::new();
    warp_stack.push(
        "warp",
        ModifierKind::Warp {
            center: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            angle_deg: 90.0,
            falloff_radius: 10.0,
        },
    );
    let probe = make_box(2.0, 2.0, 2.0, 1);
    let warped = warp_stack.evaluate(&probe, 10).unwrap();
    let max_x_warped = warped
        .verts
        .iter()
        .map(|v| v.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let max_y_warped = warped
        .verts
        .iter()
        .map(|v| v.y)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(max_y_warped > 0.9, "warped max_y={max_y_warped}");
    let _ = max_x_warped;
    assert!(
        warped
            .verts
            .iter()
            .zip(probe.verts.iter())
            .any(|(a, b)| (a.x - b.x).abs() > 0.5 || (a.y - b.y).abs() > 0.5),
        "warp must move corner verts substantially"
    );

    let mut uv_stack = ModifierStack::new();
    uv_stack.push(
        "uv",
        ModifierKind::UVProject {
            scale: 0.5,
            offset: [1.0, 2.0],
        },
    );
    let uvp = uv_stack.evaluate(&base, 10).unwrap();
    assert!(uvp.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    let first_uv = uvp.faces[0].uvs[0];
    assert!(first_uv[0].abs() <= 1.5 + 1e-6 && first_uv[1] >= 1.5);

    let target = make_box(4.0, 4.0, 4.0, 1);
    assert_eq!(target.verts.len(), base.verts.len());
    let mut shape_stack = ModifierStack::new();
    shape_stack.push(
        "shape",
        ModifierKind::ShapeKey {
            target: Box::new(target.clone()),
            factor: 0.5,
        },
    );
    let shaped = shape_stack.evaluate(&base, 10).unwrap();
    let mid_span = shaped
        .verts
        .iter()
        .map(|v| v.x)
        .fold(f64::NEG_INFINITY, f64::max)
        - shaped
            .verts
            .iter()
            .map(|v| v.x)
            .fold(f64::INFINITY, f64::min);
    assert!((mid_span - 3.0).abs() < 1e-6, "half-blend span {mid_span}");
    let bad_shape = {
        let mut s = ModifierStack::new();
        s.push(
            "shape",
            ModifierKind::ShapeKey {
                target: Box::new(make_sphere(1.0, 8, 6, 1)),
                factor: 0.5,
            },
        );
        s
    };
    assert!(bad_shape.evaluate(&base, 10).is_err());

    let mut source = make_box(4.0, 4.0, 4.0, 1);
    for f in &mut source.faces {
        f.colors = vec![[1.0, 0.0, 0.0, 1.0]; f.verts.len()];
    }
    let mut dt_stack = ModifierStack::new();
    dt_stack.push(
        "dt",
        ModifierKind::DataTransfer {
            source: Box::new(source),
        },
    );
    let transferred = dt_stack.evaluate(&base, 10).unwrap();
    assert!(transferred
        .faces
        .iter()
        .all(|f| f.colors.first() == Some(&[1.0, 0.0, 0.0, 1.0])));

    let mut skin_stack = ModifierStack::new();
    skin_stack.push("skin", ModifierKind::Skin { radius: 0.2 });
    let skinned = skin_stack.evaluate(&base, 10).unwrap();
    assert!(skinned.verts.len() > base.verts.len() * 4);
    assert!(!skinned.faces.is_empty());
}

#[test]
fn meshcache_uvwarp_weightvg_mask_and_multires_work() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);

    let dir = std::env::temp_dir();
    let path = dir.join(format!(
        "aetheria_meshcache_test_{}.json",
        std::process::id()
    ));
    let frame0: Vec<[f64; 3]> = base.verts.iter().map(|v| [v.x, v.y, v.z]).collect();
    let frame1: Vec<[f64; 3]> = base.verts.iter().map(|v| [v.x * 2.0, v.y, v.z]).collect();
    std::fs::write(
        &path,
        serde_json::json!({"frames": [frame0, frame1]}).to_string(),
    )
    .unwrap();
    let mut cache_stack = ModifierStack::new();
    cache_stack.push(
        "cache",
        ModifierKind::MeshCache {
            path: path.to_string_lossy().into_owned(),
            frame: 1,
        },
    );
    let cached = cache_stack.evaluate(&base, 10).unwrap();
    let span = cached
        .verts
        .iter()
        .map(|v| v.x)
        .fold(f64::NEG_INFINITY, f64::max)
        - cached
            .verts
            .iter()
            .map(|v| v.x)
            .fold(f64::INFINITY, f64::min);
    assert!((span - 4.0).abs() < 1e-9, "cached frame span {span}");
    let mut bad_cache = ModifierStack::new();
    bad_cache.push(
        "cache",
        ModifierKind::MeshCache {
            path: path.to_string_lossy().into_owned(),
            frame: 9,
        },
    );
    assert!(bad_cache.evaluate(&base, 10).is_err());
    std::fs::remove_file(&path).ok();

    let mut source = make_box(2.0, 2.0, 2.0, 1);
    for f in &mut source.faces {
        f.uvs = vec![[0.25, 0.75]; f.verts.len()];
    }
    let mut warp_stack = ModifierStack::new();
    warp_stack.push(
        "uvwarp",
        ModifierKind::UVWarp {
            object: Box::new(source),
        },
    );
    let warped = warp_stack.evaluate(&base, 10).unwrap();
    assert!(warped
        .faces
        .iter()
        .all(|f| f.uvs.iter().all(|uv| *uv == [0.25, 0.75])));

    let mut vg_stack = ModifierStack::new();
    vg_stack.push(
        "vg",
        ModifierKind::WeightVGProximity {
            center: [1.0, 1.0, 1.0],
            falloff_radius: 2.0,
        },
    );
    let weighted = vg_stack.evaluate(&base, 10).unwrap();
    let near = weighted
        .faces
        .iter()
        .find(|f| f.colors.iter().any(|c| c[0] > 0.9));
    assert!(near.is_some(), "corner at center must carry full weight");

    let mut mask_stack = ModifierStack::new();
    mask_stack.push(
        "mask",
        ModifierKind::Mask {
            center: [0.0, 0.0, 1.0],
            falloff_radius: 1.5,
            invert: false,
        },
    );
    let masked = mask_stack.evaluate(&base, 10).unwrap();
    assert!(
        masked.faces.len() < base.faces.len(),
        "top face region masked out: {} vs {}",
        masked.faces.len(),
        base.faces.len()
    );

    let mut mr_stack = ModifierStack::new();
    mr_stack.push(
        "mr",
        ModifierKind::Multires {
            levels: 1,
            strength: 1.0,
            apply_displacements: true,
        },
    );
    let subdivided = mr_stack.evaluate(&base, 10).unwrap();
    assert!(subdivided.verts.len() > base.verts.len());
}

#[test]
fn multires_layers_surface_and_normal_edit_work() {
    let base = make_box(2.0, 2.0, 2.0, 1);

    let plain_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "mr",
            ModifierKind::Multires {
                levels: 1,
                strength: 1.0,
                apply_displacements: true,
            },
        );
        s
    };
    let plain = plain_stack.evaluate(&base, 10).unwrap();

    let layer = vec![Vec3::new(0.0, 0.0, 0.5); plain.verts.len()];
    let mut evaluated = EvaluatedMesh::from_mesh(base.clone());
    evaluated.set_multires_layer(1, layer);
    let displaced = plain_stack.evaluate_evaluated(evaluated, 10).unwrap();
    assert_eq!(displaced.mesh.verts.len(), plain.verts.len());
    for (a, b) in displaced.mesh.verts.iter().zip(plain.verts.iter()) {
        assert!(
            (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9 && (a.z - b.z - 0.5).abs() < 1e-9,
            "layer delta: {a:?} vs {b:?}"
        );
    }
    assert_eq!(
        displaced.multires_layers.len(),
        1,
        "layer survives its own Multires step"
    );

    let half_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "mr",
            ModifierKind::Multires {
                levels: 1,
                strength: 0.5,
                apply_displacements: true,
            },
        );
        s
    };
    let mut evaluated2 = EvaluatedMesh::from_mesh(base.clone());
    evaluated2.set_multires_layer(1, vec![Vec3::new(0.0, 0.0, 0.5); plain.verts.len()]);
    let halved = half_stack.evaluate_evaluated(evaluated2, 10).unwrap();
    for (a, b) in halved.mesh.verts.iter().zip(plain.verts.iter()) {
        assert!(
            (a.z - b.z - 0.25).abs() < 1e-9,
            "half-strength delta: {a:?} vs {b:?}"
        );
    }

    let mut bad = EvaluatedMesh::from_mesh(base.clone());
    bad.set_multires_layer(1, vec![Vec3::ZERO; 3]);
    assert!(plain_stack
        .evaluate_evaluated(bad, 10)
        .unwrap_err()
        .contains("[CHECK] Multires displacement layer"));

    let off_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "mr",
            ModifierKind::Multires {
                levels: 1,
                strength: 1.0,
                apply_displacements: false,
            },
        );
        s
    };
    let mut evaluated3 = EvaluatedMesh::from_mesh(base.clone());
    evaluated3.set_multires_layer(1, vec![Vec3::new(0.0, 0.0, 9.0); plain.verts.len()]);
    let ignored = off_stack.evaluate_evaluated(evaluated3, 10).unwrap();
    assert_eq!(ignored.mesh.verts, plain.verts);

    let radial_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "ne",
            ModifierKind::NormalEdit {
                mode: "radial".into(),
                center: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
            },
        );
        s
    };
    let edited = radial_stack
        .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), 10)
        .unwrap();
    assert_eq!(edited.mesh.verts, base.verts);
    let total_corners = edited.total_corners();
    let normals = edited.corner_custom_normals.expect("radial normals stored");
    assert_eq!(normals.len(), total_corners);
    let mut corner = 0usize;
    for face in &base.faces {
        for &vi in &face.verts {
            let p = base.verts[vi];
            let expected = p * (1.0 / p.len());
            let got = normals[corner];
            assert!(
                (got - expected).len() < 1e-9,
                "corner {corner} radial normal {got:?} vs {expected:?}"
            );
            corner += 1;
        }
    }

    let flat_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "ne",
            ModifierKind::NormalEdit {
                mode: "flatten".into(),
                center: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
            },
        );
        s
    };
    let flattened = flat_stack
        .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), 10)
        .unwrap();
    assert!(flattened
        .corner_custom_normals
        .unwrap()
        .iter()
        .all(|n| (*n - Vec3::Z).len() < 1e-12));

    let bad_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "ne",
            ModifierKind::NormalEdit {
                mode: "bogus".into(),
                center: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
            },
        );
        s
    };
    assert!(bad_stack
        .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), 10)
        .unwrap_err()
        .contains("[CHECK] NormalEdit"));

    let target = make_box(4.0, 4.0, 4.0, 1);
    let surface_stack = {
        let mut s = ModifierStack::new();
        s.push(
            "surf",
            ModifierKind::Surface {
                target: Box::new(target.clone()),
                offset: 0.0,
                factor: 1.0,
            },
        );
        s
    };
    let surfaced = surface_stack.evaluate(&base, 10).unwrap();
    for v in &surfaced.verts {
        let m = v.x.abs().max(v.y.abs()).max(v.z.abs());
        assert!(
            (m - 2.0).abs() < 1e-6,
            "surfaced vertex on target box: {v:?}"
        );
    }
    let half_stack2 = {
        let mut s = ModifierStack::new();
        s.push(
            "surf",
            ModifierKind::Surface {
                target: Box::new(target),
                offset: 0.0,
                factor: 0.5,
            },
        );
        s
    };
    let halfway = half_stack2.evaluate(&base, 10).unwrap();
    for (a, b) in halfway.verts.iter().zip(base.verts.iter()) {
        let m = a.x.abs().max(a.y.abs()).max(a.z.abs());
        assert!((m - 1.5).abs() < 1e-6, "halfway vertex {a:?} (base {b:?})");
    }
}

pub(super) fn shrinkwrap_plane_target() -> crate::core::PolyMesh {
    let mut mesh = crate::core::PolyMesh::new();
    for &(x, y) in &[(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)] {
        mesh.add_vert(Vec3::new(x, y, 0.0));
    }
    mesh.faces
        .push(crate::core::Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
    mesh
}

pub(super) fn shrinkwrap_stack(
    target: crate::core::PolyMesh,
    offset: f64,
    method: ShrinkwrapMethod,
    snap_mode: ShrinkwrapSnapMode,
) -> ModifierStack {
    let mut stack = ModifierStack::new();
    stack.push(
        "wrap",
        ModifierKind::Shrinkwrap {
            target: Box::new(target),
            offset,
            method,
            snap_mode,
            project_axis: None,
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: false,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Off,
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    stack
}

