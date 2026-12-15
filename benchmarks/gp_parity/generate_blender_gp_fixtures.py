"""Generate Grease Pencil v3 numeric JSON fixtures & golden PNG renders in Blender 5.3.1.

Reads pure input-only scenario definitions from ``scenarios_catalog.py``, builds each
scene identically in Blender 5.3.1 GPv3, evaluates depsgraph geometry/attributes,
renders EEVEE golden PNGs (``view_transform='Standard'``, ``film_transparent=True``),
and writes:
  - ``<out>/manifest.json``
  - ``<out>/inputs/<id>.input.json``
  - ``<out>/<id>.blender.json``
  - ``<out>/<id>.blender.png``
  - plus backwards-compatible ``simplify_merge.json`` and ``basic_stroke.png``.

Usage:
    %BLENDER_BIN% --background --python benchmarks/gp_parity/generate_blender_gp_fixtures.py -- --out benchmarks/gp_parity/golden
"""

import argparse
import json
import math
import os
import sys
from pathlib import Path

import bpy  # type: ignore
from mathutils import Euler, Matrix, Vector  # type: ignore

THIS_DIR = Path(__file__).resolve().parent
if str(THIS_DIR) not in sys.path:
    sys.path.insert(0, str(THIS_DIR))

from scenarios_catalog import build_scenarios  # type: ignore


def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    p = argparse.ArgumentParser()
    p.add_argument("--out", default="benchmarks/gp_parity/golden")
    p.add_argument("--only", default=None, help="Optional comma-separated scenario ID filter")
    return p.parse_args(argv)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def look_at_matrix(eye, target, up):
    eye_v = Vector(eye)
    fwd = (Vector(target) - eye_v).normalized()
    up_v = Vector(up).normalized()
    right = fwd.cross(up_v)
    if right.length_squared < 1e-10:
        right = Vector((1.0, 0.0, 0.0))
    else:
        right.normalize()
    cam_up = right.cross(fwd).normalized()
    rot = Matrix((
        (right.x, cam_up.x, -fwd.x, eye_v.x),
        (right.y, cam_up.y, -fwd.y, eye_v.y),
        (right.z, cam_up.z, -fwd.z, eye_v.z),
        (0.0, 0.0, 0.0, 1.0),
    ))
    return rot


def setup_scene_and_camera(spec, png_path: Path):
    scene = bpy.context.scene
    w, h = spec["resolution"]
    scene.render.engine = "BLENDER_EEVEE"
    scene.eevee.taa_render_samples = 16
    scene.display_settings.display_device = "sRGB"
    scene.view_settings.view_transform = "Standard"
    scene.render.resolution_x = w
    scene.render.resolution_y = h
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "8"
    scene.render.filepath = str(png_path)
    scene.frame_set(int(spec["frame"]))

    cam_spec = spec["camera"]
    cam_data = bpy.data.cameras.new("Cam")
    cam_data.sensor_fit = "VERTICAL"
    cam_data.clip_start = float(cam_spec["near"])
    cam_data.clip_end = float(cam_spec["far"])
    if cam_spec["ortho_height"] is not None:
        cam_data.type = "ORTHO"
        cam_data.ortho_scale = float(cam_spec["ortho_height"])
    else:
        cam_data.type = "PERSP"
        cam_data.lens_unit = "FOV"
        cam_data.angle = math.radians(float(cam_spec["fov_deg"]))

    cam_obj = bpy.data.objects.new("Cam", cam_data)
    scene.collection.objects.link(cam_obj)
    cam_obj.matrix_world = look_at_matrix(cam_spec["eye"], cam_spec["target"], cam_spec["up"])
    scene.camera = cam_obj
    scene.view_layers[0].use_pass_z = True
    return scene


def populate_lights(scene, lights_spec):
    for i, ls in enumerate(lights_spec):
        kind = ls["kind"].upper()
        if kind == "AMBIENT":
            world = scene.world or bpy.data.worlds.new("World")
            scene.world = world
            world.use_nodes = False
            world.color = tuple(ls["color"][:3])
            continue
        if kind == "SUN":
            ld = bpy.data.lights.new(f"Sun_{i}", type="SUN")
            ld.energy = float(ls.get("intensity", 1.0))
            ld.color = tuple(ls["color"][:3])
            lo = bpy.data.objects.new(f"Sun_{i}", ld)
            scene.collection.objects.link(lo)
            d = Vector(ls.get("direction", (0.0, 0.0, -1.0))).normalized()
            lo.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
        elif kind == "POINT":
            ld = bpy.data.lights.new(f"Point_{i}", type="POINT")
            ld.energy = float(ls.get("intensity", 10.0))
            ld.color = tuple(ls["color"][:3])
            lo = bpy.data.objects.new(f"Point_{i}", ld)
            scene.collection.objects.link(lo)
            lo.location = tuple(ls.get("position", (0.0, 0.0, 1.0)))
        elif kind == "SPOT":
            ld = bpy.data.lights.new(f"Spot_{i}", type="SPOT")
            ld.energy = float(ls.get("intensity", 10.0))
            ld.color = tuple(ls["color"][:3])
            ld.spot_size = math.radians(float(ls.get("spot_deg", 45.0)))
            ld.spot_blend = float(ls.get("spot_blend", 0.15))
            lo = bpy.data.objects.new(f"Spot_{i}", ld)
            scene.collection.objects.link(lo)
            lo.location = tuple(ls.get("position", (0.0, 0.0, 1.0)))
            d = Vector(ls.get("direction", (0.0, 0.0, -1.0))).normalized()
            lo.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()


def populate_meshes(scene, meshes_spec, lineart_targets=()):
    created = {}
    for ms in meshes_spec:
        kind = ms["kind"]
        name = ms["name"]
        if kind == "cube":
            bpy.ops.mesh.primitive_cube_add(size=float(ms.get("size", 1.0)))
        elif kind == "sphere":
            bpy.ops.mesh.primitive_uv_sphere_add(radius=float(ms.get("radius", 1.0)), segments=32, ring_count=16)
        else:
            raise ValueError(f"Unsupported mesh kind {kind}")
        obj = bpy.context.active_object
        obj.name = name
        obj.location = tuple(ms.get("location", (0.0, 0.0, 0.0)))
        rot_deg = ms.get("rotation_deg", (0.0, 0.0, 0.0))
        obj.rotation_euler = Euler([math.radians(a) for a in rot_deg], "XYZ")
        if ms.get("hide_render", False):
            if name in lineart_targets:
                obj.hide_render = False
                obj.visible_camera = False
            else:
                obj.hide_render = True
        if ms.get("color"):
            mat = bpy.data.materials.new(f"{name}_Mat")
            col = tuple(ms["color"])
            mat.use_nodes = True
            bsdf = mat.node_tree.nodes.get("Principled BSDF") if mat.node_tree else None
            if bsdf is not None:
                bsdf.inputs["Base Color"].default_value = col
            mat.diffuse_color = col
            obj.data.materials.append(mat)
        created[name] = obj
    return created


def populate_armature(scene, arm_spec):
    if not arm_spec:
        return None
    arm_data = bpy.data.armatures.new(arm_spec["name"])
    arm_obj = bpy.data.objects.new(arm_spec["name"], arm_data)
    scene.collection.objects.link(arm_obj)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.object.mode_set(mode="EDIT")
    bone = arm_data.edit_bones.new(arm_spec["bone"])
    bone.head = tuple(arm_spec["head"])
    bone.tail = tuple(arm_spec["tail"])
    bpy.ops.object.mode_set(mode="POSE")
    pbone = arm_obj.pose.bones[arm_spec["bone"]]
    pbone.rotation_mode = "XYZ"
    # Bone rest vector (0,0,-0.5)->(0,0,0.5) has local Y = +Z_world, X = +X_world,
    # so Z_bone = -Y_world; rotating +rot_y_deg around world +Y is -rot_y around local Z.
    pbone.rotation_euler = (0.0, 0.0, -math.radians(float(arm_spec.get("rot_y_deg", 0.0))))
    bpy.ops.object.mode_set(mode="OBJECT")
    return arm_obj


def populate_lattice(scene, lat_spec):
    if not lat_spec:
        return None
    lat_data = bpy.data.lattices.new("ParityLattice")
    lat_data.points_u = 2
    lat_data.points_v = 2
    lat_data.points_w = 2
    lat_obj = bpy.data.objects.new("ParityLattice", lat_data)
    scene.collection.objects.link(lat_obj)
    bmin = lat_spec["bounds_min"]
    bmax = lat_spec["bounds_max"]
    lat_obj.location = (
        0.5 * (bmin[0] + bmax[0]),
        0.5 * (bmin[1] + bmax[1]),
        0.5 * (bmin[2] + bmax[2]),
    )
    lat_obj.scale = (
        bmax[0] - bmin[0],
        bmax[1] - bmin[1],
        bmax[2] - bmin[2],
    )
    dz = float(lat_spec.get("top_z_shift", 0.0)) / max(bmax[2] - bmin[2], 1e-6)
    dx = float(lat_spec.get("top_x_shear", 0.0)) / max(bmax[0] - bmin[0], 1e-6)
    for pt_lat in lat_data.points:
        if pt_lat.co[2] > 0.0:
            pt_lat.co_deform.z += dz
            pt_lat.co_deform.x += dx
    return lat_obj


HANDLE_TYPE_INT = {"FREE": 0, "AUTO": 1, "VECTOR": 2, "ALIGN": 3}
CURVE_TYPE_STR = {0: "CATMULL_ROM", 1: "POLY", 2: "BEZIER", 3: "NURBS"}
CAP_INT_STR = {0: "ROUND", 1: "FLAT"}


def write_strokes_to_drawing(gp_obj, drawing, strokes_spec, vgroup_names_seen):
    if not strokes_spec:
        return
    counts = [len(s["points"]) for s in strokes_spec]
    drawing.add_strokes(counts)

    any_bezier = any(s["curve_type"] == "BEZIER" for s in strokes_spec)
    any_nurbs = any(s["curve_type"] == "NURBS" for s in strokes_spec)
    if any_bezier:
        for attr_name, dt, dom in [
            ("handle_left", "FLOAT_VECTOR", "POINT"),
            ("handle_right", "FLOAT_VECTOR", "POINT"),
            ("handle_type_left", "INT8", "POINT"),
            ("handle_type_right", "INT8", "POINT"),
            ("calc_auto", "BOOLEAN", "POINT"),
            ("calc_vec", "BOOLEAN", "POINT"),
        ]:
            if attr_name not in drawing.attributes:
                drawing.attributes.new(attr_name, dt, dom)
    if any_nurbs:
        for attr_name, dt, dom in [
            ("nurbs_order", "INT8", "CURVE"),
            ("knots_mode", "INT8", "CURVE"),
        ]:
            if attr_name not in drawing.attributes:
                drawing.attributes.new(attr_name, dt, dom)
    if any(s["curve_type"] != "POLY" for s in strokes_spec) and "resolution" not in drawing.attributes:
        drawing.attributes.new("resolution", "INT", "CURVE")

    needs_handle_recalc = False
    pt_offset = 0
    for si, s_spec in enumerate(strokes_spec):
        st = drawing.strokes[si]
        st.material_index = int(s_spec["material_index"])
        st.cyclic = bool(s_spec["cyclic"])
        st.start_cap = 1 if s_spec["start_cap"] == "FLAT" else 0
        st.end_cap = 1 if s_spec["end_cap"] == "FLAT" else 0
        st.softness = float(s_spec["softness"])
        st.hide_stroke = bool(s_spec["hide_stroke"])
        if s_spec["fill_id"] >= 0:
            st.fill_id = int(s_spec["fill_id"])
        st.fill_color = tuple(s_spec["fill_color"])
        st.fill_opacity = float(s_spec["fill_opacity"])

        ctype = s_spec["curve_type"]
        if ctype != "POLY":
            drawing.set_types(type=ctype, indices=(si,))
            if "resolution" in drawing.attributes:
                drawing.attributes["resolution"].data[si].value = 8
        if ctype == "NURBS":
            drawing.attributes["nurbs_order"].data[si].value = int(s_spec.get("nurbs_order", 4))
            knots_map = {"NORMAL": 0, "ENDPOINT": 1, "BEZIER": 2}
            drawing.attributes["knots_mode"].data[si].value = knots_map.get(s_spec.get("nurbs_knots", "ENDPOINT"), 1)

        for pi, p_spec in enumerate(s_spec["points"]):
            p = st.points[pi]
            p.position = tuple(p_spec["co"])
            p.radius = float(p_spec["radius"])
            p.opacity = float(p_spec["opacity"])
            p.vertex_color = tuple(p_spec["color"])
            if any_bezier:
                gidx = pt_offset + pi
                hl = p_spec.get("handle_left", p_spec["co"])
                hr = p_spec.get("handle_right", p_spec["co"])
                htl = p_spec.get("handle_type_left", "FREE")
                htr = p_spec.get("handle_type_right", "FREE")
                drawing.attributes["handle_left"].data[gidx].vector = tuple(hl)
                drawing.attributes["handle_right"].data[gidx].vector = tuple(hr)
                drawing.attributes["handle_type_left"].data[gidx].value = HANDLE_TYPE_INT.get(htl, 0)
                drawing.attributes["handle_type_right"].data[gidx].value = HANDLE_TYPE_INT.get(htr, 0)
                if s_spec["curve_type"] == "BEZIER" and "handle_left" not in p_spec and "handle_right" not in p_spec:
                    if htl == "AUTO" or htr == "AUTO":
                        drawing.attributes["calc_auto"].data[gidx].value = True
                        needs_handle_recalc = True
                    elif htl == "VECTOR" or htr == "VECTOR":
                        drawing.attributes["calc_vec"].data[gidx].value = True
                        needs_handle_recalc = True
            vg = p_spec.get("vgroup")
            if vg:
                for vg_name, weight in vg.items():
                    if vg_name not in vgroup_names_seen:
                        gp_obj.vertex_groups.new(name=vg_name)
                        vgroup_names_seen.add(vg_name)
                    drawing.set_vertex_weights(vg_name, [pt_offset + pi], [float(weight)], assign_mode="REPLACE")

        pt_offset += len(s_spec["points"])
    return needs_handle_recalc


def apply_influence_props(mod, mspec):
    if mspec.get("layer_name"):
        mod.tree_node_filter = mspec["layer_name"]
    if mspec.get("vertex_group"):
        mod.vertex_group_name = mspec["vertex_group"]


def populate_modifiers(scene, gp_obj, gp_data, mods_spec, meshes, arm_obj, lat_obj):
    for idx, ms in enumerate(mods_spec):
        mtype = ms["type"]
        if mtype == "SIMPLIFY":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_SIMPLIFY")
            mod.mode = ms["mode"]
            if ms["mode"] == "FIXED":
                mod.step = int(ms.get("step", 1))
            elif ms["mode"] == "ADAPTIVE":
                mod.factor = float(ms.get("factor", 0.1))
            elif ms["mode"] == "SAMPLE":
                mod.length = float(ms.get("length", 0.2))
            elif ms["mode"] == "MERGE":
                mod.distance = float(ms.get("distance", 0.15))
        elif mtype == "SUBDIV":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_SUBDIV")
            mod.level = int(ms.get("level", 1))
            mod.subdivision_type = ms.get("subdivision_type", "CATMULL_CLARK")
        elif mtype == "SMOOTH":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_SMOOTH")
            mod.factor = float(ms.get("factor", 0.5))
            mod.step = int(ms.get("step", 1))
            mod.use_edit_position = bool(ms.get("position", True))
            mod.use_edit_thickness = bool(ms.get("thickness", False))
            mod.use_edit_strength = bool(ms.get("strength", False))
            mod.use_keep_shape = bool(ms.get("keep_shape", False))
            mod.use_smooth_ends = bool(ms.get("smooth_ends", False))
        elif mtype == "THICKNESS":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_THICKNESS")
            mod.thickness_factor = float(ms.get("thickness_factor", 1.0))
            mod.use_weight_factor = bool(ms.get("use_weight_factor", False))
        elif mtype == "OPACITY":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_OPACITY")
            mod.color_factor = float(ms.get("color_factor", 1.0))
        elif mtype == "OFFSET":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_OFFSET")
            mod.offset_mode = "LAYER"
            mod.location = tuple(ms.get("location", (0.0, 0.0, 0.0)))
        elif mtype == "NOISE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_NOISE")
            mod.factor = float(ms.get("factor", 0.5))
            mod.factor_thickness = float(ms.get("factor_thickness", 0.0))
            mod.noise_scale = float(ms.get("noise_scale", 1.0))
            mod.use_random = True
            mod.seed = int(ms.get("seed", 1))
        elif mtype == "DASH":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_DASH")
            segs = ms.get("segments", [(2, 2)])
            for si, (on_v, off_v) in enumerate(segs):
                if si >= len(mod.segments):
                    bpy.context.view_layer.objects.active = gp_obj
                    bpy.ops.object.modifier_dash_segment_add(modifier=mod.name)
                seg = mod.segments[si]
                seg.dash = int(on_v)
                seg.gap = int(off_v)
        elif mtype == "ARRAY":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_ARRAY")
            mod.count = int(ms.get("count", 2))
            mod.use_constant_offset = True
            mod.use_relative_offset = False
            mod.constant_offset = tuple(ms.get("constant_offset", (0.2, 0.0, 0.0)))
        elif mtype == "MIRROR":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_MIRROR")
            mod.use_axis_x = bool(ms.get("use_axis_x", True))
            mod.use_axis_y = bool(ms.get("use_axis_y", False))
            mod.use_axis_z = bool(ms.get("use_axis_z", False))
        elif mtype == "MULTIPLY":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_MULTIPLY")
            mod.duplicates = int(ms.get("duplicates", 1))
            mod.distance = float(ms.get("distance", 0.1))
            mod.offset = float(ms.get("offset", 0.0))
            mod.use_fade = bool(ms.get("use_fade", False))
            mod.fading_opacity = float(ms.get("fading_opacity", 0.5))
        elif mtype == "OUTLINE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_OUTLINE")
            mod.thickness = int(ms.get("thickness", 10))
            mod.subdivision = int(ms.get("subdivision", 0))
            mod.use_keep_shape = bool(ms.get("keep_shape", False))
        elif mtype == "BUILD":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_BUILD")
            mod.mode = ms.get("mode", "SEQUENTIAL")
            mod.transition = ms.get("transition", "GROW")
            mod.time_mode = "FRAMES"
            sf = float(ms.get("start_frame", 1.0))
            ef = float(ms.get("end_frame", 10.0))
            mod.start_delay = sf
            mod.length = max(ef - sf, 1.0)
            mod.use_restrict_frame_range = True
            mod.frame_start = sf
            mod.frame_end = ef
        elif mtype == "LENGTH":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_LENGTH")
            mod.mode = "RELATIVE"
            mod.start_factor = float(ms.get("start_factor", 0.1))
            mod.end_factor = float(ms.get("end_factor", 0.1))
        elif mtype == "ENVELOPE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_ENVELOPE")
            mod.mode = ms.get("mode", "DEFORM")
            mod.spread = int(ms.get("spread", 2))
        elif mtype == "HOOK":
            hook_empty = bpy.data.objects.new(f"HookTarget_{idx}", None)
            hook_empty.location = (0.0, 0.0, 0.0)
            scene.collection.objects.link(hook_empty)
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_HOOK")
            mod.center = tuple(ms.get("center", (0.0, 0.0, 0.0)))
            mod.object = hook_empty
            mod.falloff_radius = float(ms.get("falloff_radius", 1.0))
            hook_empty.location = tuple(ms.get("translation", (0.0, 0.0, 0.0)))
        elif mtype == "LATTICE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_LATTICE")
            mod.object = lat_obj
            mod.strength = float(ms.get("strength", 1.0))
        elif mtype == "SHRINKWRAP":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_SHRINKWRAP")
            mod.target = meshes[ms["target"]]
            mod.wrap_method = ms.get("mode", "NEAREST_SURFACEPOINT")
        elif mtype == "COLOR":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_COLOR")
            mod.hue = float(ms.get("hue", 0.5))
            mod.saturation = float(ms.get("saturation", 1.0))
            mod.value = float(ms.get("value", 1.0))
        elif mtype == "TINT":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_TINT")
            mod.tint_mode = "UNIFORM"
            mod.color = tuple(ms.get("color", (1.0, 0.0, 0.0))[:3])
            mod.factor = float(ms.get("factor", 0.5))
        elif mtype == "VERTEX_WEIGHT_PROXIMITY":
            prox_empty = bpy.data.objects.new(f"ProxTarget_{idx}", None)
            prox_empty.location = tuple(ms.get("center", (0.0, 0.0, 0.0)))
            scene.collection.objects.link(prox_empty)
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_VERTEX_WEIGHT_PROXIMITY")
            mod.object = prox_empty
            mod.target_vertex_group = ms["target_vertex_group"]
            mod.distance_start = float(ms.get("distance_start", 0.0))
            mod.distance_end = float(ms.get("distance_end", 1.0))
        elif mtype == "VERTEX_WEIGHT_ANGLE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_VERTEX_WEIGHT_ANGLE")
            mod.target_vertex_group = ms["target_vertex_group"]
            mod.angle = math.radians(float(ms.get("min_angle_deg", 15.0)))
        elif mtype == "TEXTURE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_TEXTURE")
            mod.uv_offset = float(ms.get("uv_offset", 0.0))
            mod.uv_scale = float(ms.get("uv_scale", 1.0))
        elif mtype == "GN_RADIUS_SCALE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "NODES")
            ng = bpy.data.node_groups.new(f"GN_Radius_{idx}", "GeometryNodeTree")
            ng.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
            ng.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
            gi = ng.nodes.new("NodeGroupInput")
            go = ng.nodes.new("NodeGroupOutput")
            g2c = ng.nodes.new("GeometryNodeGreasePencilToCurves")
            sr = ng.nodes.new("GeometryNodeSetCurveRadius")
            sr.inputs["Radius"].default_value = float(ms.get("radius", 0.1))
            c2g = ng.nodes.new("GeometryNodeCurvesToGreasePencil")
            ng.links.new(gi.outputs[0], g2c.inputs[0])
            ng.links.new(g2c.outputs[0], sr.inputs[0])
            ng.links.new(sr.outputs[0], c2g.inputs[0])
            ng.links.new(c2g.outputs[0], go.inputs[0])
            mod.node_group = ng
        elif mtype == "ARMATURE":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_ARMATURE")
            mod.object = arm_obj
            mod.use_vertex_groups = True
        elif mtype == "LINEART":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "LINEART")
            mod.source_type = "OBJECT"
            mod.source_object = meshes[ms["target_object"]]
            mod.target_layer = ms["target_layer"]
            mod.target_material = gp_data.materials[0]
            mod.crease_threshold = math.radians(float(ms.get("crease_deg", 30.0)))
            mod.radius = float(ms.get("radius", 0.025))
            mod.use_contour = True
            mod.use_crease = True
        elif mtype == "TIME":
            mod = gp_obj.modifiers.new(f"Mod_{idx}", "GREASE_PENCIL_TIME")
            mod.mode = ms.get("mode", "NORMAL")
            mod.offset = int(ms.get("offset", 0))
        else:
            raise ValueError(f"Unsupported modifier type {mtype}")
        if mtype != "GN_RADIUS_SCALE":
            apply_influence_props(mod, ms)


def populate_shader_fx(scene, gp_obj, fx_list):
    for idx, fs in enumerate(fx_list):
        ftype = fs["type"]
        fx = gp_obj.shader_effects.new(f"FX_{idx}", ftype)
        if ftype == "FX_BLUR":
            fx.size = tuple(fs.get("size", (8.0, 8.0)))
            fx.samples = int(fs.get("samples", 4))
        elif ftype == "FX_GLOW":
            col = fs.get("color", (1.0, 1.0, 1.0, 1.0))
            fx.glow_color = tuple(col[:3])
            fx.threshold = float(fs.get("threshold", 0.1))
            fx.size = tuple(fs.get("size", (10.0, 10.0)))
            fx.opacity = float(fs.get("opacity", 1.0))
        elif ftype == "FX_SHADOW":
            fx.offset = tuple(int(v) for v in fs.get("offset", (10, -10)))
            fx.blur = tuple(int(v) for v in fs.get("blur", (5, 5)))
            fx.shadow_color = tuple(fs.get("color", (0.0, 0.0, 0.0, 0.8)))
        elif ftype == "FX_PIXEL":
            fx.size = tuple(int(v) for v in fs.get("size", (8, 8)))
        elif ftype == "FX_WAVE":
            fx.amplitude = float(fs.get("amplitude", 10.0))
            fx.period = float(fs.get("period", 40.0))
            fx.phase = float(fs.get("phase", 0.0))
        elif ftype == "FX_SWIRL":
            center_empty = bpy.data.objects.new(f"SwirlCenter_{idx}", None)
            center_empty.location = (0.0, 0.0, 0.0)
            scene.collection.objects.link(center_empty)
            fx.object = center_empty
            fx.angle = math.radians(float(fs.get("angle_deg", 45.0)))
            fx.radius = int(fs.get("radius_px", 100.0))
        elif ftype == "FX_FLIP":
            fx.use_flip_x = bool(fs.get("horizontal", True))
            fx.use_flip_y = bool(fs.get("vertical", False))
        elif ftype == "FX_COLORIZE":
            fx.mode = fs.get("mode", "GRAYSCALE")
            fx.factor = float(fs.get("factor", 1.0))
        elif ftype == "FX_RIM":
            fx.rim_color = tuple(fs.get("rim_color", (1.0, 0.1, 0.6)))[:3]
            fx.mask_color = tuple(fs.get("mask_color", (0.0, 0.0, 0.0)))[:3]
            fx.offset = tuple(int(v) for v in fs.get("offset", (4, -4)))
            fx.blur = tuple(int(v) for v in fs.get("blur", (2, 2)))


def extract_evaluated_drawing_data(gp_obj):
    depsgraph = bpy.context.evaluated_depsgraph_get()
    eval_obj = gp_obj.evaluated_get(depsgraph)
    eval_gp = eval_obj.data
    layers_out = []
    for layer in eval_gp.layers:
        frame = layer.current_frame()
        strokes_out = []
        if frame is not None and frame.drawing is not None:
            drawing = frame.drawing
            for s in drawing.strokes:
                pts_out = []
                for p in s.points:
                    pts_out.append({
                        "position": [round(float(v), 6) for v in p.position],
                        "radius": round(float(p.radius), 6),
                        "opacity": round(float(p.opacity), 6),
                        "color": [round(float(v), 6) for v in p.vertex_color],
                    })
                strokes_out.append({
                    "material_index": int(s.material_index),
                    "cyclic": bool(s.cyclic),
                    "curve_type": CURVE_TYPE_STR.get(int(s.curve_type), str(s.curve_type)),
                    "start_cap": CAP_INT_STR.get(int(s.start_cap), str(s.start_cap)),
                    "end_cap": CAP_INT_STR.get(int(s.end_cap), str(s.end_cap)),
                    "fill_id": int(s.fill_id),
                    "fill_color": [round(float(v), 6) for v in s.fill_color],
                    "fill_opacity": round(float(s.fill_opacity), 6),
                    "hide_stroke": bool(s.hide_stroke),
                    "points": pts_out,
                })
        layers_out.append({
            "name": layer.name,
            "hide": bool(layer.hide),
            "opacity": round(float(layer.opacity), 6),
            "blend_mode": str(layer.blend_mode),
            "use_lights": bool(layer.use_lights),
            "translation": [round(float(v), 6) for v in layer.translation],
            "rotation_rad": [round(float(v), 6) for v in layer.rotation],
            "scale": [round(float(v), 6) for v in layer.scale],
            "masks": [{"name": m.name, "invert": bool(m.invert)} for m in layer.mask_layers],
            "frame_number": int(frame.frame_number) if frame is not None else None,
            "strokes": strokes_out,
        })
    return layers_out


def attach_curve_eval_sampling(gp_obj):
    gn = gp_obj.modifiers.new("SampleEvalCurve", "NODES")
    ng = bpy.data.node_groups.new("SampleEvalCurveNG", "GeometryNodeTree")
    ng.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
    ng.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
    gi = ng.nodes.new("NodeGroupInput")
    go = ng.nodes.new("NodeGroupOutput")
    g2c = ng.nodes.new("GeometryNodeGreasePencilToCurves")
    rs = ng.nodes.new("GeometryNodeResampleCurve")
    rs.inputs["Mode"].default_value = "Evaluated"
    c2g = ng.nodes.new("GeometryNodeCurvesToGreasePencil")
    ng.links.new(gi.outputs[0], g2c.inputs[0])
    ng.links.new(g2c.outputs[0], rs.inputs[0])
    ng.links.new(rs.outputs[0], c2g.inputs[0])
    ng.links.new(c2g.outputs[0], go.inputs[0])
    gn.node_group = ng


def run_scenario(spec, out_dir: Path, inputs_dir: Path):
    sid = spec["id"]
    clear_scene()
    png_path = out_dir / f"{sid}.blender.png"
    scene = setup_scene_and_camera(spec, png_path)
    populate_lights(scene, spec["lights"])
    lineart_targets = {m["target_object"] for m in spec.get("modifiers", []) if m.get("type") == "LINEART" and m.get("target_object")}
    meshes = populate_meshes(scene, spec["meshes"], lineart_targets)
    arm_obj = populate_armature(scene, spec["armature"])
    lat_obj = populate_lattice(scene, spec["lattice"])

    gp_data = bpy.data.grease_pencils.new(f"GP_{sid}")
    gp_data.stroke_depth_order = "3D" if spec.get("depth_order_3d", False) else "2D"

    align_map = {"STROKE": "PATH", "OBJECT": "OBJECT", "FIXED": "FIXED"}
    mode_map = {"LINE": "LINE", "DOTS": "DOTS", "SQUARES": "BOX"}
    def mk_image(name, tex_spec):
        if not tex_spec:
            return None
        w = int(tex_spec["width"])
        h = int(tex_spec["height"])
        rgba = [float(b) / 255.0 for b in tex_spec["rgba"]]
        # Blender Image pixels are bottom-to-top rows; spec rgba is top-to-bottom.
        flipped = []
        for y in range(h - 1, -1, -1):
            row = rgba[y * w * 4 : (y + 1) * w * 4]
            flipped.extend(row)
        img = bpy.data.images.new(name, width=w, height=h, alpha=True)
        img.pixels.foreach_set(flipped)
        img.update()
        return img

    for mspec in spec["materials"]:
        mat = bpy.data.materials.new(mspec["name"])
        bpy.data.materials.create_gpencil_data(mat)
        gmat = mat.grease_pencil
        gmat.color = tuple(mspec["stroke_color"])
        gmat.fill_color = tuple(mspec["fill_color"])
        gmat.show_stroke = bool(mspec["show_stroke"])
        gmat.show_fill = bool(mspec["show_fill"])
        gmat.mode = mode_map.get(mspec.get("mode", "LINE"), "LINE")
        gmat.alignment_mode = align_map.get(mspec.get("alignment", "STROKE"), "PATH")
        gmat.use_stroke_holdout = bool(mspec.get("holdout_stroke", False))
        gmat.use_fill_holdout = bool(mspec.get("holdout_fill", False))
        gmat.mix_stroke_factor = float(mspec.get("mix_stroke_factor", mspec.get("vertex_color_mix", 1.0)))
        gmat.mix_factor = float(mspec.get("mix_factor", mspec.get("vertex_color_mix", 1.0)))
        gmat.stroke_style = mspec.get("stroke_style", "SOLID")
        if mspec.get("fill_style"):
            gmat.fill_style = mspec["fill_style"]
            mix_col = tuple(mspec.get("mix_color", (0.1, 0.3, 0.95, 1.0)))
            gmat.mix_color = mix_col
            if mspec["fill_style"] == "GRADIENT":
                gmat.gradient_type = mspec.get("gradient_type", "LINEAR")
                gmat.gradient.elements[0].color = tuple(mspec["fill_color"])
                gmat.gradient.elements[1].color = mix_col
        if "texture_offset" in mspec:
            gmat.texture_offset = tuple(mspec["texture_offset"])
        if "texture_scale" in mspec:
            gmat.texture_scale = tuple(mspec["texture_scale"])
        if "texture_angle" in mspec:
            gmat.texture_angle = float(mspec["texture_angle"])
        if "texture_clamp" in mspec:
            gmat.texture_clamp = bool(mspec["texture_clamp"])
        if "pixel_size" in mspec:
            gmat.pixel_size = float(mspec["pixel_size"])
        if "placement_mode" in mspec:
            gmat.placement_mode = mspec["placement_mode"]
        if "placement_radius_spacing" in mspec:
            gmat.placement_radius_spacing = float(mspec["placement_radius_spacing"])
        if mspec.get("stroke_texture"):
            gmat.stroke_image = mk_image(f"{mspec['name']}_StrokeImg", mspec["stroke_texture"])
        if mspec.get("fill_texture"):
            gmat.fill_image = mk_image(f"{mspec['name']}_FillImg", mspec["fill_texture"])
        gp_data.materials.append(mat)

    gp_obj = bpy.data.objects.new(f"GP_{sid}", gp_data)
    scene.collection.objects.link(gp_obj)

    groups_by_name = {}
    for gs in spec.get("layer_groups", []):
        parent = groups_by_name.get(gs.get("parent")) if gs.get("parent") else None
        grp = gp_data.layer_groups.new(gs["name"], parent_group=parent)
        grp.hide = bool(gs.get("hide", False))
        # Note: in Blender GPv3, LayerGroup channel opacity may not exist if removed in 5.x; guard safely.
        if hasattr(grp, "opacity"):
            grp.opacity = float(gs.get("opacity", 1.0))
        groups_by_name[gs["name"]] = grp

    needs_handle_recalc = False
    vgroup_names_seen = set()
    layers_by_name = {}
    for ls in spec["layers"]:
        pgrp = groups_by_name.get(ls.get("parent_group")) if ls.get("parent_group") else None
        layer = gp_data.layers.new(ls["name"], layer_group=pgrp)
        layer.opacity = float(ls["opacity"])
        layer.hide = bool(ls["hide"])
        layer.blend_mode = ls.get("blend_mode", "REGULAR")
        layer.use_lights = bool(ls.get("use_lights", False))
        layer.translation = tuple(ls.get("translation", (0.0, 0.0, 0.0)))
        layer.rotation = Euler([math.radians(a) for a in ls.get("rotation_deg", (0.0, 0.0, 0.0))], "XYZ")
        layer.scale = tuple(ls.get("scale", (1.0, 1.0, 1.0)))
        layer.pass_index = int(ls.get("pass_index", 0))
        layers_by_name[ls["name"]] = layer

        for fnum_str, fspec in ls["frames"].items():
            fnum = int(fnum_str)
            frame = layer.frames.new(fnum)
            strokes_to_write = fspec["strokes"]
            if fspec.get("drawing_id") and fspec["drawing_id"] in spec["shared_drawings"]:
                strokes_to_write = spec["shared_drawings"][fspec["drawing_id"]]
            if write_strokes_to_drawing(gp_obj, frame.drawing, strokes_to_write, vgroup_names_seen):
                needs_handle_recalc = True

    if needs_handle_recalc:
        gn = gp_obj.modifiers.new("CalcBezierHandles", "NODES")
        ng = bpy.data.node_groups.new("CalcBezierHandlesNG", "GeometryNodeTree")
        ng.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
        ng.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
        gi = ng.nodes.new("NodeGroupInput")
        go = ng.nodes.new("NodeGroupOutput")
        g2c = ng.nodes.new("GeometryNodeGreasePencilToCurves")
        na = ng.nodes.new("GeometryNodeInputNamedAttribute")
        na.data_type = "BOOLEAN"
        na.inputs[0].default_value = "calc_auto"
        nv = ng.nodes.new("GeometryNodeInputNamedAttribute")
        nv.data_type = "BOOLEAN"
        nv.inputs[0].default_value = "calc_vec"
        sha = ng.nodes.new("GeometryNodeCurveSetHandles")
        sha.handle_type = "AUTO"
        shv = ng.nodes.new("GeometryNodeCurveSetHandles")
        shv.handle_type = "VECTOR"
        c2g = ng.nodes.new("GeometryNodeCurvesToGreasePencil")
        ng.links.new(gi.outputs[0], g2c.inputs[0])
        ng.links.new(g2c.outputs[0], sha.inputs[0])
        ng.links.new(na.outputs[0], sha.inputs["Selection"])
        ng.links.new(sha.outputs[0], shv.inputs[0])
        ng.links.new(nv.outputs[0], shv.inputs["Selection"])
        ng.links.new(shv.outputs[0], c2g.inputs[0])
        ng.links.new(c2g.outputs[0], go.inputs[0])
        gn.node_group = ng

    for ls in spec["layers"]:
        layer = layers_by_name[ls["name"]]
        if ls.get("masks"):
            layer.use_masks = True
            for mref in ls["masks"]:
                ml = layer.mask_layers.add(layers_by_name[mref["layer_name"]])
                ml.invert = bool(mref.get("invert", False))

    populate_modifiers(scene, gp_obj, gp_data, spec["modifiers"], meshes, arm_obj, lat_obj)
    populate_shader_fx(scene, gp_obj, spec["shader_fx"])

    scene.frame_set(int(spec["frame"]))
    if os.environ.get("AETHERIA_GP_SKIP_RENDER") == "1":
        # Headless CI runners (Session-0, no GPU) cannot create the GL/Vulkan
        # context EEVEE needs and Blender crashes creating it. Keep the
        # committed EEVEE golden PNG (same pinned Blender) for pixel metrics
        # and only regenerate the evaluated geometry data below.
        if not png_path.exists():
            raise RuntimeError(f"Cannot skip render: committed golden PNG missing: {png_path}")
    else:
        bpy.ops.render.render(write_still=True)

    svg_text = None
    if spec.get("extra_op") == "svg_export":
        svg_path = out_dir / f"{sid}.blender.svg"
        bpy.ops.wm.grease_pencil_export_svg(filepath=str(svg_path), use_clip_camera=True)
        svg_text = svg_path.read_text(encoding="utf-8", errors="replace")

    if spec.get("geometry_mode") == "curve_sampled":
        attach_curve_eval_sampling(gp_obj)

    evaluated_layers = extract_evaluated_drawing_data(gp_obj)

    # Check if LayerGroup lacked .opacity in Blender 5.3.1 so report notes it faithfully.
    layer_group_opacity_supported = all(
        hasattr(groups_by_name[g["name"]], "opacity") for g in spec.get("layer_groups", [])
    )

    input_path = inputs_dir / f"{sid}.input.json"
    input_path.write_text(json.dumps(spec, indent=2), encoding="utf-8")

    blender_json = {
        "id": sid,
        "blender_version": bpy.app.version_string,
        "blender_build_hash": bpy.app.build_hash.decode("utf-8", errors="replace"),
        "frame": int(spec["frame"]),
        "layer_group_opacity_supported": layer_group_opacity_supported,
        "layers": evaluated_layers,
        "svg_length": len(svg_text) if svg_text is not None else None,
        "svg_has_path": ("<path" in svg_text) if svg_text is not None else None,
    }
    (out_dir / f"{sid}.blender.json").write_text(json.dumps(blender_json, indent=2), encoding="utf-8")

    # Maintain backwards-compatible legacy golden files expected by older M0 test checks.
    if sid == "01_basic_stroke":
        (out_dir / "basic_stroke.png").write_bytes(png_path.read_bytes())
    if sid == "18d_mod_simplify_merge":
        pts = evaluated_layers[0]["strokes"][0]["points"]
        # Legacy test used origin-centered 0..2 coords; keep compatible simplify_merge.json too.
        legacy_pts = [[round(p["position"][0] + 0.6, 6), p["position"][1], p["position"][2]] for p in pts]
        (out_dir / "simplify_merge.json").write_text(json.dumps({"points": legacy_pts}, indent=2), encoding="utf-8")

    return {
        "id": sid,
        "category": spec["category"],
        "title": spec["title"],
        "input_file": f"inputs/{sid}.input.json",
        "blender_json": f"{sid}.blender.json",
        "blender_png": f"{sid}.blender.png",
        "layer_count": len(evaluated_layers),
        "stroke_count": sum(len(l["strokes"]) for l in evaluated_layers),
        "point_count": sum(len(s["points"]) for l in evaluated_layers for s in l["strokes"]),
        "gap_reason": spec.get("gap_reason"),
    }


def main():
    args = parse_args()
    out_dir = Path(args.out).resolve()
    inputs_dir = out_dir / "inputs"
    out_dir.mkdir(parents=True, exist_ok=True)
    inputs_dir.mkdir(parents=True, exist_ok=True)

    scenarios = build_scenarios()
    if args.only:
        allowed = {x.strip() for x in args.only.split(",") if x.strip()}
        scenarios = [s for s in scenarios if s["id"] in allowed]

    entries = []
    for spec in scenarios:
        print(f"[blender-gp-fixture] generating {spec['id']}...")
        entries.append(run_scenario(spec, out_dir, inputs_dir))

    manifest = {
        "blender_version": bpy.app.version_string,
        "blender_build_hash": bpy.app.build_hash.decode("utf-8", errors="replace"),
        "scenarios": entries,
    }
    (out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"[blender-gp-fixture] wrote {len(entries)} scenarios to {out_dir}")


if __name__ == "__main__":
    main()
