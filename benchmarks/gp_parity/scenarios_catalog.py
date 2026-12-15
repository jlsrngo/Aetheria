"""Canonical Grease Pencil v3 benchmark scenario catalog (input-only specs).

Defines identical scene inputs (Z-up world coordinates, Blender camera/lens,
lights, materials, layers, frames, drawings, curves, modifiers, Shader FX,
and 3D meshes/armatures) consumed by BOTH Blender 5.3.1 (via
``generate_blender_gp_fixtures.py``) and Aetheria (via Rust parity harness).

No expected outputs are stored here: Blender computes the ground-truth
reference geometry JSON and EEVEE golden PNG renders independently.
"""

import math


def pt(co, radius=0.05, opacity=1.0, color=(1.0, 1.0, 1.0, 1.0), hl=None, hr=None, htl="FREE", htr="FREE", vgroup=None):
    p = {
        "co": [float(co[0]), float(co[1]), float(co[2])],
        "radius": float(radius),
        "opacity": float(opacity),
        "color": [float(c) for c in color],
        "handle_type_left": htl,
        "handle_type_right": htr,
    }
    if hl is not None:
        p["handle_left"] = [float(hl[0]), float(hl[1]), float(hl[2])]
    if hr is not None:
        p["handle_right"] = [float(hr[0]), float(hr[1]), float(hr[2])]
    if vgroup:
        p["vgroup"] = dict(vgroup)
    return p


def stroke(
    points,
    material_index=0,
    cyclic=False,
    curve_type="POLY",
    start_cap="ROUND",
    end_cap="ROUND",
    miter_angle_deg=180.0,
    fill_id=-1,
    fill_color=(0.0, 0.0, 0.0, 0.0),
    fill_opacity=0.0,
    hide_stroke=False,
    is_fill_guide=False,
    softness=0.0,
    alignment="LINE",
    dots=False,
    holdout=False,
    depth_order_3d=False,
    use_lights=False,
    nurbs_order=4,
    nurbs_knots="ENDPOINT",
    curve_resolution=None,
):
    return {
        "points": points,
        "material_index": material_index,
        "cyclic": cyclic,
        "curve_type": curve_type,
        "start_cap": start_cap,
        "end_cap": end_cap,
        "miter_angle_deg": float(miter_angle_deg),
        "fill_id": int(fill_id),
        "fill_color": [float(c) for c in fill_color],
        "fill_opacity": float(fill_opacity),
        "hide_stroke": bool(hide_stroke),
        "is_fill_guide": bool(is_fill_guide),
        "softness": float(softness),
        "alignment": alignment,
        "dots": bool(dots),
        "holdout": bool(holdout),
        "depth_order_3d": bool(depth_order_3d),
        "use_lights": bool(use_lights),
        "nurbs_order": int(nurbs_order),
        "nurbs_knots": nurbs_knots,
        "curve_resolution": int(curve_resolution) if curve_resolution is not None else (8 if curve_type != "POLY" else None),
    }


def mat(
    name,
    stroke_color=(1.0, 0.0, 0.0, 1.0),
    fill_color=(0.0, 0.0, 0.0, 0.0),
    show_stroke=True,
    show_fill=False,
    mode="LINE",
    alignment="STROKE",
    holdout_stroke=False,
    holdout_fill=False,
    vertex_color_mix=1.0,
    fill_style="SOLID",
    fill_flip_colors=False,
    gradient_type="LINEAR",
    mix_color=(0.1, 0.3, 0.95, 1.0),
    mix_factor=None,
    stroke_style="SOLID",
    mix_stroke_factor=None,
    texture_offset=(-0.5, 0.0),
    texture_scale=(1.0, 1.0),
    texture_angle=0.0,
    texture_clamp=False,
    pixel_size=100.0,
    placement_mode=None,
    placement_radius_spacing=100.0,
    stroke_texture=None,
    fill_texture=None,
):
    out = {
        "name": name,
        "stroke_color": [float(c) for c in stroke_color],
        "fill_color": [float(c) for c in fill_color],
        "show_stroke": bool(show_stroke),
        "show_fill": bool(show_fill),
        "mode": mode,
        "alignment": alignment,
        "holdout_stroke": bool(holdout_stroke),
        "holdout_fill": bool(holdout_fill),
        "vertex_color_mix": float(vertex_color_mix),
        "fill_style": fill_style,
        "fill_flip_colors": bool(fill_flip_colors),
        "gradient_type": gradient_type,
        "mix_color": [float(c) for c in mix_color],
        "mix_factor": float(mix_factor) if mix_factor is not None else float(vertex_color_mix),
        "stroke_style": stroke_style,
        "texture_offset": [float(texture_offset[0]), float(texture_offset[1])],
        "texture_scale": [float(texture_scale[0]), float(texture_scale[1])],
        "texture_angle": float(texture_angle),
        "texture_clamp": bool(texture_clamp),
        "pixel_size": float(pixel_size),
        "placement_radius_spacing": float(placement_radius_spacing),
    }
    if mix_stroke_factor is not None:
        out["mix_stroke_factor"] = float(mix_stroke_factor)
    if placement_mode is not None:
        out["placement_mode"] = placement_mode
    if stroke_texture is not None:
        out["stroke_texture"] = stroke_texture
    if fill_texture is not None:
        out["fill_texture"] = fill_texture
    return out


def cam(eye=(0.0, -3.5, 0.0), target=(0.0, 0.0, 0.0), up=(0.0, 0.0, 1.0), fov_deg=38.0, ortho_height=None, near=0.05, far=120.0):
    return {
        "eye": [float(v) for v in eye],
        "target": [float(v) for v in target],
        "up": [float(v) for v in up],
        "fov_deg": float(fov_deg),
        "ortho_height": float(ortho_height) if ortho_height is not None else None,
        "near": float(near),
        "far": float(far),
    }


def base_scene(
    sid,
    category,
    title,
    layers,
    materials=None,
    modifiers=None,
    shader_fx=None,
    lights=None,
    meshes=None,
    armature=None,
    lattice=None,
    layer_groups=None,
    shared_drawings=None,
    camera=None,
    resolution=(128, 128),
    frame=0,
    depth_order_3d=False,
    check_geometry=True,
    check_pixels=True,
    geometry_mode="exact",
    extra_op=None,
    gap_reason=None,
):
    return {
        "id": sid,
        "category": category,
        "title": title,
        "resolution": [int(resolution[0]), int(resolution[1])],
        "frame": int(frame),
        "camera": camera or cam(),
        "lights": lights or [],
        "meshes": meshes or [],
        "armature": armature,
        "lattice": lattice,
        "materials": materials or [mat("InkRed", stroke_color=(1.0, 0.0, 0.0, 1.0), vertex_color_mix=1.0)],
        "layer_groups": layer_groups or [],
        "layers": layers,
        "shared_drawings": shared_drawings or {},
        "modifiers": modifiers or [],
        "shader_fx": shader_fx or [],
        "depth_order_3d": bool(depth_order_3d),
        "check_geometry": bool(check_geometry),
        "check_pixels": bool(check_pixels),
        "geometry_mode": geometry_mode,
        "extra_op": extra_op,
        "gap_reason": gap_reason,
    }


def layer_def(
    name,
    strokes=None,
    frames=None,
    opacity=1.0,
    hide=False,
    blend_mode="REGULAR",
    use_lights=False,
    parent_group=None,
    translation=(0.0, 0.0, 0.0),
    rotation_deg=(0.0, 0.0, 0.0),
    scale=(1.0, 1.0, 1.0),
    masks=None,
    pass_index=0,
    parent_bone=None,
):
    if frames is None:
        frames = {"0": {"duration": 0, "drawing_id": None, "strokes": strokes or []}}
    return {
        "name": name,
        "opacity": float(opacity),
        "hide": bool(hide),
        "blend_mode": blend_mode,
        "use_lights": bool(use_lights),
        "parent_group": parent_group,
        "translation": [float(v) for v in translation],
        "rotation_deg": [float(v) for v in rotation_deg],
        "scale": [float(v) for v in scale],
        "masks": masks or [],
        "pass_index": int(pass_index),
        "parent_bone": parent_bone,
        "frames": frames,
    }


def build_scenarios():
    scenarios = []

    # 1. Basic opaque horizontal red stroke (baseline)
    scenarios.append(base_scene(
        "01_basic_stroke",
        "Render Core",
        "Basic horizontal red opaque stroke (2 points, world radius=0.08)",
        layers=[layer_def("ink", [
            stroke([
                pt((-0.8, 0.0, 0.0), radius=0.08, color=(1.0, 0.0, 0.0, 1.0)),
                pt((0.8, 0.0, 0.0), radius=0.08, color=(1.0, 0.0, 0.0, 1.0)),
            ])
        ])],
    ))

    # 2. Tapered radius + opacity + Flat caps + Bevel/Sharp corners
    scenarios.append(base_scene(
        "02_tapered_caps_corners",
        "Render Core",
        "Variable radius, per-point opacity, flat caps, corner miter angle 60deg",
        layers=[layer_def("ink", [
            stroke([
                pt((-0.8, 0.0, -0.4), radius=0.03, opacity=1.0, color=(0.1, 0.8, 0.2, 1.0)),
                pt((-0.3, 0.0, 0.5), radius=0.14, opacity=0.5, color=(0.9, 0.9, 0.1, 1.0)),
                pt((0.3, 0.0, -0.5), radius=0.06, opacity=0.9, color=(0.1, 0.5, 0.95, 1.0)),
                pt((0.8, 0.0, 0.4), radius=0.11, opacity=0.4, color=(0.95, 0.2, 0.6, 1.0)),
            ], start_cap="FLAT", end_cap="FLAT", miter_angle_deg=60.0)
        ])],
    ))

    # 3. Transparency + non-primary midtone colors (sRGB/linear check)
    scenarios.append(base_scene(
        "03_transparency_midtone",
        "Render Core",
        "Semi-transparent overlapping midtone strokes",
        materials=[
            mat("BlueMat", stroke_color=(0.12, 0.42, 0.85, 1.0), vertex_color_mix=1.0),
            mat("OrangeMat", stroke_color=(0.88, 0.36, 0.08, 1.0), vertex_color_mix=1.0),
        ],
        layers=[
            layer_def("back", [
                stroke([
                    pt((-0.7, 0.05, -0.5), radius=0.16, opacity=0.65, color=(0.12, 0.42, 0.85, 1.0)),
                    pt((0.7, 0.05, 0.5), radius=0.16, opacity=0.65, color=(0.12, 0.42, 0.85, 1.0)),
                ], material_index=0)
            ]),
            layer_def("front", [
                stroke([
                    pt((-0.7, -0.05, 0.5), radius=0.16, opacity=0.55, color=(0.88, 0.36, 0.08, 1.0)),
                    pt((0.7, -0.05, -0.5), radius=0.16, opacity=0.55, color=(0.88, 0.36, 0.08, 1.0)),
                ], material_index=1)
            ]),
        ],
    ))

    # 4. Extreme bounds: 1-point dot, tiny radius 0.002, huge radius 0.35, 240-pt wave, near-plane straddle
    wave_pts = [
        pt((-0.9 + 1.8 * i / 239.0, 0.0, 0.35 + 0.15 * math.sin(i * 0.2)), radius=0.015, color=(1.0, 1.0, 0.0, 1.0))
        for i in range(240)
    ]
    scenarios.append(base_scene(
        "04_extreme_bounds",
        "Edge Cases",
        "1-pt dot, tiny radius 0.002, huge radius 0.35, 240-pt wave, near-plane clip",
        layers=[layer_def("extreme", [
            stroke([pt((-0.7, 0.0, -0.6), radius=0.12, color=(1.0, 0.0, 1.0, 1.0))]),
            stroke([pt((-0.7, 0.0, -0.2), radius=0.002, color=(0.0, 1.0, 1.0, 1.0)), pt((0.7, 0.0, -0.2), radius=0.002, color=(0.0, 1.0, 1.0, 1.0))]),
            stroke([pt((0.4, 0.0, -0.45), radius=0.35, color=(0.2, 0.3, 1.0, 0.8)), pt((0.6, 0.0, -0.45), radius=0.35, color=(0.2, 0.3, 1.0, 0.8))]),
            stroke(wave_pts),
            stroke([pt((-0.2, -3.48, -0.2), radius=0.03, color=(1.0, 0.5, 0.0, 1.0)), pt((0.2, 0.0, 0.1), radius=0.03, color=(1.0, 0.5, 0.0, 1.0))]),
        ])],
    ))

    # 5. Fill + Hole polygon (fill_id=1) + Fill+Stroke
    scenarios.append(base_scene(
        "05_fill_and_hole",
        "Fills",
        "Green filled outer square with inner hole (fill_id=1)",
        materials=[
            mat("GreenFillOnly", stroke_color=(0.0, 0.0, 0.0, 0.0), fill_color=(0.0, 0.85, 0.2, 1.0), show_stroke=False, show_fill=True, vertex_color_mix=0.0),
        ],
        layers=[layer_def("fills", [
            stroke([
                pt((-0.7, 0.0, -0.7), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
                pt((0.7, 0.0, -0.7), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
                pt((0.7, 0.0, 0.7), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
                pt((-0.7, 0.0, 0.7), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
            ], material_index=0, cyclic=True, fill_id=1, fill_color=(0.0, 0.85, 0.2, 1.0), fill_opacity=1.0, hide_stroke=True, is_fill_guide=True),
            stroke([
                pt((-0.28, 0.0, -0.28), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
                pt((0.28, 0.0, -0.28), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
                pt((0.28, 0.0, 0.28), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
                pt((-0.28, 0.0, 0.28), radius=0.01, color=(0.0, 0.85, 0.2, 1.0)),
            ], material_index=0, cyclic=True, fill_id=1, fill_color=(0.0, 0.85, 0.2, 1.0), fill_opacity=1.0, hide_stroke=True, is_fill_guide=True),
        ])],
    ))

    # 6. Material Styles (stroke + fill + vertex_color_mix)
    scenarios.append(base_scene(
        "06_material_styles",
        "Materials",
        "Material stroke_color, fill_color, show_stroke/show_fill, vertex color mix",
        materials=[
            mat("BothMat", stroke_color=(0.9, 0.1, 0.2, 1.0), fill_color=(0.2, 0.6, 0.9, 1.0), show_stroke=True, show_fill=True, vertex_color_mix=1.0),
            mat("StrokeOnly", stroke_color=(0.95, 0.85, 0.1, 1.0), show_stroke=True, show_fill=False, vertex_color_mix=0.0),
        ],
        layers=[layer_def("mat_layer", [
            stroke([
                pt((-0.6, 0.0, -0.4), radius=0.05, color=(1.0, 1.0, 1.0, 1.0)),
                pt((0.2, 0.0, -0.4), radius=0.05, color=(1.0, 1.0, 1.0, 1.0)),
                pt((0.2, 0.0, 0.4), radius=0.05, color=(0.1, 0.9, 0.2, 1.0)),
                pt((-0.6, 0.0, 0.4), radius=0.05, color=(0.1, 0.9, 0.2, 1.0)),
            ], material_index=0, cyclic=True, fill_id=1, fill_color=(0.2, 0.6, 0.9, 1.0), fill_opacity=0.85),
            stroke([
                pt((-0.4, -0.05, -0.7), radius=0.06, color=(0.95, 0.85, 0.1, 1.0)),
                pt((0.8, -0.05, 0.7), radius=0.06, color=(0.95, 0.85, 0.1, 1.0)),
            ], material_index=1),
        ])],
    ))

    # 7. Dots & Squares alignment
    scenarios.append(base_scene(
        "07_dots_and_squares",
        "Render Core",
        "Dots (OBJECT align) and Squares (STROKE align) with hardness=0.5",
        materials=[
            mat("DotsMat", stroke_color=(1.0, 0.2, 0.2, 1.0), mode="DOTS", alignment="OBJECT", vertex_color_mix=1.0),
            mat("SquaresMat", stroke_color=(0.2, 0.8, 1.0, 1.0), mode="SQUARES", alignment="STROKE", vertex_color_mix=1.0),
        ],
        layers=[layer_def("dots_sq", [
            stroke([pt((-0.6 + 0.4 * i, 0.0, 0.35), radius=0.10, color=(1.0, 0.2, 0.2, 1.0)) for i in range(4)], material_index=0, alignment="OBJECT", dots=True, softness=0.5),
            stroke([pt((-0.6 + 0.4 * i, 0.0, -0.35 + 0.12 * (i % 2)), radius=0.10, color=(0.2, 0.8, 1.0, 1.0)) for i in range(4)], material_index=1, alignment="STROKE", dots=False, softness=0.5),
        ])],
    ))

    # 8. Multi-layer Blend Modes (REGULAR, MULTIPLY, ADD, SUBTRACT, DIVIDE, HARDLIGHT)
    def bar_stroke(z, color):
        return stroke([
            pt((-0.75, -0.02, z), radius=0.11, color=color),
            pt((0.75, -0.02, z), radius=0.11, color=color),
        ], material_index=1)

    scenarios.append(base_scene(
        "08_multi_layer_blend_modes",
        "Compositing",
        "All 6 Blender GP layer blend modes over grey/cyan backdrop",
        materials=[
            mat("WhiteFill", stroke_color=(1.0, 1.0, 1.0, 1.0), fill_color=(0.45, 0.65, 0.75, 1.0), show_stroke=False, show_fill=True, vertex_color_mix=1.0),
            mat("BarInk", stroke_color=(1.0, 1.0, 1.0, 1.0), show_stroke=True, show_fill=False, vertex_color_mix=1.0),
        ],
        layers=[
            layer_def("backdrop", [
                stroke([
                    pt((-0.9, 0.05, -0.9), radius=0.01, color=(0.45, 0.65, 0.75, 1.0)),
                    pt((0.9, 0.05, -0.9), radius=0.01, color=(0.45, 0.65, 0.75, 1.0)),
                    pt((0.9, 0.05, 0.9), radius=0.01, color=(0.45, 0.65, 0.75, 1.0)),
                    pt((-0.9, 0.05, 0.9), radius=0.01, color=(0.45, 0.65, 0.75, 1.0)),
                ], cyclic=True, fill_id=1, fill_color=(0.45, 0.65, 0.75, 1.0), fill_opacity=1.0, hide_stroke=True, is_fill_guide=True),
            ]),
            layer_def("add_l", [bar_stroke(0.60, (0.5, 0.3, 0.2, 1.0))], opacity=0.85, blend_mode="ADD"),
            layer_def("mul_l", [bar_stroke(0.30, (0.8, 0.2, 0.2, 1.0))], opacity=0.85, blend_mode="MULTIPLY"),
            layer_def("sub_l", [bar_stroke(0.00, (0.2, 0.4, 0.2, 1.0))], opacity=0.85, blend_mode="SUBTRACT"),
            layer_def("div_l", [bar_stroke(-0.30, (0.7, 0.7, 0.8, 1.0))], opacity=0.85, blend_mode="DIVIDE"),
            layer_def("hl_l", [bar_stroke(-0.60, (0.85, 0.4, 0.15, 1.0))], opacity=0.85, blend_mode="HARDLIGHT"),
        ],
        check_geometry=False,
    ))

    # 9. Multi-mask + invert mask
    scenarios.append(base_scene(
        "09_multi_mask_invert",
        "Layers & Masks",
        "Ink bar clipped by band mask + inverted punch cutout mask",
        layers=[
            layer_def("band", [
                stroke([pt((0.0, 0.05, -0.6), radius=0.35, color=(0.25, 0.25, 0.35, 1.0)), pt((0.0, 0.05, 0.6), radius=0.35, color=(0.25, 0.25, 0.35, 1.0))])
            ], hide=False),
            layer_def("punch", [
                stroke([pt((0.15, 0.03, -0.5), radius=0.09, color=(0.18, 0.18, 0.25, 1.0)), pt((0.15, 0.03, 0.5), radius=0.09, color=(0.18, 0.18, 0.25, 1.0))])
            ], hide=False),
            layer_def("ink", [
                stroke([pt((-0.7, 0.0, 0.0), radius=0.14, color=(1.0, 0.0, 0.0, 1.0)), pt((0.7, 0.0, 0.0), radius=0.14, color=(1.0, 0.0, 0.0, 1.0))])
            ], masks=[{"layer_name": "band", "invert": False}, {"layer_name": "punch", "invert": True}]),
        ],
    ))

    # 10. Holdout material layer
    scenarios.append(base_scene(
        "10_holdout_layer",
        "Render Core",
        "Upper holdout stroke erases lower blue layer cleanly to alpha=0",
        materials=[
            mat("BlueInk", stroke_color=(0.0, 0.2, 1.0, 1.0), vertex_color_mix=1.0),
            mat("HoldoutMat", stroke_color=(0.0, 0.0, 0.0, 1.0), holdout_stroke=True, vertex_color_mix=1.0),
        ],
        layers=[
            layer_def("base", [
                stroke([pt((-0.7, 0.05, 0.0), radius=0.16, color=(0.0, 0.2, 1.0, 1.0)), pt((0.7, 0.05, 0.0), radius=0.16, color=(0.0, 0.2, 1.0, 1.0))], material_index=0)
            ]),
            layer_def("cutter", [
                stroke([pt((0.15, 0.0, -0.5), radius=0.10, color=(0.0, 0.0, 0.0, 1.0)), pt((0.15, 0.0, 0.5), radius=0.10, color=(0.0, 0.0, 0.0, 1.0))], material_index=1, holdout=True)
            ]),
        ],
    ))

    # 11. Layer group + 2D/3D layer transforms (translation, rotation_z, scale)
    scenarios.append(base_scene(
        "11_layer_group_transforms",
        "Datablock",
        "LayerGroup hierarchy + layer translation, Z-rotation 30deg, non-uniform scale",
        layer_groups=[{"name": "fg_group", "parent": None, "opacity": 1.0, "hide": False}],
        layers=[
            layer_def(
                "transformed",
                [stroke([
                    pt((-0.5, 0.0, -0.2), radius=0.06, color=(0.9, 0.2, 0.4, 1.0)),
                    pt((0.5, 0.0, -0.2), radius=0.06, color=(0.9, 0.2, 0.4, 1.0)),
                    pt((0.0, 0.0, 0.4), radius=0.06, color=(0.2, 0.9, 0.4, 1.0)),
                ], cyclic=True)],
                parent_group="fg_group",
                translation=(0.25, 0.0, 0.1),
                rotation_deg=(0.0, 0.0, 30.0),
                scale=(1.2, 0.8, 1.0),
            ),
        ],
    ))

    # 12. Camera Transform (Oblique 3D Perspective Camera on 3D strokes)
    scenarios.append(base_scene(
        "12_camera_oblique_3d",
        "Camera",
        "Oblique 3D camera (fov=45) inspecting 3D XYZ strokes",
        camera=cam(eye=(1.9, -2.7, 1.4), target=(0.0, 0.0, 0.1), fov_deg=45.0),
        layers=[layer_def("wire3d", [
            stroke([pt((-0.6, -0.6, 0.0), 0.05, color=(1, 0, 0, 1)), pt((0.6, -0.6, 0.0), 0.05, color=(1, 0, 0, 1)), pt((0.6, 0.6, 0.0), 0.05, color=(1, 0, 0, 1)), pt((-0.6, 0.6, 0.0), 0.05, color=(1, 0, 0, 1))], cyclic=True),
            stroke([pt((0.0, 0.0, -0.6), 0.05, color=(0, 1, 0, 1)), pt((0.0, 0.0, 0.8), 0.05, color=(0, 0, 1, 1))]),
        ])],
    ))

    # 13. Orthographic Camera
    scenarios.append(base_scene(
        "13_camera_orthographic",
        "Camera",
        "Orthographic camera (ortho_height=2.4) over square stroke",
        camera=cam(eye=(0.0, -4.0, 0.0), target=(0.0, 0.0, 0.0), ortho_height=2.4),
        layers=[layer_def("ortho_box", [
            stroke([pt((-0.7, 0.0, -0.7), 0.06, color=(0.1, 0.9, 0.9, 1)), pt((0.7, 0.0, -0.7), 0.06, color=(0.1, 0.9, 0.9, 1)), pt((0.7, 0.0, 0.7), 0.06, color=(0.1, 0.9, 0.9, 1)), pt((-0.7, 0.0, 0.7), 0.06, color=(0.1, 0.9, 0.9, 1))], cyclic=True),
        ])],
    ))

    # 14. GP Lighting (Sun + Point + Spot, lit vs unlit layer)
    scenarios.append(base_scene(
        "14_gp_lighting_3d",
        "Lighting",
        "GP layer with use_lights=True under Sun + Point + Spot vs unlit layer",
        materials=[mat("WhiteMat", stroke_color=(0.9, 0.9, 0.9, 1.0), fill_color=(0.8, 0.8, 0.8, 1.0), show_stroke=True, show_fill=True, vertex_color_mix=1.0)],
        lights=[
            {"kind": "sun", "direction": (0.4, 0.6, -0.7), "color": (1.0, 0.95, 0.85), "intensity": 2.0},
            {"kind": "point", "position": (-0.6, -0.8, 0.4), "color": (0.2, 0.6, 1.0), "intensity": 12.0},
        ],
        layers=[
            layer_def("lit", [
                stroke([pt((-0.7, 0.0, 0.25), 0.11, color=(0.9, 0.9, 0.9, 1.0)), pt((0.7, 0.0, 0.25), 0.11, color=(0.9, 0.9, 0.9, 1.0))], use_lights=True),
            ], use_lights=True),
            layer_def("unlit", [
                stroke([pt((-0.7, 0.0, -0.35), 0.11, color=(0.9, 0.9, 0.9, 1.0)), pt((0.7, 0.0, -0.35), 0.11, color=(0.9, 0.9, 0.9, 1.0))], use_lights=False),
            ], use_lights=False),
        ],
    ))

    # 15. 3D Depth Occlusion against Mesh Cube
    scenarios.append(base_scene(
        "15_depth_order_3d_occlusion",
        "3D Depth Merge",
        "GP stroke depth_order_3d=True intersecting a 3D mesh cube",
        camera=cam(eye=(0.0, -3.6, 0.8), target=(0.0, 0.0, 0.0), fov_deg=40.0),
        meshes=[{"name": "OccluderCube", "kind": "cube", "size": 0.9, "location": (0.0, 0.0, 0.0), "color": (0.25, 0.5, 0.85, 1.0)}],
        lights=[{"kind": "sun", "direction": (0.4, 0.7, -0.6), "color": (1.0, 1.0, 1.0), "intensity": 2.5}],
        layers=[layer_def("depth3d", [
            stroke([pt((-1.0, -0.8, 0.0), 0.07, color=(1.0, 0.1, 0.1, 1.0)), pt((1.0, 0.8, 0.0), 0.07, color=(1.0, 0.1, 0.1, 1.0))], depth_order_3d=True),
        ])],
        depth_order_3d=True,
    ))

    # 16. Curves: Bezier with FREE/AUTO/VECTOR/ALIGN handles
    scenarios.append(base_scene(
        "16_curve_bezier_handles",
        "Curves",
        "Bezier S-curve & cyclic loop with explicit & auto handles",
        layers=[layer_def("bezier", [
            stroke([
                pt((-0.8, 0.0, 0.2), radius=0.05, color=(1, 0.2, 0.2, 1), hl=(-1.0, 0, 0.2), hr=(-0.4, 0, 0.9), htl="FREE", htr="FREE"),
                pt((0.0, 0.0, 0.2), radius=0.06, color=(1, 0.5, 0.2, 1), hl=(-0.2, 0, -0.6), hr=(0.1, 0, 0.6), htl="ALIGN", htr="ALIGN"),
                pt((0.8, 0.0, 0.2), radius=0.05, color=(1, 0.8, 0.2, 1), hl=(0.4, 0, -0.7), hr=(1.0, 0, 0.2), htl="FREE", htr="FREE"),
            ], curve_type="BEZIER"),
            stroke([
                pt((-0.4, 0.0, -0.5), radius=0.04, color=(0.2, 0.8, 1, 1), htl="AUTO", htr="AUTO"),
                pt((0.4, 0.0, -0.5), radius=0.04, color=(0.2, 0.8, 1, 1), htl="AUTO", htr="AUTO"),
                pt((0.0, 0.0, -0.15), radius=0.04, color=(0.2, 0.8, 1, 1), htl="VECTOR", htr="VECTOR"),
            ], cyclic=True, curve_type="BEZIER"),
        ])],
        geometry_mode="curve_sampled",
    ))

    # 17. Curves: Catmull-Rom & NURBS
    scenarios.append(base_scene(
        "17_curve_catmull_nurbs",
        "Curves",
        "Catmull-Rom wave and open+cyclic NURBS order=4 curves",
        layers=[layer_def("splines", [
            stroke([
                pt((-0.8, 0.0, 0.45), 0.04, color=(0.2, 1.0, 0.4, 1)),
                pt((-0.25, 0.0, 0.75), 0.04, color=(0.2, 1.0, 0.4, 1)),
                pt((0.25, 0.0, 0.25), 0.04, color=(0.2, 1.0, 0.4, 1)),
                pt((0.8, 0.0, 0.55), 0.04, color=(0.2, 1.0, 0.4, 1)),
            ], curve_type="CATMULL_ROM"),
            stroke([
                pt((-0.6, 0.0, -0.6), 0.04, color=(1.0, 0.4, 0.9, 1)),
                pt((0.6, 0.0, -0.6), 0.04, color=(1.0, 0.4, 0.9, 1)),
                pt((0.6, 0.0, -0.1), 0.04, color=(1.0, 0.4, 0.9, 1)),
                pt((-0.6, 0.0, -0.1), 0.04, color=(1.0, 0.4, 0.9, 1)),
            ], cyclic=True, curve_type="NURBS", nurbs_order=4, nurbs_knots="ENDPOINT"),
        ])],
        geometry_mode="curve_sampled",
    ))

    # 18a-d. Simplify Modifier (all 4 modes)
    cluster_stroke = stroke([
        pt((0.0, 0.0, 0.0), 0.05, color=(1, 0.2, 0.2, 1)),
        pt((0.1, 0.0, 0.02), 0.05, color=(1, 0.2, 0.2, 1)),
        pt((0.2, 0.0, 0.01), 0.05, color=(1, 0.2, 0.2, 1)),
        pt((0.7, 0.0, 0.4), 0.05, color=(1, 0.2, 0.2, 1)),
        pt((1.2, 0.0, 0.0), 0.05, color=(1, 0.2, 0.2, 1)),
    ])
    for suffix, mod_spec in [
        ("18a_mod_simplify_fixed", {"type": "SIMPLIFY", "mode": "FIXED", "step": 1}),
        ("18b_mod_simplify_adaptive", {"type": "SIMPLIFY", "mode": "ADAPTIVE", "factor": 0.12}),
        ("18c_mod_simplify_sample", {"type": "SIMPLIFY", "mode": "SAMPLE", "length": 0.25}),
        ("18d_mod_simplify_merge", {"type": "SIMPLIFY", "mode": "MERGE", "distance": 0.15}),
    ]:
        # Center stroke near origin by shifting -0.6 in X
        centered = stroke([pt((p["co"][0] - 0.6, p["co"][1], p["co"][2]), 0.06, color=(1, 0.3, 0.1, 1)) for p in cluster_stroke["points"]])
        scenarios.append(base_scene(
            suffix,
            "Modifiers (Simplify)",
            f"Simplify modifier mode={mod_spec['mode']}",
            layers=[layer_def("ink", [centered])],
            modifiers=[mod_spec],
        ))

    # 19a. Subdivide + 19b. Smooth
    scenarios.append(base_scene(
        "19a_mod_subdivide",
        "Modifiers (Generate)",
        "Subdivide modifier level=2 CATMULL_CLARK on corner stroke",
        layers=[layer_def("ink", [
            stroke([pt((-0.7, 0, -0.4), 0.05, color=(0.2, 0.9, 1, 1)), pt((0.0, 0, 0.6), 0.05, color=(0.2, 0.9, 1, 1)), pt((0.7, 0, -0.4), 0.05, color=(0.2, 0.9, 1, 1))])
        ])],
        modifiers=[{"type": "SUBDIV", "level": 2, "subdivision_type": "CATMULL_CLARK"}],
    ))

    scenarios.append(base_scene(
        "19b_mod_smooth",
        "Modifiers (Deform)",
        "Smooth modifier position+thickness+strength step=3 factor=0.6",
        layers=[layer_def("ink", [
            stroke([
                pt((-0.8, 0, 0.0), 0.04, 1.0, (1, 0.4, 0.2, 1)),
                pt((-0.3, 0, 0.5), 0.14, 0.4, (1, 0.4, 0.2, 1)),
                pt((0.0, 0, -0.4), 0.04, 1.0, (1, 0.4, 0.2, 1)),
                pt((0.3, 0, 0.5), 0.14, 0.4, (1, 0.4, 0.2, 1)),
                pt((0.8, 0, 0.0), 0.04, 1.0, (1, 0.4, 0.2, 1)),
            ])
        ])],
        modifiers=[{"type": "SMOOTH", "factor": 0.6, "step": 3, "position": True, "thickness": True, "strength": True, "keep_shape": False, "smooth_ends": False}],
    ))

    # 20a-d. Thickness, Opacity, Offset, Noise
    line2 = stroke([pt((-0.6, 0, 0), 0.05, 0.8, (0.9, 0.2, 0.2, 1)), pt((0.6, 0, 0), 0.05, 0.8, (0.9, 0.2, 0.2, 1))])
    scenarios.append(base_scene("20a_mod_thickness", "Modifiers (Deform)", "Thickness modifier factor=2.2", layers=[layer_def("ink", [line2])], modifiers=[{"type": "THICKNESS", "thickness_factor": 2.2}]))
    scenarios.append(base_scene("20b_mod_opacity", "Modifiers (Color)", "Opacity modifier color_factor=0.45", layers=[layer_def("ink", [line2])], modifiers=[{"type": "OPACITY", "color_factor": 0.45}]))
    scenarios.append(base_scene("20c_mod_offset", "Modifiers (Deform)", "Offset modifier location=(0.25, 0, 0.25)", layers=[layer_def("ink", [line2])], modifiers=[{"type": "OFFSET", "location": (0.25, 0.0, 0.25)}]))
    dense_line = stroke([pt((-0.7 + 1.4 * i / 16.0, 0.0, 0.0), 0.05, 1.0, (0.3, 0.9, 0.4, 1)) for i in range(17)])
    scenarios.append(base_scene("20d_mod_noise", "Modifiers (Deform)", "Noise modifier factor=0.25 scale=2.0 seed=7", layers=[layer_def("ink", [dense_line])], modifiers=[{"type": "NOISE", "factor": 0.25, "factor_thickness": 0.3, "noise_scale": 2.0, "seed": 7}]))

    # 21. Dash
    scenarios.append(base_scene(
        "21_mod_dash",
        "Modifiers (Generate)",
        "Dash modifier dash=3 gap=2 on subdivided horizontal line",
        layers=[layer_def("ink", [stroke([pt((-0.8 + 1.6 * i / 20.0, 0, 0), 0.06, 1.0, (0.95, 0.85, 0.1, 1)) for i in range(21)])])],
        modifiers=[{"type": "DASH", "segments": [(3, 2)]}],
    ))

    # 22. Array
    scenarios.append(base_scene(
        "22_mod_array",
        "Modifiers (Generate)",
        "Array modifier count=4 constant_offset=(0.35, 0, 0.2)",
        layers=[layer_def("ink", [stroke([pt((-0.6, 0, -0.4), 0.05, 1.0, (0.2, 0.7, 1, 1)), pt((-0.3, 0, -0.4), 0.05, 1.0, (0.2, 0.7, 1, 1))])])],
        modifiers=[{"type": "ARRAY", "count": 4, "constant_offset": (0.35, 0.0, 0.2)}],
    ))

    # 23. Mirror
    scenarios.append(base_scene(
        "23_mod_mirror",
        "Modifiers (Generate)",
        "Mirror modifier axis X & Z",
        layers=[layer_def("ink", [stroke([pt((0.25, 0, 0.2), 0.06, 1.0, (1, 0.3, 0.7, 1)), pt((0.65, 0, 0.55), 0.06, 1.0, (1, 0.3, 0.7, 1))])])],
        modifiers=[{"type": "MIRROR", "use_axis_x": True, "use_axis_y": False, "use_axis_z": True}],
    ))

    # 24. Multiply
    scenarios.append(base_scene(
        "24_mod_multiply",
        "Modifiers (Generate)",
        "Multiply modifier duplicates=3 distance=0.14 fading_opacity=0.6",
        layers=[layer_def("ink", [stroke([pt((-0.6, 0, 0.0), 0.05, 1.0, (0.4, 1.0, 0.6, 1)), pt((0.6, 0, 0.0), 0.05, 1.0, (0.4, 1.0, 0.6, 1))])])],
        modifiers=[{"type": "MULTIPLY", "duplicates": 3, "distance": 0.14, "offset": 0.0, "use_fade": True, "fading_opacity": 0.6}],
    ))

    # 25. Outline
    scenarios.append(base_scene(
        "25_mod_outline",
        "Modifiers (Generate)",
        "Outline modifier thickness=18 subdiv=2 keep_shape=True",
        layers=[layer_def("ink", [stroke([pt((-0.6, 0, 0.0), 0.05, 1.0, (1, 1, 1, 1)), pt((0.0, 0, 0.3), 0.05, 1.0, (1, 1, 1, 1)), pt((0.6, 0, 0.0), 0.05, 1.0, (1, 1, 1, 1))])])],
        modifiers=[{"type": "OUTLINE", "thickness": 18, "subdivision": 2, "keep_shape": True}],
    ))

    # 26. Build (frame 5 of 1..11)
    scenarios.append(base_scene(
        "26_mod_build_frame5",
        "Modifiers (Generate)",
        "Build modifier SEQUENTIAL frames 1..11 evaluated at frame 5",
        frame=5,
        layers=[layer_def("ink", [stroke([pt((-0.8 + 1.6 * i / 10.0, 0, 0), 0.06, 1.0, (0.1, 0.9, 0.9, 1)) for i in range(11)])])],
        modifiers=[{"type": "BUILD", "mode": "SEQUENTIAL", "start_frame": 1.0, "end_frame": 11.0, "transition": "GROW"}],
    ))

    # 27a-b. Length & Envelope
    scenarios.append(base_scene(
        "27a_mod_length",
        "Modifiers (Generate)",
        "Length modifier overshoot start=0.2 end=0.25",
        layers=[layer_def("ink", [stroke([pt((-0.4, 0, 0), 0.06, 1.0, (1, 0.6, 0.1, 1)), pt((0.4, 0, 0), 0.06, 1.0, (1, 0.6, 0.1, 1))])])],
        modifiers=[{"type": "LENGTH", "start_factor": 0.2, "end_factor": 0.25}],
    ))
    scenarios.append(base_scene(
        "27b_mod_envelope",
        "Modifiers (Deform)",
        "Envelope modifier DEFORM spread=2",
        layers=[layer_def("ink", [stroke([pt((-0.6 + 0.3 * i, 0, 0.2 * math.sin(i)), 0.05, 1.0, (0.8, 0.4, 1.0, 1)) for i in range(5)])])],
        modifiers=[{"type": "ENVELOPE", "mode": "DEFORM", "spread": 2}],
    ))

    # 28a-c. Hook, Lattice, Shrinkwrap
    scenarios.append(base_scene(
        "28a_mod_hook",
        "Modifiers (Deform)",
        "Hook modifier pulling center up by +0.45 Z",
        layers=[layer_def("ink", [stroke([pt((-0.7 + 1.4 * i / 8.0, 0, 0.0), 0.05, 1.0, (1, 0.4, 0.4, 1)) for i in range(9)])])],
        modifiers=[{"type": "HOOK", "center": (0.0, 0.0, 0.0), "falloff_radius": 0.8, "translation": (0.0, 0.0, 0.45)}],
    ))
    scenarios.append(base_scene(
        "28b_mod_lattice",
        "Modifiers (Deform)",
        "Lattice modifier warping 2x2x2 cage",
        lattice={"bounds_min": (-1.0, -1.0, -1.0), "bounds_max": (1.0, 1.0, 1.0), "top_z_shift": 0.45, "top_x_shear": 0.25},
        layers=[layer_def("ink", [stroke([pt((-0.6, 0, -0.5), 0.05, 1, (0.2, 1, 0.7, 1)), pt((0.6, 0, -0.5), 0.05, 1, (0.2, 1, 0.7, 1)), pt((0.6, 0, 0.5), 0.05, 1, (0.2, 1, 0.7, 1)), pt((-0.6, 0, 0.5), 0.05, 1, (0.2, 1, 0.7, 1))], cyclic=True)])],
        modifiers=[{"type": "LATTICE", "strength": 1.0}],
    ))
    scenarios.append(base_scene(
        "28c_mod_shrinkwrap",
        "Modifiers (Deform)",
        "Shrinkwrap modifier projecting stroke onto sphere r=0.75",
        meshes=[{"name": "WrapSphere", "kind": "sphere", "radius": 0.75, "location": (0.0, 0.0, 0.0), "hide_render": True}],
        layers=[layer_def("ink", [stroke([pt((-0.5 + 1.0 * i / 8.0, -1.0, 0.0), 0.05, 1, (1, 0.8, 0.2, 1)) for i in range(9)])])],
        modifiers=[{"type": "SHRINKWRAP", "target": "WrapSphere", "mode": "NEAREST_SURFACEPOINT"}],
    ))

    # 29a-b. Color + Tint + Weight Proximity/Angle
    scenarios.append(base_scene(
        "29a_mod_color_tint",
        "Modifiers (Color)",
        "Color HSV shift + Uniform Tint modifier",
        layers=[layer_def("ink", [stroke([pt((-0.6, 0, 0), 0.08, 1.0, (0.2, 0.4, 0.9, 1)), pt((0.6, 0, 0), 0.08, 1.0, (0.2, 0.4, 0.9, 1))])])],
        modifiers=[
            {"type": "COLOR", "hue": 0.75, "saturation": 1.0, "value": 1.0},
            {"type": "TINT", "color": (1.0, 0.2, 0.2), "factor": 0.5},
        ],
    ))
    scenarios.append(base_scene(
        "29b_mod_weight_prox",
        "Modifiers (Weight)",
        "VertexWeightProximity driving Thickness modifier",
        layers=[layer_def("ink", [stroke([pt((-0.7 + 1.4 * i / 8.0, 0, 0), 0.04, 1.0, (1, 0.9, 0.3, 1), vgroup={"w": 0.0}) for i in range(9)])])],
        modifiers=[
            {"type": "VERTEX_WEIGHT_PROXIMITY", "target_vertex_group": "w", "center": (0.0, 0.0, 0.0), "distance_start": 0.0, "distance_end": 0.8},
            {"type": "THICKNESS", "thickness_factor": 2.5, "vertex_group": "w", "use_weight_factor": True},
        ],
    ))
    scenarios.append(base_scene(
        "29c_mod_weight_angle",
        "Modifiers (Weight)",
        "VertexWeightAngle driving Thickness modifier",
        layers=[layer_def("ink", [stroke([pt((-0.7, 0, 0), 0.04, 1.0, (0.3, 0.8, 1.0, 1.0), vgroup={"wa": 0.0}), pt((0.0, 0, 0.45), 0.04, 1.0, (0.3, 0.8, 1.0, 1.0), vgroup={"wa": 0.0}), pt((0.7, 0, 0.45), 0.04, 1.0, (0.3, 0.8, 1.0, 1.0), vgroup={"wa": 0.0})])])],
        modifiers=[
            {"type": "VERTEX_WEIGHT_ANGLE", "target_vertex_group": "wa", "min_angle_deg": 15.0},
            {"type": "THICKNESS", "thickness_factor": 2.5, "vertex_group": "wa", "use_weight_factor": True},
        ],
    ))
    scenarios.append(base_scene(
        "29d_mod_texture",
        "Modifiers (UV/Texture)",
        "Texture modifier UV scale & offset on stroke",
        layers=[layer_def("ink", [stroke([pt((-0.7 + 0.35 * i, 0, 0.1 * ((i % 2) * 2 - 1)), 0.06, 1.0, (0.9, 0.4, 0.2, 1.0)) for i in range(5)])])],
        modifiers=[{"type": "TEXTURE", "uv_scale": 2.0, "uv_offset": 0.25}],
    ))

    # 30. Armature modifier (bone rotation 45 deg)
    scenarios.append(base_scene(
        "30_mod_armature",
        "Modifiers (Rigging)",
        "Armature deform 45-degree bone rotation on weighted GP stroke",
        armature={"name": "ArmRig", "bone": "arm_upper", "head": (0.0, 0.0, -0.5), "tail": (0.0, 0.0, 0.5), "rot_y_deg": 45.0},
        layers=[layer_def("ink", [stroke([
            pt((0.0, 0.0, -0.5), 0.06, 1.0, (0.3, 0.9, 1.0, 1.0), vgroup={"arm_upper": 0.0}),
            pt((0.0, 0.0, 0.0), 0.06, 1.0, (0.3, 0.9, 1.0, 1.0), vgroup={"arm_upper": 0.5}),
            pt((0.0, 0.0, 0.5), 0.06, 1.0, (0.3, 0.9, 1.0, 1.0), vgroup={"arm_upper": 1.0}),
        ])])],
        modifiers=[{"type": "ARMATURE", "armature": "ArmRig"}],
    ))

    # 31. LineArt modifier on rotated 3D Cube
    scenarios.append(base_scene(
        "31_mod_lineart",
        "Modifiers (LineArt)",
        "LineArt modifier extracting contour+crease edges from rotated 3D cube",
        camera=cam(eye=(2.2, -3.0, 1.6), target=(0.0, 0.0, 0.0), fov_deg=40.0),
        meshes=[{"name": "LineArtCube", "kind": "cube", "size": 1.2, "location": (0.0, 0.0, 0.0), "rotation_deg": (15.0, 0.0, 25.0), "hide_render": True}],
        layers=[layer_def("lines", [])],
        modifiers=[{"type": "LINEART", "target_object": "LineArtCube", "target_layer": "lines", "crease_deg": 30.0, "radius": 0.025}],
    ))

    # 32. Combined Modifier Stack + Influence
    scenarios.append(base_scene(
        "32_mod_combined_influence",
        "Modifiers (Complex)",
        "Combined Subdiv + Noise + Thickness + Tint + Mirror stack with layer filter",
        layers=[
            layer_def("filtered_ink", [stroke([pt((0.15, 0, -0.4), 0.04, 1, (0.2, 0.6, 1, 1)), pt((0.55, 0, 0.0), 0.04, 1, (0.2, 0.6, 1, 1)), pt((0.25, 0, 0.4), 0.04, 1, (0.2, 0.6, 1, 1))])]),
            layer_def("untouched_ref", [stroke([pt((-0.6, 0, -0.6), 0.04, 1, (1, 1, 1, 1)), pt((0.6, 0, -0.6), 0.04, 1, (1, 1, 1, 1))])]),
        ],
        modifiers=[
            {"type": "SUBDIV", "level": 1, "subdivision_type": "CATMULL_CLARK", "layer_name": "filtered_ink"},
            {"type": "THICKNESS", "thickness_factor": 1.6, "layer_name": "filtered_ink"},
            {"type": "TINT", "color": (1.0, 0.3, 0.1), "factor": 0.6, "layer_name": "filtered_ink"},
            {"type": "MIRROR", "use_axis_x": True, "layer_name": "filtered_ink"},
        ],
    ))

    # 33. Multi-frame + Shared Drawing + Explicit Duration + TimeOffset (evaluated at frame 6)
    scenarios.append(base_scene(
        "33_multiframe_shared_time",
        "Animation & Datablock",
        "Multi-frame keyframes + shared drawing + TimeOffset evaluated at frame 6",
        frame=6,
        shared_drawings={
            "shared_tri": [stroke([pt((-0.5, 0, -0.3), 0.06, 1, (0.2, 1, 0.5, 1)), pt((0.5, 0, -0.3), 0.06, 1, (0.2, 1, 0.5, 1)), pt((0.0, 0, 0.45), 0.06, 1, (0.2, 1, 0.5, 1))], cyclic=True)]
        },
        layers=[layer_def(
            "anim_layer",
            frames={
                "0": {"duration": 2, "drawing_id": "shared_tri", "strokes": []},
                "4": {"duration": 0, "drawing_id": None, "strokes": [stroke([pt((-0.6, 0, 0), 0.08, 1, (1, 0.2, 0.8, 1)), pt((0.6, 0, 0.3), 0.08, 1, (1, 0.2, 0.8, 1))])]},
            },
        )],
        modifiers=[{"type": "TIME", "mode": "NORMAL", "offset": -2}],
    ))

    # 34a-g. Shader FX (9 image-space effects)
    fx_stroke = [stroke([
        pt((-0.55, 0, -0.25), 0.09, 1.0, (1.0, 0.3, 0.1, 1.0)),
        pt((0.0, 0, 0.35), 0.09, 1.0, (0.2, 0.85, 1.0, 1.0)),
        pt((0.55, 0, -0.25), 0.09, 1.0, (1.0, 0.9, 0.2, 1.0)),
    ])]
    for fx_id, fx_title, fx_list in [
        ("34a_fx_blur", "Shader FX: Blur (60px)", [{"type": "FX_BLUR", "size": (60.0, 60.0), "samples": 8}]),
        ("34b_fx_glow", "Shader FX: Glow", [{"type": "FX_GLOW", "color": (0.2, 0.9, 1.0, 1.0), "threshold": 0.1, "size": (40.0, 40.0), "opacity": 0.9}]),
        ("34c_fx_shadow", "Shader FX: Shadow", [{"type": "FX_SHADOW", "offset": (40.0, -35.0), "blur": (16.0, 16.0), "color": (0.0, 0.0, 0.0, 0.85)}]),
        ("34d_fx_pixelize", "Shader FX: Pixelize", [{"type": "FX_PIXEL", "size": (64, 64)}]),
        ("34e_fx_wave", "Shader FX: Wave", [{"type": "FX_WAVE", "amplitude": 28.0, "period": 96.0, "phase": 0.5}]),
        ("34f_fx_swirl", "Shader FX: Swirl", [{"type": "FX_SWIRL", "angle_deg": 45.0, "radius_px": 400.0}]),
        ("34g_fx_flip_colorize_rim", "Shader FX: Flip + Colorize", [{"type": "FX_FLIP", "horizontal": True, "vertical": False}, {"type": "FX_COLORIZE", "mode": "GRAYSCALE", "factor": 1.0}]),
        ("34h_fx_rim", "Shader FX: Rim", [{"type": "FX_RIM", "rim_color": (1.0, 0.1, 0.6), "mask_color": (0.0, 0.0, 0.0), "offset": (50, -50), "blur": (10, 10)}]),
    ]:
        scenarios.append(base_scene(
            fx_id,
            "Shader FX",
            fx_title,
            layers=[layer_def("fx_layer", fx_stroke)],
            shader_fx=fx_list,
            check_geometry=False,
        ))

    # 35. SVG Camera Export parity
    scenarios.append(base_scene(
        "35_io_svg_export",
        "IO (SVG)",
        "3D camera-projected SVG export vs Blender grease_pencil_export_svg",
        layers=[layer_def("svg_layer", [
            stroke([pt((-0.6, 0, -0.3), 0.05, 1.0, (0.9, 0.1, 0.1, 1.0)), pt((0.0, 0, 0.4), 0.05, 1.0, (0.9, 0.1, 0.1, 1.0)), pt((0.6, 0, -0.3), 0.05, 1.0, (0.9, 0.1, 0.1, 1.0))])
        ])],
        extra_op="svg_export",
    ))

    # 36a-c. Material Gradient (LINEAR & RADIAL) and Bitmap Texture (stroke & fill)
    def make_checker_rgba(w, h, c0, c1):
        rgba = []
        for y in range(h):
            for x in range(w):
                c = c0 if ((x // 2 + y // 2) % 2 == 0) else c1
                rgba.extend(c)
        return {"width": w, "height": h, "rgba": rgba}

    def make_stripe_rgba(w, h, c0, c1):
        rgba = []
        for y in range(h):
            for x in range(w):
                c = c0 if ((x // 2) % 2 == 0) else c1
                rgba.extend(c)
        return {"width": w, "height": h, "rgba": rgba}

    scenarios.append(base_scene(
        "36a_material_gradient_linear",
        "Materials",
        "Material LINEAR Gradient fill ramp",
        materials=[mat(
            "GradLinearMat",
            stroke_color=(0.1, 0.1, 0.1, 1.0),
            fill_color=(1.0, 0.2, 0.1, 1.0),
            mix_color=(0.1, 0.3, 0.95, 1.0),
            show_stroke=True,
            show_fill=True,
            fill_style="GRADIENT",
            gradient_type="LINEAR",
            mix_factor=0.0,
            vertex_color_mix=0.0,
            texture_offset=(-0.5, 0.0),
            texture_scale=(0.85, 0.85),
        )],
        layers=[layer_def("grad_linear", [
            stroke([
                pt((-0.6, 0, -0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
                pt((0.6, 0, -0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
                pt((0.6, 0, 0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
                pt((-0.6, 0, 0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
            ], material_index=0, cyclic=True, fill_id=1, fill_color=(1.0, 0.2, 0.1, 1.0), fill_opacity=1.0)
        ])],
    ))

    scenarios.append(base_scene(
        "36b_material_gradient_radial",
        "Materials",
        "Material RADIAL Gradient fill ramp",
        materials=[mat(
            "GradRadialMat",
            stroke_color=(0.1, 0.1, 0.1, 1.0),
            fill_color=(1.0, 0.85, 0.15, 1.0),
            mix_color=(0.65, 0.1, 0.85, 1.0),
            show_stroke=True,
            show_fill=True,
            fill_style="GRADIENT",
            gradient_type="RADIAL",
            mix_factor=0.0,
            vertex_color_mix=0.0,
            texture_offset=(-0.6, -0.5),
            texture_scale=(1.2, 1.2),
        )],
        layers=[layer_def("grad_radial", [
            stroke([
                pt((-0.6, 0, -0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
                pt((0.6, 0, -0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
                pt((0.6, 0, 0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
                pt((-0.6, 0, 0.5), 0.04, 1.0, (0.1, 0.1, 0.1, 1.0)),
            ], material_index=0, cyclic=True, fill_id=1, fill_color=(1.0, 0.85, 0.15, 1.0), fill_opacity=1.0)
        ])],
    ))

    scenarios.append(base_scene(
        "36c_material_texture",
        "Materials",
        "Material Bitmap TEXTURE fill & stroke",
        materials=[mat(
            "TexMat",
            stroke_color=(0.1, 0.1, 0.1, 1.0),
            fill_color=(0.9, 0.9, 0.9, 1.0),
            show_stroke=True,
            show_fill=True,
            stroke_style="TEXTURE",
            fill_style="TEXTURE",
            mix_factor=0.0,
            mix_stroke_factor=0.0,
            vertex_color_mix=0.0,
            texture_offset=(-0.5, 0.0),
            texture_scale=(1.0, 1.0),
            pixel_size=100.0,
            stroke_texture=make_stripe_rgba(8, 8, [255, 80, 40, 255], [40, 220, 255, 255]),
            fill_texture=make_checker_rgba(8, 8, [240, 210, 60, 255], [60, 110, 230, 255]),
        )],
        layers=[layer_def("tex_layer", [
            stroke([
                pt((-0.6, 0, -0.5), 0.05, 1.0, (1, 1, 1, 1)),
                pt((0.6, 0, -0.5), 0.05, 1.0, (1, 1, 1, 1)),
                pt((0.6, 0, 0.5), 0.05, 1.0, (1, 1, 1, 1)),
                pt((-0.6, 0, 0.5), 0.05, 1.0, (1, 1, 1, 1)),
            ], material_index=0, cyclic=True, fill_id=1, fill_color=(0.9, 0.9, 0.9, 1.0), fill_opacity=1.0)
        ])],
    ))

    # 37. Grease Pencil Geometry Nodes modifier (real GN evaluation)
    scenarios.append(base_scene(
        "37_gp_geometry_nodes",
        "Modifiers (Geometry Nodes)",
        "Geometry Nodes modifier mutating GP curve radius (SetCurveRadius -> 0.12)",
        layers=[layer_def("gn_layer", [
            stroke([pt((-0.7, 0, 0), 0.03, 1.0, (0.3, 0.8, 1.0, 1.0)), pt((0.7, 0, 0), 0.03, 1.0, (0.3, 0.8, 1.0, 1.0))])
        ])],
        modifiers=[{"type": "GN_RADIUS_SCALE", "radius": 0.12}],
    ))

    return scenarios
