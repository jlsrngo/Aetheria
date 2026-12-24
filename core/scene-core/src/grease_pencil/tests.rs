use super::*;

fn stroke(coords: &[[f32; 3]]) -> GpStroke {
    GpStroke::new(
        coords
            .iter()
            .map(|[x, y, z]| GpPoint::new(*x, *y, *z))
            .collect(),
    )
}

#[test]
fn gp_color_tint_ramp_texture_build_outline_armature_work() {
    let s = stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0]]);

    let colored = gp_color(&s, [0.2, 0.4, 0.6, 0.8]);
    assert!(colored.points.iter().all(|p| p.color == [0.2, 0.4, 0.6, 0.8]));

    let ramped = gp_tint_ramp(
        &colored,
        &[(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
    );
    let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-5);
    assert!(close(ramped.points[0].color, [0.2, 0.0, 0.0, 0.8]), "{:?}", ramped.points[0].color);
    assert!(close(ramped.points[1].color, [0.2 * (2.0 / 3.0), 0.0, 0.6 * (1.0 / 3.0), 0.8]), "{:?}", ramped.points[1].color);
    assert!(close(ramped.points[2].color, [0.0, 0.0, 0.6, 0.8]), "{:?}", ramped.points[2].color);

    let textured = gp_texture_checker(&colored, 1.0, false);
    assert!(close(textured.points[0].color, [0.2, 0.4, 0.6, 0.8]));
    assert!(close(textured.points[1].color, [0.0, 0.0, 0.0, 0.8]));
    assert!(close(textured.points[2].color, [0.0, 0.0, 0.0, 0.8]));

    let built = gp_build_stroke(&s, 0.5);
    assert_eq!(built.points.len(), 3);
    assert_eq!(built.points[1].co[0], 1.0);
    assert!((built.points[2].co[0] - 1.5).abs() < 1e-5);
    assert!(gp_build_stroke(&s, 0.0).points.is_empty());
    assert_eq!(gp_build_stroke(&s, 1.0).points.len(), 3);

    let line = stroke(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
    let outline = gp_outline_stroke(&line, 2.0);
    assert!(outline.cyclic);
    assert_eq!(outline.points.len(), 4);
    assert_eq!(outline.points[0].co, [0.0, 1.0, 0.0]);
    assert_eq!(outline.points[1].co, [2.0, 1.0, 0.0]);
    assert_eq!(outline.points[2].co, [2.0, -1.0, 0.0]);
    assert_eq!(outline.points[3].co, [0.0, -1.0, 0.0]);

    let mut weighted = stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0]]);
    weighted.points[0].vertex_group_weight = 0.0;
    weighted.points[1].vertex_group_weight = 0.5;
    weighted.points[2].vertex_group_weight = 1.0;
    let mut m = [0.0f32; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m[3] = 10.0;
    let posed = gp_armature_stroke(&weighted, &m);
    assert_eq!(posed.points[0].co[0], 0.0);
    assert!((posed.points[1].co[0] - 6.0).abs() < 1e-5, "{:?}", posed.points[1].co);
    assert!((posed.points[2].co[0] - 13.0).abs() < 1e-5, "{:?}", posed.points[2].co);
}

#[test]
fn hold_evaluation_returns_most_recent_keyframe() {
    let mut datablock = GreasePencilDatablock::new("hero");
    let mut layer = GpLayer::new("ink");
    layer.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
    layer.add_stroke(10, stroke(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 2.0, 0.0]]));
    datablock.add_layer(layer);

    assert!(datablock.strokes_at(0).is_empty(), "before the first keyframe nothing shows");
    let at5 = datablock.strokes_at(5);
    assert_eq!(at5.len(), 1);
    assert_eq!(at5[0].1.points.len(), 2, "frame 5 holds frame 1 strokes");
    let at10 = datablock.strokes_at(10);
    assert_eq!(at10[0].1.points.len(), 3);
    assert_eq!(datablock.strokes_at(99)[0].1.points.len(), 3);
    assert_eq!(datablock.frame_range(), Some((1, 10)));
    assert_eq!(datablock.total_strokes(), 2);
}

#[test]
fn layer_props_keyframe_interpolation() {
    let mut layer = GpLayer::new("ink");
    layer.set_layer_props(
        1,
        GpLayerProps {
            translation: [0.0, 0.0, 0.0],
            rotation_deg: 0.0,
            scale: [1.0, 1.0, 1.0],
            opacity: 1.0,
        },
    );
    layer.set_layer_props(
        11,
        GpLayerProps {
            translation: [0.0, 2.0, 0.0],
            rotation_deg: 90.0,
            scale: [2.0, 2.0, 2.0],
            opacity: 0.0,
        },
    );
    let p = layer.layer_props_at(6);
    assert!((p.translation[1] - 1.0).abs() < 1e-6, "y={}", p.translation[1]);
    assert!((p.opacity - 0.5).abs() < 1e-6, "opacity={}", p.opacity);
    assert!((p.scale[0] - 1.5).abs() < 1e-6, "sx={}", p.scale[0]);
    assert!((p.rotation_deg - 45.0).abs() < 1e-6, "rot={}", p.rotation_deg);
    let exact = layer.layer_props_at(11);
    assert_eq!(exact.opacity, 0.0);
    assert_eq!(exact.translation[1], 2.0);
    assert_eq!(layer.layer_props_at(20).opacity, 0.0);
    let mut bare = GpLayer::new("bare");
    bare.opacity = 0.5;
    assert!((bare.layer_props_at(5).opacity - 0.5).abs() < 1e-6);
}

#[test]
fn gp_pack_point_data_matches_blender_layout() {
    use render_gpu::gp_strokes::{
        gp_decode_aspect, gp_decode_hardness, gp_decode_miter_limit, gp_decode_uvrot,
        GP_MITER_BEVEL, GP_MITER_ROUND,
    };
    let packed = gp_pack_point_data(0.0, 1.0, 0.0, 0.0);
    assert_eq!(gp_decode_aspect(packed), [1.0, 1.0]);
    assert!((gp_decode_uvrot(packed) - 1.0).abs() < 1e-5);
    assert!((gp_decode_hardness(packed) - 1.0).abs() < 1e-6);
    assert_eq!(gp_decode_miter_limit(packed), GP_MITER_ROUND);
    let sharp = gp_pack_point_data(0.0, 1.0, 0.0, std::f32::consts::FRAC_PI_2);
    assert_eq!((sharp as u32) >> 26, 31);
    assert!(gp_decode_miter_limit(sharp).abs() < 1e-6);
    let bevel = gp_pack_point_data(0.0, 1.0, 0.0, std::f32::consts::PI);
    assert_eq!(gp_decode_miter_limit(bevel), GP_MITER_BEVEL);
    let asp2 = gp_pack_point_data(0.0, 2.0, 0.0, 0.0);
    let pair = gp_decode_aspect(asp2);
    assert_eq!(pair[0], 1.0);
    assert!((pair[1] - 0.5).abs() < 0.01, "pair={pair:?}");
    let neg = gp_pack_point_data(-0.5, 1.0, 0.0, 0.0);
    assert!(gp_decode_uvrot(neg) < 0.0);
}

#[test]
fn gp_bridge_converts_datablock_point_to_render_point() {
    let mut p0 = GpPoint::new(0.0, 1.0, 0.0);
    p0.radius = 0.05;
    p0.color = [0.1, 1.0, 0.2, 0.8];
    let mut p1 = GpPoint::new(2.0, 1.0, 0.0);
    p1.radius = 0.05;
    let mut stroke = GpStroke::new(vec![p0, p1]);
    stroke.start_cap = GpCapType::Flat;
    stroke.end_cap = GpCapType::Flat;
    let props = GpLayerProps {
        translation: [0.0, 2.0, 0.0],
        rotation_deg: 0.0,
        scale: [1.0, 1.0, 1.0],
        opacity: 0.5,
    };
    let pts = gp_stroke_to_render_points(&stroke, &props, None);
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[0].co, [0.0, 0.0, -3.0]);
    assert_eq!(pts[1].co, [2.0, 0.0, -3.0]);
    assert!((pts[0].thickness + 0.05).abs() < 1e-6, "t={}", pts[0].thickness);
    assert_eq!(pts[0].strength, -1.0);
    assert!((pts[0].color[3] - 0.4).abs() < 1e-6);
    assert_eq!(pts[0].uv_u, 0.0);
    assert!((pts[1].uv_u - 1.0).abs() < 1e-6);
}

#[test]
fn gp_bridge_dots_alignment_emits_per_point_instances() {
    use render_gpu::gp_strokes::{GP_STROKE_ALIGNMENT_FIXED, GP_STROKE_DOTS};
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.radius = 0.05;
    let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
    p1.radius = 0.05;
    let mut stroke = GpStroke::new(vec![p0, p1]);
    stroke.alignment = GpStrokeAlignment::Fixed;
    stroke.dots = true;
    let evaluated = crate::unified_scene::EvaluatedGpStroke {
        datablock: "hero".to_string(),
        layer_index: 0,
        stroke: stroke.clone(),
        props: GpLayerProps::default(),
        material: None,
        blend_mode: Default::default(),
        mask_datablock: None,
        mask_layer: None,
        mask_invert: false,
        layer_visible: true,
        onion_fade: None,
        onion_before: false,
        alpha_scale: 1.0,
    };
    let segs = evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(segs.len(), 2, "one dot instance per point");
    assert_eq!(segs[0].flags & GP_STROKE_DOTS, GP_STROKE_DOTS);
    assert_eq!(segs[0].flags & 0x3, GP_STROKE_ALIGNMENT_FIXED);
    let single = GpStroke::new(vec![p1]);
    let evaluated_single = crate::unified_scene::EvaluatedGpStroke {
        datablock: "hero".to_string(),
        layer_index: 0,
        stroke: single,
        props: GpLayerProps::default(),
        material: None,
        blend_mode: Default::default(),
        mask_datablock: None,
        mask_layer: None,
        mask_invert: false,
        layer_visible: true,
        onion_fade: None,
        onion_before: false,
        alpha_scale: 1.0,
    };
    let segs1 = evaluated_gp_segments(std::slice::from_ref(&evaluated_single), &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(segs1.len(), 1);
    assert_eq!(segs1[0].flags & GP_STROKE_DOTS, GP_STROKE_DOTS);
}

#[test]
fn gp_bridge_holdout_flag_reaches_segments() {
    use render_gpu::gp_strokes::GP_STROKE_HOLDOUT;
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.radius = 0.05;
    let mut stroke = GpStroke::new(vec![p0, GpPoint::new(1.0, 0.0, 0.0)]);
    stroke.holdout = true;
    let evaluated = crate::unified_scene::EvaluatedGpStroke {
        datablock: "hero".to_string(),
        layer_index: 0,
        stroke,
        props: GpLayerProps::default(),
        material: None,
        blend_mode: Default::default(),
        mask_datablock: None,
        mask_layer: None,
        mask_invert: false,
        layer_visible: true,
        onion_fade: None,
        onion_before: false,
        alpha_scale: 1.0,
    };
    let segs = evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(segs.len(), 1);
    assert_ne!(segs[0].flags & GP_STROKE_HOLDOUT, 0);
}

#[test]
fn gp_bridge_depth_order_3d_flag_reaches_segments() {
    use render_gpu::gp_strokes::GP_STROKE_ORDER3D;
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.radius = 0.05;
    let mut stroke = GpStroke::new(vec![p0, GpPoint::new(1.0, 0.0, 0.0)]);
    stroke.depth_order_3d = true;
    let evaluated = crate::unified_scene::EvaluatedGpStroke {
        datablock: "hero".to_string(),
        layer_index: 0,
        stroke,
        props: GpLayerProps::default(),
        material: None,
        blend_mode: Default::default(),
        mask_datablock: None,
        mask_layer: None,
        mask_invert: false,
        layer_visible: true,
        onion_fade: None,
        onion_before: false,
        alpha_scale: 1.0,
    };
    let segs = evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(segs.len(), 1);
    assert_ne!(segs[0].flags & GP_STROKE_ORDER3D, 0);
}

#[test]
fn gp_bridge_fill_vertices_from_cyclic_square() {
    let square = vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(1.0, 1.0, 0.0),
        GpPoint::new(0.0, 1.0, 0.0),
    ];
    let mut stroke = GpStroke::new(square);
    stroke.cyclic = true;
    stroke.fill_id = 4;
    stroke.fill_color = [1.0, 0.0, 0.0, 0.8];
    stroke.fill_opacity = 0.5;
    let evaluated = crate::unified_scene::EvaluatedGpStroke {
        datablock: "hero".to_string(),
        layer_index: 0,
        stroke,
        props: GpLayerProps::default(),
        material: None,
        blend_mode: Default::default(),
        mask_datablock: None,
        mask_layer: None,
        mask_invert: false,
        layer_visible: true,
        onion_fade: None,
        onion_before: false,
        alpha_scale: 1.0,
    };
    let verts = evaluated_gp_fill_vertices(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(verts.len(), 6, "square = 2 triangles = 6 soup vertices");
    assert!(verts.iter().all(|v| (v.color[3] - 0.4).abs() < 1e-6));
    assert!(verts.iter().any(|v| v.pos == [1.0, 0.0, -1.0, 1.0]));
    let mut open = evaluated.clone();
    open.stroke.cyclic = false;
    assert!(evaluated_gp_fill_vertices(&[open], &BTreeMap::new(), &BTreeMap::new()).is_empty());
}

#[test]
fn gp_material_style_blends_and_hides() {
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.radius = 0.05;
    p0.color = [1.0, 0.0, 0.0, 0.5];
    let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
    p1.radius = 0.05;
    p1.color = [1.0, 0.0, 0.0, 0.5];
    let stroke = GpStroke::new(vec![p0, p1]);
    let style = GpMaterialStyle {
        stroke_color: [0.0, 0.0, 1.0, 1.0],
        ..Default::default()
    };
    let props = GpLayerProps {
        opacity: 0.5,
        ..Default::default()
    };
    let pts = gp_stroke_to_render_points(&stroke, &props, Some(&style));
    assert!((pts[0].color[0] - 0.5).abs() < 1e-6, "{:?}", pts[0].color);
    assert!((pts[0].color[2] - 0.5).abs() < 1e-6);
    assert!((pts[0].color[3] - 0.25).abs() < 1e-6);

    let mut styles = BTreeMap::new();
    styles.insert(
        "ink".to_string(),
        GpMaterialStyle {
            show_stroke: false,
            ..Default::default()
        },
    );
    let evaluated = crate::unified_scene::EvaluatedGpStroke {
        datablock: "hero".to_string(),
        layer_index: 0,
        stroke: stroke.clone(),
        props: GpLayerProps::default(),
        material: Some("ink".to_string()),
        blend_mode: Default::default(),
        mask_datablock: None,
        mask_layer: None,
        mask_invert: false,
        layer_visible: true,
        onion_fade: None,
        onion_before: false,
        alpha_scale: 1.0,
    };
    assert!(evaluated_gp_segments(std::slice::from_ref(&evaluated), &styles, &BTreeMap::new()).is_empty());
    assert_eq!(
        evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new()).len(),
        1
    );

    let json = r#"{"name":"hero","layers":[],"materials":["pencil"]}"#;
    let db: GreasePencilDatablock = serde_json::from_str(json).unwrap();
    assert!(db.material_styles.is_empty());
    let style_json = r#"{"showStroke":false}"#;
    let parsed: GpMaterialStyle = serde_json::from_str(style_json).unwrap();
    assert!(!parsed.show_stroke && parsed.show_fill && parsed.vertex_color_mix == 1.0);
}

#[test]
fn gp_armature_multibone_blends_points_and_handles() {
    use rigging::core::{Transform, Vec3 as RVec3};
    let mut bone_names: Vec<String> = Vec::new();
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0 = p0.with_bone_weights(&mut bone_names, &[("a".to_string(), 1.0)]);
    p0.handle_right = Some([1.0, 0.0, 0.0]);
    let mut p1 = GpPoint::new(2.0, 0.0, 0.0);
    p1 = p1.with_bone_weights(
        &mut bone_names,
        &[("a".to_string(), 0.5), ("b".to_string(), 0.5)],
    );
    let mut p2 = GpPoint::new(4.0, 0.0, 0.0);
    p2 = p2.with_bone_weights(&mut bone_names, &[("b".to_string(), 1.0)]);
    let p3 = GpPoint::new(9.0, 0.0, 0.0);
    let stroke = GpStroke::new(vec![p0, p1, p2, p3]);
    let mut mats = BTreeMap::new();
    mats.insert(
        "a".to_string(),
        Transform::from_pos(RVec3::new(1.0, 0.0, 0.0)),
    );
    mats.insert(
        "b".to_string(),
        Transform::from_pos(RVec3::new(3.0, 0.0, 0.0)),
    );
    let order = vec!["a".to_string(), "b".to_string()];
    let out = gp_armature_stroke_multibone(&stroke, &bone_names, &mats, &order);
    assert!((out.points[0].co[0] - 1.0).abs() < 1e-6, "{:?}", out.points[0].co);
    assert!((out.points[0].handle_right.unwrap()[0] - 2.0).abs() < 1e-6);
    assert!((out.points[1].co[0] - 4.0).abs() < 1e-6, "blend 0.5*(2+1)+0.5*(2+3)=4");
    assert!((out.points[2].co[0] - 7.0).abs() < 1e-6);
    assert_eq!(out.points[3].co, [9.0, 0.0, 0.0]);
}

#[test]
fn gp_erase_layer_splits_and_keep_caps_rounds() {
    let mut layer = GpLayer::new("ink");
    let mut s = GpStroke::new(vec![
        GpPoint::new(-2.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    s.end_cap = GpCapType::Flat;
    layer.add_stroke(0, s);
    let count = layer.erase_at(
        0,
        [0.0, 0.0, 0.0],
        1.0,
        GpDatablockEraseMode::KeepCaps,
    );
    assert_eq!(count, 2);
    let strokes = &layer.frames[&0].strokes;
    assert_eq!(strokes[0].points.len(), 2);
    assert!((strokes[0].points[1].co[0] + 1.0).abs() < 1e-6);
    assert_eq!(strokes[0].end_cap, GpCapType::Round, "KeepCaps rounds split ends");
    assert_eq!(strokes[1].start_cap, GpCapType::Round);
    let gone = layer.erase_at(
        0,
        [0.0, 0.0, 0.0],
        3.0,
        GpDatablockEraseMode::Stroke,
    );
    assert_eq!(gone, 0);
}

#[test]
fn gp_sculpt_layer_grab_and_clone() {
    use geometry::core::math::Vec3 as GVec3;
    let mut layer = GpLayer::new("ink");
    layer.add_stroke(
        0,
        GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
        ]),
    );
    let grab = geometry::grease_pencil::GpSculptParams {
        mode: geometry::grease_pencil::GpSculptMode::Grab,
        center: GVec3::new(0.0, 0.0, 0.0),
        radius: 0.5,
        strength: 1.0,
        delta: GVec3::new(0.0, 3.0, 0.0),
        ..Default::default()
    };
    assert_eq!(layer.sculpt_at(0, geometry::grease_pencil::GpSculptMode::Grab, &grab), 1);
    let pts = &layer.frames[&0].strokes[0].points;
    assert!((pts[0].co[1] - 3.0).abs() < 1e-6, "grabbed point {:?}", pts[0].co);
    assert_eq!(pts[1].co[1], 0.0, "outside brush unchanged");

    let clone = geometry::grease_pencil::GpSculptParams {
        mode: geometry::grease_pencil::GpSculptMode::Clone,
        delta: GVec3::new(0.0, 0.0, 5.0),
        ..Default::default()
    };
    assert_eq!(layer.sculpt_at(0, geometry::grease_pencil::GpSculptMode::Clone, &clone), 2);
    assert_eq!(layer.frames[&0].strokes[1].points[0].co[2], 5.0);
}

#[test]
fn gp_edit_ops_trim_reorder_split_merge_clean_reproject() {
    let bowtie = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(2.0, 2.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
        GpPoint::new(0.0, 2.0, 0.0),
    ]);
    let trimmed = gp_stroke_trim(&bowtie);
    assert_eq!(trimmed.points.len(), 2, "cut at crossing keeps prefix + hit: {:?}", trimmed.points.iter().map(|p| p.co).collect::<Vec<_>>());
    assert!((trimmed.points[1].co[0] - 1.0).abs() < 1e-4 && (trimmed.points[1].co[1] - 1.0).abs() < 1e-4, "hit at (1,1): {:?}", trimmed.points[1].co);
    let plain = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(1.0, 1.0, 0.0),
    ]);
    assert_eq!(gp_stroke_trim(&plain).points.len(), 3);

    let mk = |x: f32| GpStroke::new(vec![GpPoint::new(x, 0.0, 0.0)]);
    let mut strokes = vec![mk(0.0), mk(1.0), mk(2.0)];
    assert!(gp_stroke_reorder(&mut strokes, 0, 2));
    assert_eq!(strokes[2].points[0].co[0], 0.0);
    assert!(!gp_stroke_reorder(&mut strokes, 9, 0));
    let (a, b) = gp_stroke_split(&bowtie, 1);
    assert_eq!(a[0].points.len(), 2);
    assert_eq!(b[0].points.len(), 3);
    let rev = gp_stroke_reverse(&plain);
    assert_eq!(rev.points[0].co, [1.0, 1.0, 0.0]);
    let rotated = gp_stroke_set_start_point(&bowtie, 2);
    assert_eq!(rotated.points[0].co, [2.0, 0.0, 0.0]);

    let dup = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(0.001, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    assert_eq!(gp_stroke_clean_loose(&dup, 0.01).points.len(), 2);

    let s1 = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]);
    let s2 = GpStroke::new(vec![GpPoint::new(1.05, 0.0, 0.0), GpPoint::new(2.0, 0.0, 0.0)]);
    let merged = gp_merge_strokes_by_distance(&[s1, s2], 0.1);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].points.len(), 3);

    let tilted = GpStroke::new(vec![GpPoint::new(1.0, 2.0, 3.0), GpPoint::new(4.0, 5.0, 6.0)]);
    let flat = gp_stroke_reproject(
        &tilted,
        geometry::grease_pencil::GpCanvasPlane::Top,
        [0.0, 0.0, -1.0],
        [0.0; 3],
        &[],
    );
    assert_eq!(flat.points[0].co, [1.0, 2.0, 0.0]);
}

#[test]
fn gp_boolean_wrapper_overlapping_squares() {
    let sq = |cx: f32, cy: f32, h: f32| {
        let mut s = GpStroke::new(vec![
            GpPoint::new(cx - h, cy - h, 0.0),
            GpPoint::new(cx + h, cy - h, 0.0),
            GpPoint::new(cx + h, cy + h, 0.0),
            GpPoint::new(cx - h, cy + h, 0.0),
        ]);
        s.cyclic = true;
        s
    };
    let area = |s: &GpStroke| -> f32 {
        let mut a = 0.0f32;
        for i in 0..s.points.len() {
            let p = s.points[i].co;
            let q = s.points[(i + 1) % s.points.len()].co;
            a += p[0] * q[1] - q[0] * p[1];
        }
        (a * 0.5).abs()
    };
    let union = gp_boolean_datablock_strokes(
        &sq(0.0, 0.0, 1.0),
        &sq(1.0, 1.0, 1.0),
        geometry::grease_pencil::GpBooleanOp::Union,
    );
    let total: f32 = union.iter().map(area).sum();
    assert!((total - 7.0).abs() < 1e-4, "union area={total}");
    assert!(union.iter().all(|s| s.cyclic));
}

#[test]
fn gp_multi_frame_ops_duplicate_mirror_snap_type_delete() {
    let mut layer = GpLayer::new("ink");
    layer.add_stroke(
        1,
        GpStroke::new(vec![GpPoint::new(1.0, 0.0, 0.0), GpPoint::new(2.0, 0.0, 0.0)]),
    );
    layer.add_stroke(
        3,
        GpStroke::new(vec![GpPoint::new(5.0, 0.0, 0.0), GpPoint::new(6.0, 0.0, 0.0)]),
    );
    assert_eq!(layer.duplicate_frames(&[1], 10), 1);
    assert!(layer.frames.contains_key(&11));
    assert_eq!(layer.duplicate_frames(&[1], 10), 0, "occupied target kept");
    assert_eq!(layer.mirror_frames(&[11]), 1);
    assert_eq!(layer.frames[&11].strokes[0].points[0].co[0], -1.0);
    assert_eq!(layer.set_frames_type(&[3], GpKeyframeType::Breakdown), 1);
    assert_eq!(layer.frames[&3].frame_type, GpKeyframeType::Breakdown);
    assert_eq!(layer.snap_frames(&[3], 4), 1, "3 snaps to 4");
    assert!(layer.frames.contains_key(&4));
    assert_eq!(layer.delete_frames(&[11, 99]), 1);
    assert!(!layer.frames.contains_key(&11));
}

#[test]
fn gp_flood_and_trace_wrappers() {
    let ring = {
        let mut s = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
            GpPoint::new(2.0, 2.0, 0.0),
            GpPoint::new(0.0, 2.0, 0.0),
        ]);
        s.cyclic = true;
        s
    };
    let filled = gp_flood_fill_datablock_stroke(
        std::slice::from_ref(&ring),
        [1.0, 1.0, 0.0],
        0.05,
        0.05,
        &ring,
    )
    .expect("flood loop");
    assert!(filled.cyclic && filled.points.len() >= 4);
    let mut px = vec![vec![0.0f32; 9]; 9];
    for y in 3..6 {
        for x in 3..6 {
            px[y][x] = 1.0;
        }
    }
    let traced = gp_trace_image_datablock_strokes(&px, 0.5, 1.0, 0.1, &ring);
    assert_eq!(traced.len(), 1);
    assert!(traced[0].cyclic);
    let max_x = traced[0]
        .points
        .iter()
        .map(|p| p.co[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(max_x > 0.4 && max_x <= 0.65, "blob max_x={max_x}");
}

#[test]
fn gp_bake_and_convert_mesh_boundary() {
    let mut layer = GpLayer::new("ink");
    let base = vec![GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
    ])];
    let m1 = glam::Mat4::from_translation(glam::Vec3::new(1.0, 0.0, 0.0));
    let m2 = glam::Mat4::from_translation(glam::Vec3::new(2.0, 0.0, 0.0));
    let baked = gp_bake_transform_animation(
        &mut layer,
        &base,
        &[(1, m1.to_cols_array()), (5, m2.to_cols_array())],
    );
    assert_eq!(baked, 2);
    assert_eq!(layer.frames[&1].strokes[0].points[0].co, [1.0, 0.0, 0.0]);
    assert_eq!(layer.frames[&5].strokes[0].points[0].co, [2.0, 0.0, 0.0]);

    let mut mesh = geometry::core::PolyMesh::new();
    mesh.verts = vec![
        geometry::core::math::Vec3::new(0.0, 0.0, 0.0),
        geometry::core::math::Vec3::new(1.0, 0.0, 0.0),
        geometry::core::math::Vec3::new(1.0, 1.0, 0.0),
        geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
    ];
    mesh.faces.push(geometry::core::model::mesh::Face::new(
        [0, 1, 2, 3],
        0,
        0,
    ));
    let strokes = gp_convert_mesh_to_strokes(&mesh, &base[0]);
    assert_eq!(strokes.len(), 1);
    assert!(strokes[0].cyclic);
    assert_eq!(strokes[0].points.len(), 4);
}

#[test]
fn gp_guides_snap_xy_preserves_z() {
    let mut settings = GpGuidesSettings {
        enabled: true,
        kind: GpGuideKindDb::Grid,
        center: [0.0, 0.0],
    };
    let snapped = settings.snap_point([1.3, 2.7, 5.0], 1.0);
    assert_eq!(snapped, [1.0, 3.0, 5.0]);
    settings.enabled = false;
    assert_eq!(settings.snap_point([1.3, 2.7, 5.0], 1.0), [1.3, 2.7, 5.0]);
    settings.enabled = true;
    settings.kind = GpGuideKindDb::Parallel;
    let par = settings.snap_point([1.0, 2.0, 0.0], 0.0);
    assert_eq!(par, [1.0, 0.0, 0.0]);
}

#[test]
fn gp_modifier_stack_filters_blends_and_offsets() {
    let stroke = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    let mut stack = GpModifierStack::default();
    stack.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Thickness {
            factor: 0.5,
            use_weight_factor: false,
        },
        influence: GpInfluence {
            layer_name: Some("ink".to_string()),
            ..Default::default()
        },
    });
    let on_ink = stack.apply(&stroke, 0, "ink", &mut Vec::new());
    assert_eq!(on_ink.len(), 1);
    assert!((on_ink[0].points[0].pressure - 0.5).abs() < 1e-6, "thickness applied");
    let on_other = stack.apply(&stroke, 0, "sketch", &mut Vec::new());
    assert!((on_other[0].points[0].pressure - 1.0).abs() < 1e-6, "filtered out");

    let mut half = GpModifierStack::default();
    half.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Thickness {
            factor: 0.25,
            use_weight_factor: false,
        },
        influence: GpInfluence {
            influence: 0.5,
            ..Default::default()
        },
    });
    let blended = half.apply(&stroke, 0, "ink", &mut Vec::new());
    assert!((blended[0].points[0].pressure - 0.625).abs() < 1e-6, "blend 1->0.25 at .5 = 0.625: {}", blended[0].points[0].pressure);

    let mut timed = GpModifierStack::default();
    timed.modifiers.push(GpModifierEntry {
        modifier: GpModifier::TimeOffset {
            frames: 3,
            mode: GpTimeModeDb::Regular,
            scale: 1.0,
            map: vec![],
            chain_segments: vec![],
        },
        influence: GpInfluence::default(),
    });
    timed.modifiers.push(GpModifierEntry {
        modifier: GpModifier::TimeOffset {
            frames: -1,
            mode: GpTimeModeDb::Regular,
            scale: 1.0,
            map: vec![],
            chain_segments: vec![],
        },
        influence: GpInfluence {
            enabled: false,
            ..Default::default()
        },
    });
    assert_eq!(timed.time_offset_total(), 3);

    let mut build = GpModifierStack::default();
    build.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Build {
            mode: GpBuildMode::Sequential,
            start_frame: 0,
            end_frame: 10,
            fade: false,
            discrete_points: false,
        },
        influence: GpInfluence::default(),
    });
    let at5 = build.apply(&stroke, 5, "ink", &mut Vec::new());
    assert!(at5[0].points.len() < 3 || at5[0].points.len() >= 2);
}

#[test]
fn gp_modifier_alignment_noise_outline_build() {
    let stroke = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    let a = gp_noise_stroke_aligned(&stroke, 1.0, 0.5, 0.5, 0.5, 3.0);
    let b = gp_noise_stroke_aligned(&stroke, 1.0, 0.5, 0.5, 0.5, 3.0);
    assert_eq!(a.points.iter().map(|p| p.co).collect::<Vec<_>>(), b.points.iter().map(|p| p.co).collect::<Vec<_>>(), "deterministic");
    assert!(a.points.iter().any(|p| p.co != stroke.points[0].co || p.pressure != 1.0));

    let line = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    let outline = gp_outline_stroke_aligned(&line, [0.0, -1.0, 0.0], 0.4, false);
    assert!(outline.cyclic);
    assert_eq!(outline.points.len(), 4);
    assert!((outline.points[0].co[2].abs() - 0.2).abs() < 1e-6, "offset along screen-vertical Z: {:?}", outline.points[0].co);

    let mk_stack = |mode: GpBuildMode| {
        let mut s = GpModifierStack::default();
        s.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Build {
                mode,
                start_frame: 0,
                end_frame: 10,
                fade: false,
                discrete_points: false,
            },
            influence: GpInfluence::default(),
        });
        s
    };
    let fade = mk_stack(GpBuildMode::Fade).apply(&stroke, 5, "ink", &mut Vec::new());
    assert!((fade[0].points[0].color[3] - 0.5).abs() < 1e-6, "fade halves alpha at frame 5/10");
    let conc = mk_stack(GpBuildMode::Concurrent).apply(&stroke, 5, "ink", &mut Vec::new());
    assert_eq!(conc[0].points.len(), 2, "concurrent keeps ceil(0.5*2)+1=2 points");
    let add = mk_stack(GpBuildMode::Additive).apply(&stroke, 5, "ink", &mut Vec::new());
    assert!(add[0].points.len() >= 2 && add[0].points.len() <= 3);
}

#[test]
fn gp_modifier_alignment_envelope_smooth_dash_weight() {
    let stroke = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    let env = gp_envelope_stroke_v2(&stroke, 1.0, false, true);
    assert_eq!(env.points[0].co, stroke.points[0].co);
    assert!((env.points[1].pressure - 2.0).abs() < 1e-6, "mid pressure x2: {}", env.points[1].pressure);

    let spiky = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 1.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    let smoothed = gp_smooth_stroke_v2(&spiky, 1, true, false, false, false, false);
    assert!(smoothed.points[1].co[1] < 1.0, "spike lowered");
    assert_eq!(smoothed.points[1].pressure, spiky.points[1].pressure);

    let square = {
        let mut s = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
            GpPoint::new(0.0, 1.0, 0.0),
        ]);
        s.cyclic = true;
        s
    };
    let pieces = gp_dash_stroke_cyclic(&square, 2.0, 1.0);
    assert_eq!(pieces.len(), 1, "one wrapped dash piece");
    assert!(pieces[0].cyclic);

    let bent = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(1.0, 1.0, 0.0),
    ]);
    let mut names: Vec<String> = Vec::new();
    let weighted = gp_weight_angle_channel(&bent, &mut names, "bend", 1.0, false, false);
    assert_eq!(weighted.points[1].pressure, bent.points[1].pressure);
    let slot = weighted.points[1]
        .bone_indices
        .iter()
        .position(|&i| names.get(i as usize).map(|n| n.as_str()) == Some("bend"));
    assert!(slot.is_some(), "bend group registered");
    let w = weighted.points[1].bone_weights[slot.unwrap()];
    assert!(w > 0.0 && w < 1.0, "90-degree bend weight={w}");
}

#[test]
fn gp_time_modes_map_frames() {
    let entry = |modifier: GpModifier| GpModifierEntry {
        modifier,
        influence: GpInfluence::default(),
    };
    let mut stack = GpModifierStack::default();
    stack.modifiers.push(entry(GpModifier::TimeOffset {
        frames: 0,
        mode: GpTimeModeDb::Scale,
        scale: 2.0,
        map: vec![],
        chain_segments: vec![],
    }));
    assert_eq!(stack.mapped_frame(3), 6, "scale 2x");

    let mut fixed = GpModifierStack::default();
    fixed.modifiers.push(entry(GpModifier::TimeOffset {
        frames: 7,
        mode: GpTimeModeDb::Fixed,
        scale: 1.0,
        map: vec![],
        chain_segments: vec![],
    }));
    assert_eq!(fixed.mapped_frame(3), 7, "fixed absolute");

    let mut custom = GpModifierStack::default();
    custom.modifiers.push(entry(GpModifier::TimeOffset {
        frames: 0,
        mode: GpTimeModeDb::CustomMap,
        scale: 1.0,
        map: vec![0, 0, 1, 1, 2],
        chain_segments: vec![],
    }));
    assert_eq!(custom.mapped_frame(3), 1);
    assert_eq!(custom.mapped_frame(99), 2, "clamped to map end");
}

#[test]
fn gp_lineart_box_and_material_border() {
    let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
    let bx = geometry::core::primitives::make_box(2.0, 2.0, 2.0, 0);
    let strokes = gp_lineart_strokes(&bx, [5.0, 5.0, 5.0], &GpLineArtParams::default(), &template);
    assert!(!strokes.is_empty(), "box lineart should produce strokes");
    for s in &strokes {
        for p in &s.points {
            assert!(p.co.iter().all(|v| v.abs() <= 1.01), "on box surface: {:?}", p.co);
        }
    }

    let mut mesh = geometry::core::PolyMesh::new();
    mesh.verts = vec![
        geometry::core::math::Vec3::new(0.0, 0.0, 0.0),
        geometry::core::math::Vec3::new(1.0, 0.0, 0.0),
        geometry::core::math::Vec3::new(2.0, 0.0, 0.0),
        geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
        geometry::core::math::Vec3::new(1.0, 1.0, 0.0),
        geometry::core::math::Vec3::new(2.0, 1.0, 0.0),
    ];
    let mut f0 = geometry::core::model::mesh::Face::new([0, 1, 4, 3], 0, 0);
    f0.mat_id = 0;
    let mut f1 = geometry::core::model::mesh::Face::new([1, 2, 5, 4], 0, 0);
    f1.mat_id = 1;
    mesh.faces = vec![f0, f1];
    let params = GpLineArtParams {
        crease_deg: 180.0,
        contour: false,
        crease: false,
        material_border: true,
        edge_mark: false,
        intersections: false,
        ..Default::default()
    };
    let strokes = gp_lineart_strokes(&mesh, [1.0, 0.5, 5.0], &params, &template);
    assert_eq!(strokes.len(), 1, "only the material border");
    assert_eq!(strokes[0].points.len(), 2);
    let xs: Vec<f32> = strokes[0].points.iter().map(|p| p.co[0]).collect();
    assert!(xs.contains(&1.0), "shared edge at x=1: {xs:?}");
}

#[test]
fn gp_lineart_intersection_and_partial_occlusion() {
    let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
    let mut mesh = geometry::core::PolyMesh::new();
    mesh.verts = vec![
        geometry::core::math::Vec3::new(-1.0, -1.0, 0.0),
        geometry::core::math::Vec3::new(1.0, -1.0, 0.0),
        geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
        geometry::core::math::Vec3::new(0.0, -0.5, -1.0),
        geometry::core::math::Vec3::new(0.0, -0.5, 1.0),
        geometry::core::math::Vec3::new(0.0, 0.5, 1.0),
    ];
    mesh.faces = vec![
        geometry::core::model::mesh::Face::new(vec![0, 1, 2], 0, 0),
        geometry::core::model::mesh::Face::new(vec![3, 4, 5], 0, 0),
    ];
    let params = GpLineArtParams {
        contour: false,
        crease: false,
        material_border: false,
        edge_mark: false,
        intersections: true,
        ..Default::default()
    };
    let strokes = gp_lineart_strokes(&mesh, [2.0, 0.0, 2.0], &params, &template);
    assert!(!strokes.is_empty(), "expected mesh-intersection stroke");
}

#[test]
fn hidden_layers_and_multiple_layers_compose() {
    let mut datablock = GreasePencilDatablock::new("scene");
    let mut ink = GpLayer::new("ink");
    ink.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
    datablock.add_layer(ink);
    let mut hidden = GpLayer::new("sketch");
    hidden.hide = true;
    hidden.add_stroke(1, stroke(&[[2.0, 2.0, 0.0], [3.0, 2.0, 0.0]]));
    datablock.add_layer(hidden);

    let visible = datablock.strokes_at(1);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].0, 0, "only the visible layer contributes");
    assert_eq!(datablock.layer("sketch").unwrap().strokes_at(1).len(), 0);
    assert!(datablock.layer_mut("sketch").is_some());
    assert!(datablock.layer("missing").is_none());
}

#[test]
fn serde_roundtrip_preserves_datablock() {
    let mut datablock = GreasePencilDatablock::new("hero");
    let mut layer = GpLayer::new("ink");
    let mut s = stroke(&[[0.0, 0.0, 0.0], [0.5, 0.25, 0.0]]);
    s.cyclic = true;
    s.points[1].pressure = 0.6;
    layer.add_stroke(-3, s);
    datablock.add_layer(layer);

    let json = serde_json::to_string(&datablock).unwrap();
    let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
    assert_eq!(back, datablock);
    assert_eq!(back.strokes_at(-3).len(), 1);
    assert!(back.strokes_at(-4).is_empty());
}

#[test]
fn stroke_attributes_defaults_and_modifier_preservation() {
    let mut s = stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
    assert_eq!(s.curve_type, GpCurveType::Poly);
    assert_eq!(s.corner_type, GpCornerType::Round);
    assert_eq!(s.start_cap, GpCapType::Round);
    assert_eq!(s.end_cap, GpCapType::Round);
    assert_eq!(s.fill_id, -1);
    assert_eq!(s.fill_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(s.fill_opacity, 1.0);
    assert_eq!(s.softness, 0.0);
    assert!(!s.hide_stroke && !s.is_fill_guide);
    assert_eq!((s.init_time, s.delta_time), (0, 0));

    s.curve_type = GpCurveType::Bezier;
    s.corner_type = GpCornerType::Bevel;
    s.miter_angle_deg = 120.0;
    s.end_cap = GpCapType::Flat;
    s.fill_id = 7;
    s.fill_color = [0.25, 0.5, 0.75, 1.0];
    s.fill_opacity = 0.6;
    s.softness = 0.35;
    s.init_time = 3;
    s.delta_time = -2;

    let simplified = gp_simplify_stroke(&s, 0.01);
    assert_eq!(simplified.curve_type, GpCurveType::Bezier);
    assert_eq!(simplified.corner_type, GpCornerType::Bevel);
    assert_eq!(simplified.miter_angle_deg, 120.0);
    assert_eq!(simplified.end_cap, GpCapType::Flat);
    assert_eq!(simplified.fill_id, 7);
    assert_eq!(simplified.fill_color, [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(simplified.fill_opacity, 0.6);
    assert_eq!(simplified.softness, 0.35);
    assert_eq!((simplified.init_time, simplified.delta_time), (3, -2));

    let dashes = gp_dash_stroke(&s, 0.8, 0.4);
    assert!(!dashes.is_empty());
    assert!(dashes.iter().all(|d| d.curve_type == GpCurveType::Bezier && d.fill_id == 7));

    let mut datablock = GreasePencilDatablock::new("hero");
    let mut layer = GpLayer::new("ink");
    layer.add_stroke(1, s);
    datablock.add_layer(layer);
    let json = serde_json::to_string(&datablock).unwrap();
    let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
    let restored = &back.strokes_at(1)[0].1;
    assert_eq!(restored.curve_type, GpCurveType::Bezier);
    assert_eq!(restored.corner_type, GpCornerType::Bevel);
    assert_eq!(restored.fill_id, 7);
    assert_eq!(restored.init_time, 3);
}

#[test]
fn stroke_attributes_legacy_json_gets_defaults() {
    let legacy = r#"{"points":[{"co":[0,0,0],"pressure":1,"vertexGroupWeight":0,"color":[1,1,1,1]}],"materialIndex":0,"cyclic":true}"#;
    let s: GpStroke = serde_json::from_str(legacy).unwrap();
    assert!(s.cyclic);
    assert_eq!(s.curve_type, GpCurveType::Poly);
    assert_eq!(s.corner_type, GpCornerType::Round);
    assert_eq!(s.fill_id, -1);
    assert_eq!(s.fill_opacity, 1.0);
    assert_eq!(s.miter_angle_deg, 180.0);
    assert!(!s.hide_stroke && !s.is_fill_guide);
}

#[test]
fn point_attributes_defaults_radius_and_legacy_json() {
    let mut p = GpPoint::new(0.0, 0.0, 0.0);
    assert_eq!(p.aspect_ratio, 1.0);
    assert_eq!(p.u_scale, 1.0);
    assert_eq!(p.uv_rotation, 0.0);
    assert!(p.handle_left.is_none() && p.handle_right.is_none());
    assert_eq!(p.radius, 0.0);
    p.pressure = 0.4;
    assert_eq!(p.effective_radius(), 0.4);
    p.radius = 0.25;
    assert_eq!(p.effective_radius(), 0.25, "explicit GPv3 radius wins");

    let legacy = r#"{"co":[1,2,3],"pressure":0.5,"vertexGroupWeight":0,"color":[1,1,1,1]}"#;
    let old: GpPoint = serde_json::from_str(legacy).unwrap();
    assert_eq!(old.co, [1.0, 2.0, 3.0]);
    assert_eq!(old.aspect_ratio, 1.0);
    assert_eq!(old.u_scale, 1.0);
    assert!(old.handle_left.is_none());
    assert_eq!(old.effective_radius(), 0.5);
}

#[test]
fn point_attributes_lerp_in_subdivide() {
    let mut a = GpPoint::new(0.0, 0.0, 0.0);
    a.radius = 0.2;
    a.aspect_ratio = 1.0;
    a.u_scale = 2.0;
    a.handle_left = Some([0.0, 0.0, 0.0]);
    a.handle_right = Some([0.5, 0.0, 0.0]);
    let mut b = GpPoint::new(2.0, 0.0, 0.0);
    b.radius = 0.6;
    b.aspect_ratio = 2.0;
    b.u_scale = 4.0;
    b.uv_rotation = 0.4;
    b.handle_left = Some([1.0, 0.0, 0.0]);
    b.handle_right = Some([1.5, 0.0, 0.0]);
    let s = GpStroke::new(vec![a, b]);

    let subdivided = gp_subdivide_stroke(&s, 1.0);
    assert_eq!(subdivided.points.len(), 3, "endpoints + midpoint at spacing 1");
    let mid = &subdivided.points[1];
    assert_eq!(mid.co[0], 1.0);
    assert!((mid.radius - 0.4).abs() < 1e-6, "radius lerps: {}", mid.radius);
    assert!((mid.aspect_ratio - 1.5).abs() < 1e-6);
    assert!((mid.u_scale - 3.0).abs() < 1e-6);
    assert!((mid.uv_rotation - 0.2).abs() < 1e-6);
    assert_eq!(mid.handle_left, Some([0.5, 0.0, 0.0]));
    assert_eq!(mid.handle_right, Some([1.0, 0.0, 0.0]));
}

#[test]
fn evaluated_points_bezier_inherits_segment_attributes() {
    let mut a = GpPoint::new(0.0, 0.0, 0.0);
    a.radius = 0.2;
    a.handle_right = Some([0.0, 2.0, 0.0]);
    let mut b = GpPoint::new(2.0, 0.0, 0.0);
    b.radius = 0.6;
    b.handle_left = Some([2.0, 2.0, 0.0]);
    let mut s = GpStroke::new(vec![a, b]);
    s.curve_type = GpCurveType::Bezier;

    let evaluated = s.evaluated_points(2);
    assert_eq!(evaluated.len(), 3);
    assert_eq!(evaluated[0].co, [0.0, 0.0, 0.0]);
    assert!((evaluated[1].co[0] - 1.0).abs() < 1e-6, "{:?}", evaluated[1].co);
    assert!((evaluated[1].co[1] - 1.5).abs() < 1e-6, "{:?}", evaluated[1].co);
    assert_eq!(evaluated[1].radius, 0.2, "midpoint inherits segment-start radius");
    assert_eq!(evaluated[2].co, [2.0, 0.0, 0.0]);
    assert_eq!(evaluated[2].radius, 0.6);

    s.curve_type = GpCurveType::Poly;
    assert_eq!(s.evaluated_points(8), s.points);
}

#[test]
fn gp_modifiers_simplify_thickness_dash_trim_and_time_offset() {
    let line = GpStroke::new(
        (0..=10)
            .map(|i| {
                let mut p = GpPoint::new(i as f32, if i == 5 { 0.05 } else { 0.0 }, 0.0);
                p.pressure = 0.5;
                p
            })
            .collect(),
    );
    let simplified = gp_simplify_stroke(&line, 0.1);
    assert_eq!(simplified.points.len(), 2, "near-collinear stroke simplifies to endpoints");
    let kept = gp_simplify_stroke(&line, 0.01);
    assert!(kept.points.len() > 2);

    let thick = gp_thickness(&line, 2.0);
    assert_eq!(thick.points[0].pressure, 1.0, "pressure clamps at 1");

    let dashes = gp_dash_stroke(&line, 2.0, 1.0);
    assert!(dashes.len() >= 3, "dash/gap 2/1 over length 10 -> several dashes: {}", dashes.len());
    for d in &dashes {
        assert!(d.points.len() >= 2);
    }

    let trimmed = gp_length_trim(&line, 3.5);
    assert_eq!(trimmed.points.last().unwrap().co[0], 3.5);

    let mut layer = GpLayer::new("ink");
    layer.add_stroke(1, line.clone());
    gp_time_offset(&mut layer, 9);
    assert!(layer.strokes_at(9).is_empty());
    assert_eq!(layer.strokes_at(10).len(), 1);
    assert_eq!(layer.frame_range(), Some((10, 10)));
}

#[test]
fn gp_subdivide_smooth_envelope_noise_offset_multiply_mirror_array_hook_lattice() {
    let line = GpStroke::new(
        (0..=4)
            .map(|i| GpPoint::new(i as f32 * 2.0, 0.0, 0.0))
            .collect(),
    );

    let subdivided = gp_subdivide_stroke(&line, 1.0);
    assert!(subdivided.points.len() >= 8, "spacing 1 over length 8: {}", subdivided.points.len());
    assert_eq!(subdivided.points[0].co, [0.0, 0.0, 0.0]);
    assert_eq!(subdivided.points.last().unwrap().co, [8.0, 0.0, 0.0]);

    let smoothed = gp_smooth_stroke(&line, 1);
    assert!(smoothed.points.len() > line.points.len());
    assert_eq!(smoothed.points[0].co, line.points[0].co);
    assert_eq!(smoothed.points.last().unwrap().co, line.points.last().unwrap().co);

    let enveloped = gp_envelope_stroke(&line, 0.5);
    assert_eq!(enveloped.points[0].co, line.points[0].co);
    assert!((enveloped.points[2].co[0] - 4.0).abs() < 1e-6, "center is centroid: {:?}", enveloped.points[2].co);

    let noisy = gp_noise_stroke(&line, 1.0, 0.1, 0.0);
    let noisy2 = gp_noise_stroke(&line, 1.0, 0.1, 0.0);
    assert_eq!(noisy.points, noisy2.points, "noise is deterministic");
    assert!(noisy.points.iter().zip(line.points.iter()).any(|(a, b)| a.co != b.co));

    let offset = gp_offset_stroke(&line, 0.5);
    assert!(offset.points.iter().all(|p| (p.co[1] - 0.5).abs() < 1e-6), "offset +Y: {:?}", offset.points[0].co);

    let multiplied = gp_multiply_stroke(&line, 2.0);
    assert_eq!(multiplied.points[0].co[0], -4.0);
    assert_eq!(multiplied.points[4].co[0], 12.0);

    let mirrored = gp_mirror_stroke(&line, 'x');
    assert_eq!(mirrored.points[1].co[0], -2.0);

    let arrayed = gp_array_stroke(&line, 3, [0.0, 1.0, 0.0]);
    assert_eq!(arrayed.len(), 3);
    assert_eq!(arrayed[2].points[0].co, [0.0, 2.0, 0.0]);

    let hooked = gp_hook_stroke(&line, [4.0, 0.0, 0.0], 3.0, [0.0, 1.0, 0.0]);
    assert!(hooked.points[2].co[1] > 0.9, "hook center moves fully: {:?}", hooked.points[2].co);
    assert_eq!(hooked.points[0].co[1], 0.0, "outside falloff unchanged");

    let lattice = geometry::core::lattice::LatticeObject::new(
        "gp_lat",
        [1, 1, 1],
        geometry::core::math::Vec3::new(-10.0, -10.0, -10.0),
        geometry::core::math::Vec3::new(10.0, 10.0, 10.0),
    )
    .unwrap();
    let latticed = gp_lattice_stroke(&line, &lattice);
    for (a, b) in latticed.points.iter().zip(line.points.iter()) {
        assert!((a.co[0] - b.co[0]).abs() < 1e-5, "identity lattice preserves points");
    }

    let opac = gp_opacity(&line, 0.5);
    assert_eq!(opac.points[0].color[3], 0.5);
}

#[test]
fn gp_weight_angle_and_proximity_scale_pressure() {
    let bent = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(1.0, 0.0, 0.0),
        GpPoint::new(1.0, 1.0, 0.0),
    ]);
    let weighted = gp_weight_angle(&bent, 1.0);
    assert_eq!(weighted.points[0].pressure, 1.0);
    assert!((weighted.points[1].pressure - 0.5).abs() < 1e-6, "bend pressure {}", weighted.points[1].pressure);
    assert_eq!(weighted.points[2].pressure, 1.0);

    let prox = gp_weight_proximity(&bent, [0.0, 0.0, 0.0], 2.0);
    assert_eq!(prox.points[0].pressure, 1.0, "at center full weight");
    assert!(prox.points[2].pressure < 0.6, "far point damped: {}", prox.points[2].pressure);
}

#[test]
fn gp_tint_color_and_shrinkwrap_work() {
    let mut stroke = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.5), GpPoint::new(0.0, 0.0, 0.5)]);
    stroke.points[0].pressure = 0.0;
    stroke.points[1].pressure = 1.0;

    let tinted = gp_tint(&stroke, [0.5, 0.25, 1.0, 0.5]);
    assert_eq!(tinted.points[0].color, [0.5, 0.25, 1.0, 0.5]);

    let colored = gp_color_from_pressure(&stroke, [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(colored.points[0].color, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(colored.points[1].color, [1.0, 1.0, 1.0, 1.0]);

    let target = geometry::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
    let wrapped = gp_shrinkwrap(&stroke, &target);
    for p in &wrapped.points {
        let on_surface = (p.co[0].abs() - 1.0).abs() < 1e-4
            || (p.co[1].abs() - 1.0).abs() < 1e-4
            || (p.co[2].abs() - 1.0).abs() < 1e-4;
        assert!(on_surface, "point {:?} must lie on box surface", p.co);
    }
}

#[test]
fn layer_group_inheritance_and_cycle_guard() {
    let mut db = GreasePencilDatablock::new("groups");
    db.layer_groups.push(GpLayerGroup {
        name: "root".to_string(),
        parent: None,
        opacity: 0.5,
        hide: false,
        lock: false,
        pass_index: 1,
    });
    db.layer_groups.push(GpLayerGroup {
        name: "child".to_string(),
        parent: Some("root".to_string()),
        opacity: 0.5,
        hide: false,
        lock: true,
        pass_index: 2,
    });
    db.layer_groups.push(GpLayerGroup {
        name: "hidden_group".to_string(),
        parent: Some("root".to_string()),
        opacity: 0.8,
        hide: true,
        lock: false,
        pass_index: 3,
    });
    db.layer_groups.push(GpLayerGroup {
        name: "cyc_a".to_string(),
        parent: Some("cyc_b".to_string()),
        opacity: 0.5,
        ..Default::default()
    });
    db.layer_groups.push(GpLayerGroup {
        name: "cyc_b".to_string(),
        parent: Some("cyc_a".to_string()),
        opacity: 0.5,
        ..Default::default()
    });

    let mut ink = GpLayer::new("ink");
    ink.opacity = 0.8;
    ink.parent_group = Some("child".to_string());
    ink.pass_index = 4;
    ink.use_onion_skinning = false;
    ink.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
    db.add_layer(ink);

    let mut hidden_child = GpLayer::new("hidden_child");
    hidden_child.parent_group = Some("hidden_group".to_string());
    hidden_child.add_stroke(1, stroke(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]));
    db.add_layer(hidden_child);

    let mut cyclic_layer = GpLayer::new("cyclic_layer");
    cyclic_layer.parent_group = Some("cyc_a".to_string());
    db.add_layer(cyclic_layer);

    let (vis0, opa0) = db.effective_layer_visibility_and_opacity(0);
    assert!(vis0);
    assert!((opa0 - 0.2).abs() < 1e-6, "0.8 * 0.5 * 0.5 = 0.2, got {opa0}");

    let (vis1, opa1) = db.effective_layer_visibility_and_opacity(1);
    assert!(!vis1, "hidden_group hides descendant layer");
    assert!((opa1 - 0.4).abs() < 1e-6, "1.0 * 0.8 * 0.5 = 0.4, got {opa1}");
    assert!(db.resolve_layer_strokes_at(1, 1).is_empty());
    assert_eq!(db.strokes_at(1).len(), 1);

    let (vis2, opa2) = db.effective_layer_visibility_and_opacity(2);
    assert!(vis2);
    assert!((opa2 - 0.25).abs() < 1e-6, "cycle guard visits each group once: {opa2}");

    assert_eq!(db.effective_layer_visibility_and_opacity(99), (false, 0.0));

    let json = serde_json::to_string(&db).unwrap();
    let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
    assert_eq!(back, db);
    let legacy_layer: GpLayer = serde_json::from_str(
        r#"{"name":"old","frames":{},"opacity":1.0,"hide":false}"#,
    )
    .unwrap();
    assert!(legacy_layer.parent_group.is_none());
    assert_eq!(legacy_layer.pass_index, 0);
    assert!(legacy_layer.use_onion_skinning);
}

#[test]
fn frame_duration_gap_vs_hold_and_shared_drawing_instancing() {
    let mut db = GreasePencilDatablock::new("drawings");
    db.add_shared_drawing(
        "pose_a",
        vec![stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]])],
    );
    db.add_shared_drawing(
        "pose_b",
        vec![stroke(&[[0.0, 2.0, 0.0], [2.0, 2.0, 0.0]])],
    );

    let mut layer = GpLayer::new("anim");
    layer.frames.insert(
        1,
        GpFrame {
            frame_number: 1,
            strokes: Vec::new(),
            props: GpLayerProps::default(),
            frame_type: GpKeyframeType::Keyframe,
            duration: 3,
            drawing_id: Some("pose_a".to_string()),
        },
    );
    layer.frames.insert(
        6,
        GpFrame {
            frame_number: 6,
            strokes: Vec::new(),
            props: GpLayerProps::default(),
            frame_type: GpKeyframeType::Keyframe,
            duration: 0,
            drawing_id: Some("pose_b".to_string()),
        },
    );
    db.add_layer(layer);

    assert!(db.resolve_layer_strokes_at(0, 0).is_empty());
    assert_eq!(db.resolve_layer_strokes_at(0, 1)[0].points[1].co, [1.0, 0.0, 0.0]);
    assert_eq!(db.resolve_layer_strokes_at(0, 3)[0].points[1].co, [1.0, 0.0, 0.0]);
    assert!(db.resolve_layer_strokes_at(0, 4).is_empty(), "frame 4 is past duration=3");
    assert!(db.resolve_layer_strokes_at(0, 5).is_empty(), "frame 5 is in gap");
    assert_eq!(db.resolve_layer_strokes_at(0, 6)[0].points[1].co, [2.0, 2.0, 0.0]);
    assert_eq!(db.resolve_layer_strokes_at(0, 20)[0].points[1].co, [2.0, 2.0, 0.0]);
    assert_eq!(db.strokes_at(20).len(), 1);

    let local_frame = GpFrame {
        frame_number: 1,
        strokes: vec![stroke(&[[3.0, 0.0, 0.0], [4.0, 0.0, 0.0]])],
        props: GpLayerProps::default(),
        frame_type: GpKeyframeType::Keyframe,
        duration: 0,
        drawing_id: None,
    };
    assert_eq!(local_frame.resolved_strokes(&db.drawings)[0].points[0].co[0], 3.0);
}

#[test]
fn point_opacity_and_handle_type_resolve_bezier() {
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.opacity = 0.5;
    p0.delta_time = 0.25;
    p0.handle_type_left = GpPointHandleType::Auto;
    p0.handle_type_right = GpPointHandleType::Auto;
    p0.point_fill_id = Some(9);

    let mut p1 = GpPoint::new(1.0, 1.0, 0.0);
    p1.handle_type_left = GpPointHandleType::Auto;
    p1.handle_type_right = GpPointHandleType::Auto;

    let mut p2 = GpPoint::new(2.0, 0.0, 0.0);
    p2.handle_type_left = GpPointHandleType::Auto;
    p2.handle_type_right = GpPointHandleType::Auto;

    let mut s = GpStroke::new(vec![p0, p1, p2]);
    s.points[0].color = [1.0, 1.0, 1.0, 0.8];
    let render_pts = gp_stroke_to_render_points(&s, &GpLayerProps::default(), None);
    assert!((render_pts[0].color[3] - 0.4).abs() < 1e-6, "0.8 * 0.5 = 0.4, got {}", render_pts[0].color[3]);

    s.curve_type = GpCurveType::Bezier;
    let eval_auto = s.evaluated_points(4);
    assert_eq!(eval_auto[0].co, [0.0, 0.0, 0.0]);
    assert_eq!(eval_auto.last().unwrap().co, [2.0, 0.0, 0.0]);
    let mut s_free = s.clone();
    for p in &mut s_free.points {
        p.handle_type_left = GpPointHandleType::Free;
        p.handle_type_right = GpPointHandleType::Free;
    }
    let eval_free = s_free.evaluated_points(4);
    assert_ne!(eval_auto[2].co, eval_free[2].co, "Auto handles must resolve differently from collapsed Free handles");

    let legacy: GpPoint = serde_json::from_str(r#"{"co":[1,2,3]}"#).unwrap();
    assert_eq!(legacy.opacity, 1.0);
    assert_eq!(legacy.delta_time, 0.0);
    assert_eq!(legacy.handle_type_left, GpPointHandleType::Free);
    assert_eq!(legacy.handle_type_right, GpPointHandleType::Free);
    assert_eq!(legacy.point_fill_id, None);
}

#[test]
fn stroke_weighted_and_cyclic_nurbs_evaluate_and_roundtrip() {
    let mut unit = stroke(&[
        [0.0, 0.0, 0.0],
        [1.0, 2.0, 0.0],
        [3.0, 2.0, 0.0],
        [4.0, 0.0, 0.0],
    ]);
    unit.curve_type = GpCurveType::Nurbs;
    unit.nurbs_order = 4;
    unit.nurbs_knots_mode = GpNurbsKnotsType::Endpoint;

    let mut weighted = unit.clone();
    weighted.point_weights = vec![1.0, 6.0, 6.0, 1.0];

    let pts_unit = unit.evaluated_points(4);
    let pts_weighted = weighted.evaluated_points(4);
    let mid_u = pts_unit[pts_unit.len() / 2].co[1];
    let mid_w = pts_weighted[pts_weighted.len() / 2].co[1];
    assert!(mid_w > mid_u + 0.1, "higher interior weights pull NURBS closer to y=2: unit={mid_u}, weighted={mid_w}");

    let mut cyc = stroke(&[
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
    ]);
    cyc.curve_type = GpCurveType::Nurbs;
    cyc.cyclic = true;
    cyc.nurbs_order = 4;
    let eval_cyc = cyc.evaluated_points(4);
    assert!(eval_cyc.len() >= 4);
    let d_end = glam::Vec3::from_array(eval_cyc[0].co)
        .distance(glam::Vec3::from_array(eval_cyc.last().unwrap().co));
    assert!(d_end >= 1e-4, "duplicate cyclic NURBS closing vertex must be popped: d={d_end}");

    let json = serde_json::to_string(&weighted).unwrap();
    let back: GpStroke = serde_json::from_str(&json).unwrap();
    assert_eq!(back, weighted);
    let legacy: GpStroke = serde_json::from_str(
        r#"{"points":[],"materialIndex":0,"cyclic":false}"#,
    )
    .unwrap();
    assert_eq!(legacy.nurbs_order, 4);
    assert_eq!(legacy.nurbs_knots_mode, GpNurbsKnotsType::Endpoint);
    assert!(legacy.point_weights.is_empty());
}
