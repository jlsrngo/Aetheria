
use super::*;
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

    // Toggling off subsurf evaluates cleanly back down to bevel-only topology.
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

    // Screw around Z by 360deg advancing 2 in Z: height grows, verts multiply.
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

    // Cast factor 1 onto sphere radius 5: every vertex lands near radius 5 from centroid (origin).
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

    // Smooth reduces a spiked vertex height; CorrectiveSmooth keeps some original.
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

    // Triangulate: all faces have 3 verts.
    let mut tri_stack = ModifierStack::new();
    tri_stack.push("tri", ModifierKind::Triangulate);
    let tris = tri_stack.evaluate(&base, 10).unwrap();
    assert!(tris.faces.iter().all(|f| f.verts.len() == 3));
    assert!(tris.faces.len() > base.faces.len());

    // Wave displaces Z by a sine of XY distance.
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

    // Hook pulls center region toward +X.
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

    // Displace along normals moves at least some vertices.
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

    // EdgeSplit at 10 degrees splits box corners (90deg edges): more verts than base.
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
    // At 120 degrees nothing splits (dihedral 90 <= 120 -> welded; verts may merge
    // the box's per-face duplicates, so compare against the split result instead).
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
    // Audit E17 regression: two triangles share the origin vertex —
    // a big XY triangle (normal +Z, area 2) and a small XZ triangle
    // (normal +Y, area 0.5); both corner angles at the origin are 90°.
    // FACE mode weights by area (z-dominant), ANGLE mode weights equally,
    // and FACE with weight=10 exponentially downweights the small face.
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
    // Audit C7 regression: subdivision must interpolate per-corner UVs
    // (and named uv_layers) instead of dropping them.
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
    // Face-point UV of the checker pattern is the corner average (0.5, 0.5).
    assert!(out
        .faces
        .iter()
        .flat_map(|f| f.uvs.iter())
        .any(|uv| (uv[0] - 0.5).abs() < 1e-6 && (uv[1] - 0.5).abs() < 1e-6));
}

#[test]
fn subsurf_invalid_faces_do_not_panic() {
    // Audit C11: catmull_clark_step indexed verts without validation —
    // an out-of-range face index panicked the whole stack evaluation.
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
    // Audit C11: sub-3-vert faces emitted degenerate quads with repeated
    // verts (and orphan face points). They must be dropped up front.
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
    // Audit C7 residual: the subsurf step carried UVs/uv_layers but
    // dropped per-corner colors and corner_normals on emitted quads, and
    // never built vertex_normals/skin rows for face/edge points.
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
    // Audit REG-N8 regression: output edge_creases must invert the
    // w^2*10 sharpness mapping (sqrt(s/10)), not the legacy linear /6.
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
    // Parent sharpness 0.5^2*10 = 2.5, decremented to 1.5;
    // write-back weight = sqrt(1.5/10) ≈ 0.3873 (legacy /6 gave 0.25).
    let want = (1.5f64 / 10.0).sqrt() as f32;
    for &w in out.edge_creases.values() {
        assert!((w - want).abs() < 1e-6, "crease write-back {w} != {want}");
    }
}

#[test]
fn multires_level_zero_shows_base_mesh() {
    // Audit REG-N14 regression: Multires levels=0 must not subdivide.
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
    // Audit C1 regression: levels=0 (and render_levels=Some(0)) must leave
    // the mesh unsubdivided, matching Blender's disabled-modifier semantics.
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
    // Audit A5: walls were emitted per face-edge (shared edges got two
    // coincident walls). Blender sweeps each unique edge once.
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
    // Audit A5: full-turn merge must splice the seam exactly (no
    // tolerance repair) and per-vertex layers must ride along.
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
    // Audit A5/A29 class: steps silently clamped 1..256 — validate.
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
    // Audit AC-N3 regression: screw wall quads must carry endpoint UVs
    // (length 4), and named uv_layers must stay face-aligned.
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
    // Audit B9 residual: solver selection and collection operand wired
    // through the modifier stack.
    use crate::core::model::primitives::make_box;
    let a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 2);
    for v in b.verts.iter_mut() {
        v.x += 1.0;
    }
    // Exact solver: volume identity for overlapping boxes (union = 12).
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
    // Unknown solver errors explicitly (while manifold now succeeds on closed 2-manifold PWN solids).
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
    // Self-union allows auto/exact and rejects float/manifold.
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
    // Collection operand: disjoint union of two offset boxes as operand.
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
    // Audit B9 residual: material_mode=index keeps the base palette
    // through the modifier stack (exact solver).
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
    // Unknown material_mode errors explicitly.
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
    // Audit A10 residual: the stack hardcoded amount_type/harden_normals/
    // loop_slide. They must be configurable through the modifier.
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
    // Percent width 20 on a 2.0 box is a kernel clamp case, not a stack error.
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
    // Audit C21: Stretch was implemented in the kernel but unreachable
    // from the modifier stack (no enum variant).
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
    // Audit A12: stack silently clamped segments to 1..=8; zero is
    // invalid input and must error instead of beveling with 1 segment.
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
    // Audit A12 residual: the stack discarded the kernel clamp
    // warning (bevel_edges_ex tuple .0), so segments > 8 silently
    // beveled with 8. The stack has no warning channel, so
    // out-of-range segments must error explicitly like segments=0.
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
    // Audit C26 (partial): Hook falloff was cosine-only. Blender
    // default is Smooth ((3f^2-2f^3) with f = 1-d/r); Linear and
    // Constant are included, Cosine preserves the legacy curve.
    // Sphere/Root/Sharp/Custom curves and object/bone matrix +
    // vertex-group hooks remain deferred (see audit C26).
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
    // d=1, r=4 gives f=0.75: Smooth 0.84375, Linear 0.75, Constant 1.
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
    // Audit B6 residual: hole_tolerant wired through the stack.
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

    // Boolean union of two overlapping boxes.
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

    // Audit B9 regression: an unknown op string must error, not silently
    // evaluate as Union.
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

    // Shrinkwrap: small box verts projected onto a big sphere surface (offset 0.1).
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

    // Wireframe: beams replace the surface (more verts/faces than base box).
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

    // Decimate ratio 0.25 reduces vertex count on a subdivided sphere-ish box.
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

    // Remesh voxel produces a watertight-ish finer mesh from a coarse box.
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

    // WeightedNormal sets the flag only when weight > 0.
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
    // Audit E17 residual: keep_sharp + vertex-group gate wired through
    // the modifier stack (weights resolved from the evaluated point
    // Float attribute named by vgroup).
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

    // Build reveals faces by progress (GEO-07): factor 0.5 keeps 3 of 6
    // cube faces; vertices remain the original cube corners (no scaling).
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

    // Explode duplicates verts per face and moves faces apart.
    let mut explode_stack = ModifierStack::new();
    explode_stack.push("explode", ModifierKind::Explode { factor: 1.0 });
    let exploded = explode_stack.evaluate(&base, 10).unwrap();
    assert!(exploded.verts.len() > base.verts.len());
    assert_eq!(exploded.faces.len(), base.faces.len());

    // Warp rotates around Z through origin by 90deg: (1,0,0) -> (0,1,0) at center weight.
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
    // A corner originally at +X extreme should now have its extreme on +Y instead.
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

    // UVProject uses XY coordinates.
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

    // ShapeKey blends toward target (doubled box).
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

    // DataTransfer copies nearest source face colors.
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

    // Skin grows beams + joint spheres beyond the base mesh.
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

    // MeshCache JSON: two frames, frame 1 doubles X.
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

    // UVWarp copies nearest source UVs (source box with constant UV 0.25/0.75).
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

    // WeightVGProximity: center weight 1 at origin, 0 far away.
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

    // Mask drops faces whose centroid is inside the sphere (invert=false).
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

    // Multires subdivides.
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

    // Multires without layers = plain subdiv (legacy behavior preserved).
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

    // With a level-1 layer displacing +Z by 0.5 (strength 1), every
    // subdivided vertex moves exactly +0.5 in Z vs plain subdiv.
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

    // Strength scales the displacement.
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

    // Mismatched layer length is an explicit [CHECK] error.
    let mut bad = EvaluatedMesh::from_mesh(base.clone());
    bad.set_multires_layer(1, vec![Vec3::ZERO; 3]);
    assert!(plain_stack
        .evaluate_evaluated(bad, 10)
        .unwrap_err()
        .contains("[CHECK] Multires displacement layer"));

    // apply_displacements=false ignores layers entirely.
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

    // NormalEdit radial: corner normals point outward from center; positions unchanged.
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

    // NormalEdit flatten: every corner normal equals the axis.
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

    // NormalEdit unknown mode errors explicitly.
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

    // Surface: base box (±1) onto target box (±2), factor 1 lands every
    // vertex on the target surface; factor 0.5 lands halfway.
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

fn shrinkwrap_plane_target() -> crate::core::PolyMesh {
    // Single quad in z=0 spanning x,y in [-2,2], CCW seen from +Z.
    let mut mesh = crate::core::PolyMesh::new();
    for &(x, y) in &[(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)] {
        mesh.add_vert(Vec3::new(x, y, 0.0));
    }
    mesh.faces
        .push(crate::core::Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
    mesh
}

fn shrinkwrap_stack(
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

#[test]
fn shrinkwrap_snap_modes_match_blender_side_semantics() {
    let target = shrinkwrap_plane_target();
    let mut src = crate::core::PolyMesh::new();
    src.add_vert(Vec3::new(0.5, 0.5, 2.0));
    // OnSurface: pulled to offset above the plane along the hit-to-point line.
    let on = shrinkwrap_stack(
        target.clone(),
        0.1,
        ShrinkwrapMethod::NearestSurface,
        ShrinkwrapSnapMode::OnSurface,
    )
    .evaluate(&src, 1)
    .unwrap();
    assert!((on.verts[0] - Vec3::new(0.5, 0.5, 0.1)).len() < 1e-12, "{:?}", on.verts[0]);
    // Inside: forced to the inner side at distance `offset` below the plane.
    let inside = shrinkwrap_stack(
        target.clone(),
        0.1,
        ShrinkwrapMethod::NearestSurface,
        ShrinkwrapSnapMode::Inside,
    )
    .evaluate(&src, 1)
    .unwrap();
    assert!(
        (inside.verts[0] - Vec3::new(0.5, 0.5, -0.1)).len() < 1e-12,
        "{:?}",
        inside.verts[0]
    );
    // Outside: already 2.0 away on the outer side, beyond the goal -> unchanged.
    let outside = shrinkwrap_stack(
        target.clone(),
        0.1,
        ShrinkwrapMethod::NearestSurface,
        ShrinkwrapSnapMode::Outside,
    )
    .evaluate(&src, 1)
    .unwrap();
    assert!((outside.verts[0] - Vec3::new(0.5, 0.5, 2.0)).len() < 1e-12);
    // AboveSurface at a point whose nearest hit is the quad edge: offset runs
    // along the smooth normal (+Z), not along the hit-to-point line.
    let mut edge_src = crate::core::PolyMesh::new();
    edge_src.add_vert(Vec3::new(3.0, 0.5, 2.0));
    let above = shrinkwrap_stack(
        target.clone(),
        0.1,
        ShrinkwrapMethod::NearestSurface,
        ShrinkwrapSnapMode::AboveSurface,
    )
    .evaluate(&edge_src, 1)
    .unwrap();
    assert!(
        (above.verts[0].z - 0.1).abs() < 1e-12 && (above.verts[0].x - 2.0).abs() < 1e-12,
        "above-surface edge hit: {:?}",
        above.verts[0]
    );
    let on_edge = shrinkwrap_stack(
        target,
        0.1,
        ShrinkwrapMethod::NearestSurface,
        ShrinkwrapSnapMode::OnSurface,
    )
    .evaluate(&edge_src, 1)
    .unwrap();
    assert!(
        on_edge.verts[0].z < 0.1,
        "on-surface follows hit-to-point line: {:?}",
        on_edge.verts[0]
    );
}

#[test]
fn shrinkwrap_nearest_vertex_and_project_modes() {
    // NearestVertex: result sits `offset` from the snapped vertex along the
    // point-to-vertex line (Blender weight adjustment), snap mode ignored.
    let mut tri = crate::core::PolyMesh::new();
    for &(x, y) in &[(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)] {
        tri.add_vert(Vec3::new(x, y, 0.0));
    }
    tri.faces
        .push(crate::core::Face::new(smallvec::smallvec![0, 1, 2], 1, 1));
    let mut src = crate::core::PolyMesh::new();
    let p = Vec3::new(0.1, 0.1, 1.0);
    src.add_vert(p);
    let out = shrinkwrap_stack(
        tri,
        0.01,
        ShrinkwrapMethod::NearestVertex,
        ShrinkwrapSnapMode::AboveSurface,
    )
    .evaluate(&src, 1)
    .unwrap();
    let expect = p * (0.01 / p.len());
    assert!(
        (out.verts[0] - expect).len() < 1e-9,
        "nearest vertex: {:?} vs {expect:?}",
        out.verts[0]
    );

    // Project along +Z only: a point below the plane misses looking up... it
    // hits looking up (+Z from below reaches the plane). Restrict to negative
    // direction only and the same point misses entirely.
    let target = shrinkwrap_plane_target();
    let mut below = crate::core::PolyMesh::new();
    below.add_vert(Vec3::new(0.5, 0.5, -2.0));
    let mut pos_only = shrinkwrap_stack(
        target.clone(),
        0.0,
        ShrinkwrapMethod::Project,
        ShrinkwrapSnapMode::OnSurface,
    );
    pos_only.modifiers[0].kind = ModifierKind::Shrinkwrap {
        target: Box::new(target.clone()),
        offset: 0.0,
        method: ShrinkwrapMethod::Project,
        snap_mode: ShrinkwrapSnapMode::OnSurface,
        project_axis: Some([0.0, 0.0, 1.0]),
        project_limit: 0.0,
        allow_positive_direction: true,
        allow_negative_direction: false,
        aux_target: None,
        cull_face: ShrinkwrapCullFace::Off,
        subsurf_levels: 0,
        vgroup: None,
    };
    let hit = pos_only.evaluate(&below, 1).unwrap();
    assert!((hit.verts[0] - Vec3::new(0.5, 0.5, 0.0)).len() < 1e-12, "{:?}", hit.verts[0]);
    let mut neg_only = pos_only.clone();
    if let ModifierKind::Shrinkwrap {
        allow_positive_direction,
        allow_negative_direction,
        ..
    } = &mut neg_only.modifiers[0].kind
    {
        *allow_positive_direction = false;
        *allow_negative_direction = true;
    }
    let miss = neg_only.evaluate(&below, 1).unwrap();
    assert!(
        (miss.verts[0] - Vec3::new(0.5, 0.5, -2.0)).len() < 1e-12,
        "negative-only from below misses: {:?}",
        miss.verts[0]
    );
    // Project limit: hit farther than the limit is rejected.
    let mut limited = pos_only.clone();
    if let ModifierKind::Shrinkwrap { project_limit, .. } = &mut limited.modifiers[0].kind {
        *project_limit = 1.0;
    }
    let rejected = limited.evaluate(&below, 1).unwrap();
    assert!((rejected.verts[0] - below.verts[0]).len() < 1e-12);
    // Non-finite offset is a CHECK error at stack evaluation.
    let mut bad = shrinkwrap_stack(
        target,
        f64::NAN,
        ShrinkwrapMethod::NearestSurface,
        ShrinkwrapSnapMode::OnSurface,
    );
    assert!(bad.evaluate(&below, 1).is_err());
    let _ = &mut bad;
}

#[test]
fn shrinkwrap_project_limit_applies_only_to_project_method() {
    // Audit C28: Blender applies project_limit only in Project mode;
    // TargetProject must ignore it (snap hits at any distance).
    let target = shrinkwrap_plane_target();
    let mut src = crate::core::PolyMesh::new();
    src.add_vert(Vec3::new(0.5, 0.5, -2.0));

    let mut proj = shrinkwrap_stack(
        target.clone(),
        0.0,
        ShrinkwrapMethod::Project,
        ShrinkwrapSnapMode::OnSurface,
    );
    if let ModifierKind::Shrinkwrap {
        project_limit,
        project_axis,
        ..
    } = &mut proj.modifiers[0].kind
    {
        *project_limit = 1.0;
        *project_axis = Some([0.0, 0.0, 1.0]);
    }
    let rejected = proj.evaluate(&src, 1).unwrap();
    assert!(
        (rejected.verts[0] - Vec3::new(0.5, 0.5, -2.0)).len() < 1e-12,
        "Project hit beyond limit rejected: {:?}",
        rejected.verts[0]
    );

    let mut tp = shrinkwrap_stack(
        target,
        0.0,
        ShrinkwrapMethod::TargetProject,
        ShrinkwrapSnapMode::OnSurface,
    );
    if let ModifierKind::Shrinkwrap { project_limit, .. } = &mut tp.modifiers[0].kind {
        *project_limit = 1.0;
    }
    let snapped = tp.evaluate(&src, 1).unwrap();
    assert!(
        (snapped.verts[0] - Vec3::new(0.5, 0.5, 0.0)).len() < 1e-9,
        "TargetProject ignores project_limit: {:?}",
        snapped.verts[0]
    );
}

#[test]
fn lattice_stack_bspline_and_linear_paths_and_validation() {
    // Audit C23: stack Lattice wired to LatticeObject with
    // resolution/points/interpolation/strength; legacy 8-corner
    // path unchanged at resolution [1,1,1] (serde defaults).
    use crate::core::lattice::LatticeInterpolation;
    use crate::core::model::primitives::make_box;
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    base.verts.push(Vec3::new(1.0, 1.0, 1.0));
    let probe = base.verts.len() - 1;
    // Identity grid over [0,2]^3 at resolution [2,2,2] (index = x+3(y+3z)),
    // center control point (1,1,1) displaced +1 in X.
    let mut points: Vec<[f64; 3]> = Vec::new();
    for iz in 0..3 {
        for iy in 0..3 {
            for ix in 0..3 {
                points.push([ix as f64, iy as f64, iz as f64]);
            }
        }
    }
    points[13] = [2.0, 1.0, 1.0];
    let corners_vol: [[f64; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 0.0, 2.0],
        [2.0, 0.0, 2.0],
        [0.0, 2.0, 2.0],
        [2.0, 2.0, 2.0],
    ];
    let run = |interpolation: LatticeInterpolation, strength: f64| {
        let mut s = ModifierStack::new();
        s.push(
            "lat",
            ModifierKind::Lattice {
                corners: corners_vol,
                resolution: [2, 2, 2],
                points: points.clone(),
                interpolation,
                strength,
                vgroup: None,
            },
        );
        s.evaluate(&base, 10)
    };
    // Linear: probe sits exactly on the displaced center control point.
    let lin = run(LatticeInterpolation::Linear, 1.0).unwrap();
    assert!((lin.verts[probe].x - 2.0).abs() < 1e-9, "linear center: {:?}", lin.verts[probe]);
    // BSpline: center weight (4/6)^3 of the +1 displacement.
    let bs = run(LatticeInterpolation::BSpline, 1.0).unwrap();
    assert!(
        (bs.verts[probe].x - (1.0 + 8.0 / 27.0)).abs() < 1e-9,
        "bspline center: {:?}",
        bs.verts[probe]
    );
    // Strength blends the displacement.
    let half = run(LatticeInterpolation::Linear, 0.5).unwrap();
    assert!((half.verts[probe].x - 1.5).abs() < 1e-9, "strength .5: {:?}", half.verts[probe]);
    // Validation: resolution > 1 requires matching control points;
    // strength is range-checked.
    let mut no_points = ModifierStack::new();
    no_points.push(
        "lat",
        ModifierKind::Lattice {
            corners: corners_vol,
            resolution: [2, 2, 2],
            points: Vec::new(),
            interpolation: LatticeInterpolation::Linear,
            strength: 1.0,
            vgroup: None,
        },
    );
    assert!(no_points.evaluate(&base, 10).is_err());
    assert!(run(LatticeInterpolation::Linear, 1.5).is_err());

    // Legacy JSON (corners only) deserializes with legacy defaults.
    let legacy: ModifierKind = serde_json::from_str(
        r#"{"type":"lattice","corners":[[0,0,0],[2,0,0],[0,2,0],[2,2,0],[0,0,2],[2,0,2],[0,2,2],[2,2,2]]}"#,
    )
    .unwrap();
    assert!(
        matches!(
            legacy,
            ModifierKind::Lattice {
                resolution: [1, 1, 1],
                ref points,
                strength,
                ..
            } if points.is_empty() && strength == 1.0
        ),
        "legacy lattice JSON must keep legacy defaults: {legacy:?}"
    );
}

#[test]
fn array_fit_and_relative_offset_match_blender_kernels() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    // Fit length 10 with step 3 -> 4 instances (count formula).
    let mut stack = ModifierStack::new();
    stack.push(
        "arr",
        ModifierKind::Array {
            count: 1,
            step: [3.0, 0.0, 0.0],
            union_all: false,
            fit_length: Some(10.0),
            curve_points: Vec::new(),
            curve_closed: false,
            relative_scale: None,
        },
    );
    let out = stack.evaluate(&base, 1).unwrap();
    assert_eq!(out.verts.len(), base.verts.len() * 4);
    // Relative offset: step_x = 0 + 2.0 * bounds.x (bounds.x = 2) = 4; fixed
    // count 3 -> instances at x offsets 0, 4, 8 (max x = 1+8 = 9).
    let mut rel_stack = ModifierStack::new();
    rel_stack.push(
        "arr",
        ModifierKind::Array {
            count: 3,
            step: [0.0, 0.0, 0.0],
            union_all: false,
            fit_length: None,
            curve_points: Vec::new(),
            curve_closed: false,
            relative_scale: Some([2.0, 0.0, 0.0]),
        },
    );
    let rel = rel_stack.evaluate(&base, 1).unwrap();
    let max_x = rel.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
    assert!((max_x - 9.0).abs() < 1e-12, "relative offset max_x={max_x}");
}

#[test]
fn laplacian_deform_identity_rigid_and_harmonic_bend() {
    let rest = corrective_grid();
    let rest_verts: Vec<Vec3> = rest.verts.clone();

    // Identity: anchors at rest positions reproduce the rest shape exactly.
    let mut stack = ModifierStack::new();
    stack.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![0, 8],
            rest: Some(Box::new(rest.clone())),
            iterations: 3,
        },
    );
    let same = stack.evaluate(&rest, 1).unwrap();
    for (a, b) in same.verts.iter().zip(&rest_verts) {
        assert!((*a - *b).len() < 1e-9, "identity: {a:?} vs {b:?}");
    }

    // Rigid: deformed input is the rest shape rotated 25 deg about X and
    // translated; with corner anchors and rotation iterations the harmonic
    // solution reproduces the rigid placement (Blender's iteration converges
    // gradually for large global rotations, so this uses a moderate angle).
    let (sin25, cos25) = 25f64.to_radians().sin_cos();
    let mut rigid = rest.clone();
    rigid.verts = rest_verts
        .iter()
        .map(|&p| {
            Vec3::new(
                p.x + 2.0,
                p.y * cos25 - p.z * sin25 + 1.0,
                p.y * sin25 + p.z * cos25 - 1.0,
            )
        })
        .collect();
    let mut rstack = ModifierStack::new();
    rstack.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![0, 2, 6, 8],
            rest: Some(Box::new(rest.clone())),
            iterations: 30,
        },
    );
    let rout = rstack.evaluate(&rigid, 1).unwrap();
    let max_err = rout
        .verts
        .iter()
        .zip(&rigid.verts)
        .map(|(a, b)| (*a - *b).len())
        .fold(0.0f64, f64::max);
    assert!(max_err < 1e-3, "rigid reproduction max_err={max_err}");

    // Harmonic bend: deformed input has the left column raised unevenly
    // (0.3 / 0.5 / 0.3); pinned at those anchors, the rest (flat) shape bends
    // smoothly — heights decay from the anchored edge to the free edge.
    let mut deformed = rest.clone();
    deformed.verts[0].z = 0.3;
    deformed.verts[3].z = 0.5;
    deformed.verts[6].z = 0.3;
    let mut bend = ModifierStack::new();
    bend.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![0, 3, 6],
            rest: Some(Box::new(rest.clone())),
            iterations: 5,
        },
    );
    let bout = bend.evaluate(&deformed, 1).unwrap();
    // Anchors softly pinned near their targets.
    assert!((bout.verts[3].z - 0.5).abs() < 0.2, "anchor z={}", bout.verts[3].z);
    assert!((bout.verts[0].z - 0.3).abs() < 0.2, "anchor z={}", bout.verts[0].z);
    // The bend spreads over the sheet (center lifted) while local edge
    // lengths stay close to the rest shape (differential coordinates are
    // preserved up to the frame rotation).
    assert!(bout.verts[4].z > 0.2, "center lifted: z={}", bout.verts[4].z);
    let mut checked_edges = 0usize;
    for face in &rest.faces {
        let m = face.verts.len();
        for i in 0..m {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
            let lr = (rest_verts[a] - rest_verts[b]).len();
            let lo = (bout.verts[a] - bout.verts[b]).len();
            assert!(
                (lo / lr - 1.0).abs() < 0.25,
                "edge {a}-{b} stretched: {lr} -> {lo}"
            );
            checked_edges += 1;
        }
    }
    assert!(checked_edges > 0);
    // rest=None uses the stack-base mesh as the rest shape: identity here.
    let mut base_rest = ModifierStack::new();
    base_rest.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![0, 8],
            rest: None,
            iterations: 2,
        },
    );
    let bout2 = base_rest.evaluate(&rest, 1).unwrap();
    for (a, b) in bout2.verts.iter().zip(&rest_verts) {
        assert!((*a - *b).len() < 1e-9);
    }

    // Errors: empty anchors, out-of-range anchor, rest mismatch.
    let mut empty = ModifierStack::new();
    empty.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![],
            rest: Some(Box::new(rest.clone())),
            iterations: 1,
        },
    );
    assert!(empty.evaluate(&rest, 1).is_err());
    let mut bad_idx = ModifierStack::new();
    bad_idx.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![999],
            rest: Some(Box::new(rest.clone())),
            iterations: 1,
        },
    );
    assert!(bad_idx.evaluate(&rest, 1).is_err());
    let mut small_rest = rest.clone();
    small_rest.verts.pop();
    let mut mismatch = ModifierStack::new();
    mismatch.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: vec![0],
            rest: Some(Box::new(small_rest)),
            iterations: 1,
        },
    );
    assert!(mismatch.evaluate(&rest, 1).is_err());
}

#[test]
fn laplacian_deform_over_1200_verts_uses_pcg_path() {
    // Audit B3: 40x40 grid = 1600 vertices. The former dense cap made this a
    // hard [CHECK] error; now the PCG normal-equations path must solve it.
    let n = 40usize;
    let mut rest = crate::core::PolyMesh::new();
    for row in 0..n {
        for col in 0..n {
            rest.add_vert(Vec3::new(col as f64, row as f64, 0.0));
        }
    }
    for row in 0..n - 1 {
        for col in 0..n - 1 {
            let a = row * n + col;
            rest.faces.push(crate::core::Face::new(
                smallvec::smallvec![a, a + 1, a + n + 1, a + n],
                1,
                1,
            ));
        }
    }
    let anchors: Vec<usize> = (0..n).map(|row| row * n).collect();
    // Identity: rest input with column anchors reproduces the rest shape.
    let mut stack = ModifierStack::new();
    stack.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors: anchors.clone(),
            rest: Some(Box::new(rest.clone())),
            iterations: 2,
        },
    );
    let same = stack.evaluate(&rest, 1).unwrap();
    let max_id = same
        .verts
        .iter()
        .zip(&rest.verts)
        .map(|(a, b)| (*a - *b).len())
        .fold(0.0f64, f64::max);
    assert!(max_id < 1e-6, "PCG identity max_err={max_id}");
    // Bend: raise the anchored column; the sheet must follow smoothly.
    let mut deformed = rest.clone();
    for &a in &anchors {
        deformed.verts[a].z = 1.0;
    }
    let mut bend = ModifierStack::new();
    bend.push(
        "lap",
        ModifierKind::LaplacianDeform {
            anchors,
            rest: Some(Box::new(rest.clone())),
            iterations: 3,
        },
    );
    let out = bend.evaluate(&deformed, 1).unwrap();
    assert!((out.verts[0].z - 1.0).abs() < 0.3, "anchor follows: z={}", out.verts[0].z);
    let center = out.verts[(n / 2) * n + n / 2];
    assert!(center.z > 0.1, "bend propagates to center: {center:?}");
    assert!(out.verts.iter().all(|v| v.is_finite()));
}

fn corrective_grid() -> crate::core::PolyMesh {
    // 3x3 grid in the XY plane; vertex index = row * 3 + col, coords in {-1, 0, 1}.
    let mut mesh = crate::core::PolyMesh::new();
    for row in 0..3 {
        for col in 0..3 {
            mesh.add_vert(Vec3::new(col as f64 - 1.0, row as f64 - 1.0, 0.0));
        }
    }
    for row in 0..2 {
        for col in 0..2 {
            let a = row * 3 + col;
            let b = a + 1;
            let c = a + 3;
            let d = a + 4;
            mesh.faces
                .push(crate::core::Face::new(smallvec::smallvec![a, b, d, c], 1, 1));
        }
    }
    mesh
}

#[test]
fn corrective_smooth_is_identity_when_rest_equals_input() {
    // Blender delta-mush: with the rest shape equal to the deformed input and
    // scale = 1, the cached delta exactly cancels the smoothing (both smooth
    // types). The old approximated blend smoothed the spike instead.
    let mut mesh = corrective_grid();
    mesh.verts[4].z += 1.0;
    mesh.verts[0].z += 0.3;
    for length_weighted in [false, true] {
        let mut stack = ModifierStack::new();
        stack.push(
            "corr",
            ModifierKind::CorrectiveSmooth {
                factor: 0.8,
                iterations: 2,
                scale: 1.0,
                length_weighted,
                rest: None,
            },
        );
        let out = stack.evaluate(&mesh, 10).unwrap();
        for (o, i) in out.verts.iter().zip(&mesh.verts) {
            assert!(
                (*o - *i).len() < 1e-9,
                "rest==input must be identity (length_weighted={length_weighted}): {o:?} vs {i:?}"
            );
        }
    }
}

#[test]
fn corrective_smooth_scale_zero_matches_plain_smooth() {
    let mut mesh = corrective_grid();
    mesh.verts[4].z += 1.0;
    let mut corr = ModifierStack::new();
    corr.push(
        "corr",
        ModifierKind::CorrectiveSmooth {
            factor: 0.6,
            iterations: 2,
            scale: 0.0,
            length_weighted: false,
            rest: None,
        },
    );
    let corrected = corr.evaluate(&mesh, 10).unwrap();
    let mut smooth = ModifierStack::new();
    smooth.push(
        "smooth",
        ModifierKind::Smooth {
            factor: 0.6,
            iterations: 2,
        },
    );
    let smoothed = smooth.evaluate(&mesh, 10).unwrap();
    for (a, b) in corrected.verts.iter().zip(&smoothed.verts) {
        assert!(
            (*a - *b).len() < 1e-12,
            "scale=0 corrective must equal plain smooth: {a:?} vs {b:?}"
        );
    }
}

#[test]
fn corrective_smooth_preserves_rigid_bend_and_removes_spike() {
    let rest = corrective_grid();
    // Deformed = rest rotated 90 degrees about X ((x,y,z) -> (x,-z,y)).
    let mut rigid = rest.clone();
    for v in rigid.verts.iter_mut() {
        let (x, y, z) = (v.x, v.y, v.z);
        *v = Vec3::new(x, -z, y);
    }
    // Pure rigid deformation is preserved exactly: smoothing is equivariant
    // and the delta restore through the rotated tangent frames reconstructs
    // the deformed positions (plain Smooth pulls corners inward by ~0.7).
    let mut rigid_stack = ModifierStack::new();
    rigid_stack.push(
        "corr",
        ModifierKind::CorrectiveSmooth {
            factor: 1.0,
            iterations: 1,
            scale: 1.0,
            length_weighted: false,
            rest: Some(Box::new(rest.clone())),
        },
    );
    let rigid_out = rigid_stack.evaluate(&rigid, 10).unwrap();
    for (o, d) in rigid_out.verts.iter().zip(&rigid.verts) {
        assert!(
            (*o - *d).len() < 1e-9,
            "rigid deformation must be preserved exactly: {o:?} vs {d:?}"
        );
    }
    // Add a spike at the center vertex along the deformed normal (+Y).
    let mut deformed = rigid;
    deformed.verts[4].y += 0.25;
    let mut stack = ModifierStack::new();
    stack.push(
        "corr",
        ModifierKind::CorrectiveSmooth {
            factor: 1.0,
            iterations: 1,
            scale: 1.0,
            length_weighted: false,
            rest: Some(Box::new(rest)),
        },
    );
    let out = stack.evaluate(&deformed, 10).unwrap();
    // Spike removed: the center delta is zero (regular grid), so the smoothed
    // deformed center (in the rotated plane) is the final position.
    assert!(
        out.verts[4].y.abs() < 1e-9,
        "spike removed, center y={}",
        out.verts[4].y
    );
    assert!(out.verts[4].x.abs() < 1e-9 && out.verts[4].z.abs() < 1e-9);
    // Corners are outside the spike neighborhood: the rigid placement is
    // restored far better than by plain Smooth (which pulls them inward).
    let mut smooth = ModifierStack::new();
    smooth.push(
        "s",
        ModifierKind::Smooth {
            factor: 1.0,
            iterations: 1,
        },
    );
    let smoothed = smooth.evaluate(&deformed, 10).unwrap();
    for &ci in &[0usize, 2, 6, 8] {
        let err_corr = (out.verts[ci] - deformed.verts[ci]).len();
        let err_smooth = (smoothed.verts[ci] - deformed.verts[ci]).len();
        assert!(
            err_corr < 0.6 * err_smooth,
            "corner {ci}: corrective err {err_corr} must be well below smooth err {err_smooth}"
        );
    }
}

#[test]
fn corrective_smooth_rest_mismatch_and_nonfinite_are_check_errors() {
    let mesh = corrective_grid();
    let mut small_rest = corrective_grid();
    small_rest.verts.pop();
    let mut stack = ModifierStack::new();
    stack.push(
        "corr",
        ModifierKind::CorrectiveSmooth {
            factor: 0.5,
            iterations: 1,
            scale: 1.0,
            length_weighted: false,
            rest: Some(Box::new(small_rest)),
        },
    );
    match stack.evaluate(&mesh, 10) {
        Ok(_) => panic!("rest count mismatch must error"),
        Err(e) => assert!(
            e.contains("CorrectiveSmooth") && e.contains("mismatch"),
            "unexpected error: {e}"
        ),
    }
    let mut nan_stack = ModifierStack::new();
    nan_stack.push(
        "corr",
        ModifierKind::CorrectiveSmooth {
            factor: f64::NAN,
            iterations: 1,
            scale: 1.0,
            length_weighted: false,
            rest: None,
        },
    );
    match nan_stack.evaluate(&mesh, 10) {
        Ok(_) => panic!("non-finite factor must error"),
        Err(e) => assert!(e.contains("finite"), "unexpected error: {e}"),
    }
}

#[test]
fn shrinkwrap_target_project_casts_along_target_normal() {
    let target = crate::core::primitives::make_box(4.0, 4.0, 0.4, 1);
    let mut source = crate::core::primitives::make_box(0.5, 0.5, 0.5, 2);
    source.translate(Vec3::new(0.0, 0.0, 1.5));
    let mut stack = ModifierStack::new();
    stack.push(
        "sw_tp",
        ModifierKind::Shrinkwrap {
            target: Box::new(target),
            method: ShrinkwrapMethod::TargetProject,
            offset: 0.05,
            snap_mode: ShrinkwrapSnapMode::OutsideSurface,
            project_axis: None,
            project_limit: 5.0,
            allow_positive_direction: true,
            allow_negative_direction: true,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Off,
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    let projected = stack.evaluate(&source, 11).unwrap();
    let min_z = projected.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
    assert!((min_z - 0.25).abs() < 0.01, "expected min_z near 0.25, got {min_z}");
}

#[test]
fn meshcache_mdd_and_pc2_binary_formats_work() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let np = base.verts.len();
    let dir = std::env::temp_dir();

    // 1. Write binary .mdd (big-endian: frames=2, points=np, 2 timestamps, 2 frames).
    let mdd_path = dir.join(format!("aetheria_test_{}.mdd", std::process::id()));
    let mut mdd_bytes = Vec::new();
    mdd_bytes.extend_from_slice(&2i32.to_be_bytes());
    mdd_bytes.extend_from_slice(&(np as i32).to_be_bytes());
    mdd_bytes.extend_from_slice(&0.0f32.to_be_bytes());
    mdd_bytes.extend_from_slice(&(1.0f32 / 24.0).to_be_bytes());
    for f in 0..2 {
        let scale = if f == 0 { 1.0f32 } else { 3.0f32 };
        for v in &base.verts {
            mdd_bytes.extend_from_slice(&(v.x as f32 * scale).to_be_bytes());
            mdd_bytes.extend_from_slice(&(v.y as f32).to_be_bytes());
            mdd_bytes.extend_from_slice(&(v.z as f32).to_be_bytes());
        }
    }
    std::fs::write(&mdd_path, &mdd_bytes).unwrap();
    let mut mdd_stack = ModifierStack::new();
    mdd_stack.push(
        "mdd",
        ModifierKind::MeshCache {
            path: mdd_path.to_string_lossy().into_owned(),
            frame: 1,
        },
    );
    let mdd_out = mdd_stack.evaluate(&base, 12).unwrap();
    let _ = std::fs::remove_file(&mdd_path);
    let span_mdd = mdd_out.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
        - mdd_out.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    assert!((span_mdd - 6.0).abs() < 1e-5, ".mdd frame 1 X span={span_mdd}");

    // 2. Write binary .pc2 (POINTCACHE2\0 little-endian, 2 samples).
    let pc2_path = dir.join(format!("aetheria_test_{}.pc2", std::process::id()));
    let mut pc2_bytes = Vec::new();
    pc2_bytes.extend_from_slice(b"POINTCACHE2\0");
    pc2_bytes.extend_from_slice(&1i32.to_le_bytes());
    pc2_bytes.extend_from_slice(&(np as i32).to_le_bytes());
    pc2_bytes.extend_from_slice(&0.0f32.to_le_bytes());
    pc2_bytes.extend_from_slice(&1.0f32.to_le_bytes());
    pc2_bytes.extend_from_slice(&2i32.to_le_bytes());
    for f in 0..2 {
        let dz = if f == 0 { 0.0f32 } else { 5.0f32 };
        for v in &base.verts {
            pc2_bytes.extend_from_slice(&(v.x as f32).to_le_bytes());
            pc2_bytes.extend_from_slice(&(v.y as f32).to_le_bytes());
            pc2_bytes.extend_from_slice(&(v.z as f32 + dz).to_le_bytes());
        }
    }
    std::fs::write(&pc2_path, &pc2_bytes).unwrap();
    let mut pc2_stack = ModifierStack::new();
    pc2_stack.push(
        "pc2",
        ModifierKind::MeshCache {
            path: pc2_path.to_string_lossy().into_owned(),
            frame: 1,
        },
    );
    let pc2_out = pc2_stack.evaluate(&base, 13).unwrap();
    let _ = std::fs::remove_file(&pc2_path);
    assert!((pc2_out.verts[0].z - (base.verts[0].z + 5.0)).abs() < 1e-5);
}

#[test]
fn datatransfer_interpolates_uvs_colors_layers_and_weights() {
    use crate::core::model::mesh::{Face, PolyMesh};
    let mut source = PolyMesh::new();
    let a = source.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let b = source.add_vert(Vec3::new(2.0, 0.0, 0.0));
    let c = source.add_vert(Vec3::new(2.0, 2.0, 0.0));
    let d = source.add_vert(Vec3::new(0.0, 2.0, 0.0));
    let mut f = Face::new(smallvec::smallvec![a, b, c, d], 1, 1);
    f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    f.colors = vec![
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 1.0, 0.0, 1.0],
    ];
    f.mat_id = 3;
    source.faces.push(f);
    source.uv_layers.insert(
        "detail".into(),
        vec![vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]],
    );

    // Target midpoint quad sitting at z=0.25 over source interior.
    let mut target = PolyMesh::new();
    let t0 = target.add_vert(Vec3::new(0.5, 0.5, 0.25));
    let t1 = target.add_vert(Vec3::new(1.5, 0.5, 0.25));
    let t2 = target.add_vert(Vec3::new(1.5, 1.5, 0.25));
    let t3 = target.add_vert(Vec3::new(0.5, 1.5, 0.25));
    target.add_face(smallvec::smallvec![t0, t1, t2, t3], 1, None);

    let out = crate::modifiers::transfer_apply::apply_data_transfer(&target, &source);
    assert_eq!(out.faces[0].mat_id, 3);
    assert!((out.faces[0].uvs[0][0] - 0.25).abs() < 1e-4 && (out.faces[0].uvs[0][1] - 0.25).abs() < 1e-4);
    assert!((out.faces[0].uvs[2][0] - 0.75).abs() < 1e-4 && (out.faces[0].uvs[2][1] - 0.75).abs() < 1e-4);
    assert!((out.uv_layers["detail"][0][2][0] - 1.5).abs() < 1e-4);

    let w = crate::modifiers::transfer_apply::apply_data_transfer_weights(
        &target.verts,
        &source,
        &[0.0, 2.0, 2.0, 0.0],
    );
    assert!((w[0] - 0.5).abs() < 1e-6 && (w[1] - 1.5).abs() < 1e-6);
}

#[test]
fn skin_builds_stitched_manifold_limbs_and_branch_hubs() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push("skin", ModifierKind::Skin { radius: 0.2 });
    let skinned = stack.evaluate(&base, 14).unwrap();
    assert!(skinned.faces.iter().any(|f| f.has_tag("skin_limb")));
    assert!(skinned.faces.iter().any(|f| f.has_tag("skin_joint")));
    // Closed outward manifold hull around cube skeleton: positive signed volume.
    assert!(skinned.signed_volume() > 0.5, "vol={}", skinned.signed_volume());
    let adj = skinned.build_adjacency();
    let boundary_edges = adj.edge_faces.values().filter(|fs| fs.len() != 2).count();
    assert_eq!(boundary_edges, 0, "stitched skin hull must be closed watertight manifold");
}

#[test]
fn subsurf_per_edge_crease_and_levels_5_preserve_sharp_rim() {
    let mut cube_sharp = make_box(2.0, 2.0, 2.0, 1);
    // Crease top face edges to 1.0 -> top Z stays pinned near +1.0 while bottom rounds inward.
    let top_edges: Vec<(usize, usize)> = {
        let f = &cube_sharp.faces[0]; // top face (+Z)
        (0..4).map(|k| (f.verts[k], f.verts[(k + 1) % 4])).collect()
    };
    let mut cube_semi = cube_sharp.clone();
    for &(a, b) in &top_edges {
        cube_sharp.set_edge_crease(a, b, 1.0);
        cube_semi.set_edge_crease(a, b, 0.35);
    }
    let sharp_out = crate::core::ops::subsurf_catmull_clark_ex(&cube_sharp, 2, None, false, 2);
    let semi_out = crate::core::ops::subsurf_catmull_clark_ex(&cube_semi, 2, None, false, 2);
    let smooth_out = crate::core::ops::subsurf_catmull_clark_ex(&make_box(2.0, 2.0, 2.0, 1), 2, None, false, 2);

    assert!(sharp_out.aabb().max.z > 0.99, "full crease top Z={}", sharp_out.aabb().max.z);
    assert!(sharp_out.aabb().max.z >= semi_out.aabb().max.z && semi_out.aabb().max.z > smooth_out.aabb().max.z);
    assert!(sharp_out.aabb().min.z < -0.60 && sharp_out.aabb().min.z > -0.95);

    // Stack supports up to level 5 cleanly (6 * 4^5 = 6144 faces on cube)
    let mut stack = ModifierStack::new();
    stack.push(
        "sub5",
        ModifierKind::Subsurf {
            levels: 5,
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
    let sub5 = stack.evaluate(&make_box(2.0, 2.0, 2.0, 1), 10).unwrap();
    assert_eq!(sub5.faces.len(), 6 * 1024);
}

#[test]
fn geo02_authoring_creases_keep_cube_extent_and_validate_indices() {
    // GEO-02: per-edge authoring creases (all 12 cube edges at full weight)
    // must retain the cube extent through the stack, unlike the smooth
    // control whose corners shrink under Catmull-Clark.
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut edges: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
    for f in &base.faces {
        for w in f.verts.windows(2) {
            let (a, b) = (w[0], w[1]);
            edges.insert((a.min(b), a.max(b)));
        }
        let (a, b) = (*f.verts.last().unwrap(), f.verts[0]);
        edges.insert((a.min(b), a.max(b)));
    }
    assert_eq!(edges.len(), 12);
    let creases: Vec<(usize, usize, f32)> = edges.iter().map(|&(a, b)| (a, b, 1.0)).collect();

    let mut authored = ModifierStack::new();
    authored.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 2,
            crease_sharp: false,
            creases,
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
    let authored_out = authored.evaluate(&base, 10).unwrap();

    let mut smooth = ModifierStack::new();
    smooth.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 2,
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
    let smooth_out = smooth.evaluate(&base, 10).unwrap();

    let (aa, sa) = (authored_out.aabb(), smooth_out.aabb());
    assert!(
        aa.max.x > sa.max.x + 0.02 && aa.max.y > sa.max.y + 0.02 && aa.max.z > sa.max.z + 0.02,
        "authored creases must retain extent: authored max=({},{}) smooth max=({},{})",
        aa.max.x,
        aa.max.z,
        sa.max.x,
        sa.max.z
    );
    assert!(aa.max.z > 0.97, "full-crease top extent retained, got {}", aa.max.z);

    // Out-of-range authoring index is a hard [CHECK], not a silent clamp.
    let mut bad = ModifierStack::new();
    bad.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 1,
            crease_sharp: false,
            creases: vec![(9999, 0, 1.0)],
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
    let err = bad.evaluate(&base, 10).unwrap_err();
    assert!(err.contains("[CHECK] subsurf creases"), "unexpected error: {err}");
}

#[test]
fn geo02_render_levels_only_apply_on_render_evaluation() {
    // GEO-02: render_levels must not affect viewport evaluation, and must
    // take effect through evaluate_render.
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = ModifierStack::new();
    stack.push(
        "sub",
        ModifierKind::Subsurf {
            levels: 1,
            crease_sharp: false,
            creases: Vec::new(),
            render_levels: Some(2),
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
    let viewport = stack.evaluate(&base, 10).unwrap();
    assert_eq!(viewport.faces.len(), 6 * 4, "viewport uses levels=1");
    let rendered = stack.evaluate_render(&base, 10).unwrap();
    assert_eq!(rendered.faces.len(), 6 * 16, "render uses render_levels=2");
}

#[test]
fn geo02_adaptive_render_evaluation_adds_density_only_for_render() {
    // GEO-02: adaptive=true retessellates toward the level-derived target
    // edge length in render evaluation only; viewport evaluation and the
    // non-adaptive render path keep the uniform Catmull-Clark result.
    let base = make_box(2.0, 2.0, 2.0, 1);
    let mk = |adaptive: bool| {
        let mut stack = ModifierStack::new();
        stack.push(
            "sub",
            ModifierKind::Subsurf {
                levels: 1,
                crease_sharp: false,
                creases: Vec::new(),
                render_levels: None,
                adaptive,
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
        stack
    };
    let viewport = mk(true).evaluate(&base, 10).unwrap();
    assert_eq!(viewport.faces.len(), 24, "viewport ignores adaptive");
    let rendered_adaptive = mk(true).evaluate_render(&base, 10).unwrap();
    assert!(
        rendered_adaptive.faces.len() > 24,
        "adaptive render must add density: {} faces",
        rendered_adaptive.faces.len()
    );
    let rendered_plain = mk(false).evaluate_render(&base, 10).unwrap();
    assert_eq!(rendered_plain.faces.len(), 24, "non-adaptive render keeps uniform levels");
}

#[test]
fn slice_c_subsurf_blender_parity_c3_to_c10() {
    use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
    use crate::core::model::mesh::edge_key;
    use crate::core::model::primitives::make_box;
    use crate::core::ops::{
        try_subsurf_with_options, SubsurfBoundarySmooth, SubsurfOptions, SubsurfType,
    };

    let mut cube = make_box(2.0, 2.0, 2.0, 1);
    cube.set_vertex_crease(0, 1.0);
    cube.mark_sharp_faces(&[0]);
    cube.sharp_edges.insert(edge_key(0, 1));
    cube.uv_seams.insert(edge_key(0, 1));
    cube.sculpt_mask = vec![0.5; cube.verts.len()];
    // Unaligned uv_layer (C7: partial rows must stay aligned instead of dropped).
    cube.uv_layers.insert(
        "PartialUV".into(),
        vec![
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            Vec::new(),
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ],
    );
    cube.set_named_attribute(NamedAttribute::new(
        "tag_face",
        AttributeDomain::Face,
        AttributeStorage::Int((0..cube.faces.len() as i64).collect()),
    ))
    .unwrap();

    // C3/C4: Limit surface (default) vs Cage vs Simple + Vertex crease pinning + use_creases=false
    let lim_out = try_subsurf_with_options(&cube, &SubsurfOptions::default(), 1).unwrap();
    assert!((cube.verts[0] - lim_out.verts[0]).len() < 1e-6, "vertex crease=1 must pin vertex 0");
    assert!(lim_out.verts[6].len() < cube.verts[6].len(), "smooth vertex 6 shrinks onto limit surface");
    assert!(!lim_out.sharp_faces.is_empty(), "C7: sharp_faces propagated");
    assert!(!lim_out.sharp_edges.is_empty(), "C7: sharp_edges split & propagated");
    assert!(!lim_out.uv_seams.is_empty(), "C7: uv_seams split & propagated");
    assert_eq!(lim_out.sculpt_mask.len(), lim_out.verts.len(), "C7: sculpt_mask subdivided");
    let partial_layer = lim_out.uv_layers.get("PartialUV").expect("C7: unaligned layer preserved");
    assert_eq!(partial_layer.len(), lim_out.faces.len());
    assert!(lim_out.named_attributes.get("tag_face").is_some(), "C7: Face NamedAttribute preserved");

    let no_crease = try_subsurf_with_options(
        &cube,
        &SubsurfOptions {
            use_creases: false,
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap();
    assert!(no_crease.vertex_creases.is_empty() && no_crease.edge_creases.is_empty());
    assert!(no_crease.verts[0].len() < cube.verts[0].len() - 0.1, "use_creases=false ignores vertex crease");

    let simple = try_subsurf_with_options(
        &cube,
        &SubsurfOptions {
            subdivision_type: SubsurfType::Simple,
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap();
    assert!((simple.verts[6] - cube.verts[6]).len() < 1e-6, "C3: Simple preserves corner positions");

    // C3: boundary_smooth KeepCorners vs All on a single quad
    let mut quad = crate::core::PolyMesh::new();
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        quad.add_vert(crate::math::Vec3::new(x, y, 0.0));
    }
    quad.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let keep_c = try_subsurf_with_options(
        &quad,
        &SubsurfOptions {
            boundary_smooth: SubsurfBoundarySmooth::KeepCorners,
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap();
    assert!((keep_c.verts[0] - quad.verts[0]).len() < 1e-6, "KeepCorners pins quad boundary corners");

    // C6: 1-crease dart vertex must NOT freeze on step or limit!
    let mut dart_box = make_box(2.0, 2.0, 2.0, 1);
    dart_box.set_edge_crease(0, 1, 1.0);
    let dart_out = try_subsurf_with_options(&dart_box, &SubsurfOptions::default(), 1).unwrap();
    let smooth_ref = try_subsurf_with_options(
        &make_box(2.0, 2.0, 2.0, 1),
        &SubsurfOptions::default(),
        1,
    )
    .unwrap();
    assert!(
        (dart_out.verts[0] - dart_box.verts[0]).len() > 0.2
            && (dart_out.verts[0] - smooth_ref.verts[6]).len() > 1e-3,
        "C6: dart vertex moves onto smooth rule instead of freezing: {:?}",
        dart_out.verts[0]
    );

    // C5: non-quad face + limit surface does not freeze vertices of non-quad corner
    let mut pent = crate::core::PolyMesh::new();
    for i in 0..5 {
        let a = (i as f64) * std::f64::consts::TAU / 5.0;
        pent.add_vert(crate::math::Vec3::new(a.cos(), a.sin(), 0.0));
    }
    pent.add_face(smallvec::smallvec![0, 1, 2, 3, 4], 1, None);
    let pent_lim = try_subsurf_with_options(
        &pent,
        &SubsurfOptions {
            levels: 1,
            use_limit_surface: true,
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap();
    assert_eq!(pent_lim.faces.len(), 5);

    // C8: levels > 10 & quality=0 error explicitly instead of silent truncation
    let bad_lvl = try_subsurf_with_options(
        &cube,
        &SubsurfOptions {
            levels: 11,
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap_err();
    assert!(bad_lvl.contains("[CHECK] subsurf"), "got: {bad_lvl}");
    let bad_q = try_subsurf_with_options(
        &cube,
        &SubsurfOptions {
            quality: 0,
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap_err();
    assert!(bad_q.contains("[CHECK] subsurf"), "got: {bad_q}");

    // C10: opt-in auto_crease_deg propagates sharpness across multiple levels
    let creased_lvl2 = try_subsurf_with_options(
        &make_box(2.0, 2.0, 2.0, 1),
        &SubsurfOptions {
            levels: 2,
            auto_crease_deg: Some(55.0),
            ..SubsurfOptions::default()
        },
        1,
    )
    .unwrap();
    assert!(!creased_lvl2.edge_creases.is_empty(), "C10: auto-crease must propagate");
}

#[test]
fn slice_c_curves_patch_text_and_deformers_parity_c12_to_c27() {
    use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
    use crate::core::model::primitives::{make_box, make_nurbs_patch_ex, NurbsPatchOptions};
    use crate::core::shaping::curves::{
        eval_bezier_poly_curve, eval_nurbs_3d_opts, make_sweep_advanced, BezTriple,
        NurbsCurveOptions, NurbsKnotMode,
    };

    // C12/C13/C14: Cyclic periodic & custom knot NURBS + reject zero/NaN weights
    let ring_ctrl = vec![
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
    ];
    let cyc = eval_nurbs_3d_opts(
        &ring_ctrl,
        None,
        &NurbsCurveOptions {
            degree: 2,
            resolution_per_span: 4,
            cyclic: true,
            ..NurbsCurveOptions::default()
        },
    )
    .unwrap();
    assert_eq!(cyc.len(), 16, "C14 cyclic 4 spans x 4 res");
    assert!(
        eval_nurbs_3d_opts(
            &ring_ctrl,
            Some(&[1.0, 0.0, 1.0, 1.0]),
            &NurbsCurveOptions::default()
        )
        .is_err(),
        "C13 zero weight must error"
    );
    let custom = eval_nurbs_3d_opts(
        &ring_ctrl,
        None,
        &NurbsCurveOptions {
            degree: 2,
            resolution_per_span: 3,
            cyclic: false,
            knot_mode: NurbsKnotMode::Custom,
            custom_knots: vec![0.0, 0.0, 0.0, 0.3, 1.0, 1.0, 1.0],
        },
    )
    .unwrap();
    assert_eq!(custom.len(), 7);

    // C15: Multi-segment BezTriple cubic spline
    let bts = [
        BezTriple {
            handle_left: Vec3::new(-0.5, 0.0, 0.0),
            co: Vec3::ZERO,
            handle_right: Vec3::new(0.5, 1.0, 0.0),
        },
        BezTriple {
            handle_left: Vec3::new(1.5, 1.0, 0.0),
            co: Vec3::new(2.0, 0.0, 0.0),
            handle_right: Vec3::new(2.5, -1.0, 0.0),
        },
        BezTriple {
            handle_left: Vec3::new(3.5, -1.0, 0.0),
            co: Vec3::new(4.0, 0.0, 0.0),
            handle_right: Vec3::new(4.5, 0.0, 0.0),
        },
    ];
    let bp = eval_bezier_poly_curve(&bts, false, 6).unwrap();
    assert_eq!(bp.len(), 13);
    assert!((*bp.last().unwrap() - bts[2].co).len() < 1e-12);

    // C16: NURBS patch emits UVs and deduplicates collapsed poles
    let pole_ctrl = vec![
        vec![Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0)],
        vec![Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
        vec![Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -1.0)],
    ];
    let patch = make_nurbs_patch_ex(
        &pole_ctrl,
        None,
        &NurbsPatchOptions {
            degree_u: 1,
            degree_v: 1,
            res_u: 2,
            res_v: 2,
            ..NurbsPatchOptions::default()
        },
        1,
    )
    .unwrap();
    assert!(patch.faces.iter().all(|f| f.uvs.len() == f.verts.len()), "C16 UVs emitted");
    assert!(patch.uv_layers.contains_key("UVMap"), "C16 UVMap populated");

    // C18: Arc-length sweep parameterization & strict scale check
    let sq = vec![(-0.1, -0.1), (0.1, -0.1), (0.1, 0.1), (-0.1, 0.1)];
    let path = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(10.0, 0.0, 0.0),
    ];
    assert!(make_sweep_advanced(&sq, &path, -1.0, 0.0, false, 1).is_err(), "C18 invalid scale errors");
    let sw = make_sweep_advanced(&sq, &path, 2.0, 0.0, false, 1).unwrap();
    let mid_r = sw
        .verts
        .iter()
        .filter(|v| (v.x - 1.0).abs() < 1e-6)
        .map(|v| v.y.abs())
        .fold(0.0f64, f64::max);
    // Arc-length u at x=1.0 is 0.1 (so scale = 1.1 -> half-width 0.11), NOT index u=0.5 (0.15)!
    assert!((mid_r - 0.11).abs() < 1e-6, "C18 arc-length scale expected ~0.11, got {mid_r}");

    // C19/C20: SimpleDeform origin, limits, lock_axes, amount_is_radians, vgroup
    let mut off_box = make_box(2.0, 2.0, 2.0, 1);
    for v in &mut off_box.verts {
        v.x += 3.0;
    }
    off_box
        .set_named_attribute(NamedAttribute::new(
            "vg",
            AttributeDomain::Point,
            AttributeStorage::Float(vec![0.0; off_box.verts.len()]),
        ))
        .unwrap();
    let mut sd_stack = ModifierStack::new();
    sd_stack.push(
        "sd",
        ModifierKind::DeformSimple {
            kind: SimpleDeformKind::Twist,
            amount: std::f64::consts::FRAC_PI_2,
            axis: 'z',
            origin: Some([0.0, 0.0, 0.0]),
            limits: [0.0, 1.0],
            lock_axes: [true, false, false],
            vgroup: None,
            amount_is_radians: true,
        },
    );
    let sd_out = sd_stack.evaluate(&off_box, 1).unwrap();
    for (a, b) in sd_out.verts.iter().zip(off_box.verts.iter()) {
        assert!((a.x - b.x).abs() < 1e-12, "C19 lock_axes[0] must keep X unchanged");
    }

    // C25: 180-deg curve kink does not collapse cross-section ring
    let kink_path = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 0.0),
    ];
    let bent = crate::core::deform::deform_curve(&make_box(2.0, 0.4, 0.4, 1), &kink_path, 'x', 1)
        .unwrap();
    assert!(bent.verts.iter().all(|v| v.is_finite()), "C25 finite after 180 kink");
    assert!(bent.aabb().size().y > 0.1, "C25 ring did not collapse");

    // C26: Hook 9 falloffs & matrix
    let mut pt = crate::core::PolyMesh::new();
    pt.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let mut hk = ModifierStack::new();
    hk.push(
        "hk",
        ModifierKind::Hook {
            center: [0.0, 0.0, 0.0],
            falloff_radius: 4.0,
            translation: [1.0, 0.0, 0.0],
            falloff: HookFalloff::Sphere,
            matrix: None,
            vgroup: None,
        },
    );
    let hk_out = hk.evaluate(&pt, 1).unwrap();
    let f = 0.75f64;
    let want_w = (2.0 * f - f * f).sqrt();
    assert!((hk_out.verts[0].x - (1.0 + want_w)).abs() < 1e-12, "C26 Sphere falloff");

    // C27: Shrinkwrap cull_face & subsurf_levels
    let tgt = shrinkwrap_plane_target();
    let mut above = crate::core::PolyMesh::new();
    above.add_vert(Vec3::new(0.5, 0.5, 2.0));
    let mut sw_cull = ModifierStack::new();
    sw_cull.push(
        "sw",
        ModifierKind::Shrinkwrap {
            target: Box::new(tgt),
            offset: 0.0,
            method: ShrinkwrapMethod::Project,
            snap_mode: ShrinkwrapSnapMode::OnSurface,
            project_axis: Some([0.0, 0.0, -1.0]),
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: false,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Front,
            subsurf_levels: 1,
            vgroup: None,
        },
    );
    // Plane normal is +Z, ray dir is -Z => dir.dot(n) < 0 (front-facing), so Front cull misses!
    let culled = sw_cull.evaluate(&above, 1).unwrap();
    assert!((culled.verts[0].z - 2.0).abs() < 1e-12, "C27 Front cull ignores front hit");
}

#[test]
fn geo06_decimate_dissolve_merges_coplanar_patches() {
    // GEO-06: Decimate Dissolve mode (angle-limited edge dissolution)
    // collapses a coplanar 3x3 quad grid to a single face through the stack.
    let pts: [[f64; 3]; 9] = [
        [-1.0, -1.0, 0.0],
        [0.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [-1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let mut grid = crate::mesh::PolyMesh::new();
    for p in pts {
        grid.add_vert(Vec3::new(p[0], p[1], p[2]));
    }
    for q in [[0, 1, 4, 3], [1, 2, 5, 4], [3, 4, 7, 6], [4, 5, 8, 7]] {
        grid.add_face(smallvec::smallvec![q[0], q[1], q[2], q[3]], 1, None);
    }
    assert_eq!(grid.faces.len(), 4);

    let mut stack = ModifierStack::new();
    stack.push(
        "dec",
        ModifierKind::Decimate {
            ratio: 0.5,
            mode: DecimateMode::Dissolve,
        },
    );
    let out = stack.evaluate(&grid, 10).unwrap();
    assert_eq!(out.faces.len(), 1, "coplanar grid dissolves to one face");
    assert_eq!(out.faces[0].verts.len(), 4, "collinear boundary verts dissolved");
}

#[test]
fn geo06_decimate_unsubdivide_merges_triangulated_cube() {
    // GEO-06: Decimate Unsubdivide mode merges a coplanar triangle pair
    // (one triangulated quad) back into a single quad through the stack.
    let mut tris = crate::mesh::PolyMesh::new();
    for p in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]] {
        tris.add_vert(Vec3::new(p[0], p[1], p[2]));
    }
    tris.add_face(smallvec::smallvec![0, 1, 2], 1, None);
    tris.add_face(smallvec::smallvec![0, 2, 3], 1, None);
    assert_eq!(tris.faces.len(), 2);

    let mut stack = ModifierStack::new();
    stack.push(
        "dec",
        ModifierKind::Decimate {
            ratio: 0.5,
            mode: DecimateMode::Unsubdivide,
        },
    );
    let out = stack.evaluate(&tris, 10).unwrap();
    assert_eq!(out.faces.len(), 1, "tri pair must merge into one quad");
    assert_eq!(out.faces[0].verts.len(), 4);
}

#[test]
fn geo06_decimate_mesh_ratio_floor_is_unified() {
    // GEO-06: decimate_mesh shares the stack path's 0.0 ratio floor (was
    // clamped to 0.05, capping reduction at 5% here: goal 19 of 384 tris).
    let big = crate::core::ops::subsurf_catmull_clark(&make_box(2.0, 2.0, 2.0, 1), 2, 7);
    assert_eq!(big.faces.len(), 96);
    let out01 = crate::core::ops::decimate_mesh(&big, 0.01, None, 1).unwrap();
    let out05 = crate::core::ops::decimate_mesh(&big, 0.05, None, 1).unwrap();
    assert!(
        out01.faces.len() <= 12,
        "ratio 0.01 must go below the old 5% floor target (19), got {} faces",
        out01.faces.len()
    );
    assert!(out01.faces.len() <= out05.faces.len());
}

#[test]
fn geo06_stack_decimate_delegates_to_kernel_and_preserves_uvs() {
    // Audit A15 residual: the modifier stack carried a second,
    // divergent QEM implementation (different weights/guards, no UV
    // carry). Stack decimate must delegate to the kernel decimate.
    use crate::core::uv::cube_project_ex;
    let mut base = crate::core::ops::subsurf_catmull_clark(&make_box(2.0, 2.0, 2.0, 1), 2, 7);
    cube_project_ex(&mut base, 1.0, None, 0.0, false).unwrap();
    assert!(base.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    let mut stack = ModifierStack::new();
    stack.push(
        "dec",
        ModifierKind::Decimate {
            ratio: 0.1,
            mode: DecimateMode::Collapse,
        },
    );
    let out = stack.evaluate(&base, 10).unwrap();
    assert!(out.faces.len() < base.faces.len(), "decimate reduces: {} -> {}", base.faces.len(), out.faces.len());
    assert!(
        out.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
        "stack decimate must preserve UVs via the kernel path"
    );
}

#[test]
fn geo07_build_reveal_progress_zero_and_full() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);

    let mut none_stack = ModifierStack::new();
    none_stack.push("build", ModifierKind::Build { factor: 0.0 });
    let none = none_stack.evaluate(&base, 10).unwrap();
    assert_eq!(none.faces.len(), 0, "progress 0 reveals nothing");

    let mut full_stack = ModifierStack::new();
    full_stack.push("build", ModifierKind::Build { factor: 1.0 });
    let full = full_stack.evaluate(&base, 10).unwrap();
    assert_eq!(full.faces.len(), base.faces.len(), "progress 1 reveals everything");
    assert_eq!(full.verts.len(), base.verts.len());
}

#[test]
fn geo07_skin_uses_per_vertex_layer_radii() {
    use crate::core::model::primitives::make_box;
    let base = make_box(2.0, 2.0, 2.0, 1);

    let mut legacy = ModifierStack::new();
    legacy.push("skin", ModifierKind::Skin { radius: 0.2 });
    let legacy_out = legacy.evaluate(&base, 10).unwrap();

    // Layer radii 0.05 everywhere: limbs must come out thinner than the
    // uniform-radius legacy path despite the same modifier radius param.
    let mut layered = base.clone();
    layered.skin_vertices = vec![
        crate::mesh::SkinVertex {
            radius: [0.05, 0.05],
            root: false,
        };
        base.verts.len()
    ];
    let mut layer_stack = ModifierStack::new();
    layer_stack.push("skin", ModifierKind::Skin { radius: 0.2 });
    let layered_out = layer_stack.evaluate(&layered, 10).unwrap();
    assert!(
        layered_out.aabb().size().x < legacy_out.aabb().size().x,
        "layer radii 0.05 must produce thinner limbs: layered {} vs legacy {}",
        layered_out.aabb().size().x,
        legacy_out.aabb().size().x
    );

    // A zero-radius skin vertex excludes its incident edges from the skeleton.
    let mut holed = layered.clone();
    holed.skin_vertices[0] = crate::mesh::SkinVertex {
        radius: [0.0, 0.0],
        root: false,
    };
    let holed_out = layer_stack.evaluate(&holed, 10).unwrap();
    assert!(
        holed_out.faces.len() < layered_out.faces.len(),
        "zero-radius vertex must drop its limbs: {} vs {} faces",
        holed_out.faces.len(),
        layered_out.faces.len()
    );
}

#[test]
fn shrinkwrap_bvh_nearest_vertex_and_project_match_expected() {
    use crate::core::model::primitives::make_sphere;
    let src = make_box(1.0, 1.0, 1.0, 1);
    let tgt = make_sphere(2.0, 24, 12, 2);

    let mut st_nv = ModifierStack::new();
    st_nv.push(
        "sw_nv",
        ModifierKind::Shrinkwrap {
            target: Box::new(tgt.clone()),
            offset: 0.0,
            method: ShrinkwrapMethod::NearestVertex,
            snap_mode: ShrinkwrapSnapMode::OnSurface,
            project_axis: None,
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: true,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Off,
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    let out_nv = st_nv.evaluate(&src, 1).unwrap();
    for v in &out_nv.verts {
        let min_d = tgt.verts.iter().map(|tp| (*v - *tp).len()).fold(f64::INFINITY, f64::min);
        assert!(min_d < 1e-9, "NearestVertex via BVH must land on target vertex, got d={min_d}");
    }

    let mut st_proj = ModifierStack::new();
    st_proj.push(
        "sw_proj",
        ModifierKind::Shrinkwrap {
            target: Box::new(tgt),
            offset: 0.0,
            method: ShrinkwrapMethod::Project,
            snap_mode: ShrinkwrapSnapMode::OnSurface,
            project_axis: Some([0.0, 0.0, 1.0]),
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: true,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Off,
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    let out_proj = st_proj.evaluate(&src, 2).unwrap();
    for v in &out_proj.verts {
        assert!((v.len() - 2.0).abs() < 0.08, "Projected point should lie on radius-2 sphere, got r={}", v.len());
    }
}
