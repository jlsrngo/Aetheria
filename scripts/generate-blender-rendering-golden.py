"""Generate live Blender 5.3.1 Cycles CPU rendering parity golden PNGs (Batch B4 / PROMPT-43).

Engine choice: Blender Cycles CPU (`CYCLES`, `device='CPU'`, `use_denoising=False`,
`view_transform='Standard'`, `look='None'`, `exposure=0.0`, `RGBA` 8-bit PNG) paired
with Aetheria `render-cpu` (`RenderEngineKind::Path`, `ToneMapper::Standard`,
`DenoiseMode::Off`). Reasons:
  1. Both are pure-CPU physical path tracers (no GPU driver / WARP rasterizer variance).
  2. Both share Z-up right-handed coordinates and physical watt power normalization.
  3. Reproducible headlessly on Windows CI without hardware GPU requirements.

Usage:
  blender.exe --background --factory-startup --python-exit-code 1 --python scripts/generate-blender-rendering-golden.py
Output dir:
  AETHERIA_BLENDER_RENDERING_GOLDEN_DIR (default: %TEMP%/aetheria/blender_rendering_golden)
"""

import math
import os
import tempfile
import bpy
from mathutils import Vector

WIDTH = 128
HEIGHT = 128
SAMPLES = 64
MAX_BOUNCES = 4


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.device = "CPU"
    sc.cycles.samples = SAMPLES
    sc.cycles.use_adaptive_sampling = False
    sc.cycles.use_denoising = False
    sc.cycles.max_bounces = MAX_BOUNCES
    sc.cycles.diffuse_bounces = MAX_BOUNCES
    sc.cycles.glossy_bounces = MAX_BOUNCES
    sc.cycles.transmission_bounces = MAX_BOUNCES
    sc.cycles.transparent_max_bounces = MAX_BOUNCES
    sc.cycles.sample_clamp_indirect = 0.0
    sc.cycles.sample_clamp_direct = 0.0
    sc.cycles.seed = 42
    sc.render.resolution_x = WIDTH
    sc.render.resolution_y = HEIGHT
    sc.render.resolution_percentage = 100
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_mode = "RGBA"
    sc.render.image_settings.color_depth = "8"
    sc.view_settings.view_transform = "Standard"
    sc.view_settings.look = "None"
    sc.view_settings.exposure = 0.0
    sc.view_settings.gamma = 1.0
    sc.render.dither_intensity = 0.0
    return sc


def set_world_solid(sc, rgb):
    world = bpy.data.worlds.new("World")
    sc.world = world
    world.use_nodes = True
    nt = world.node_tree
    nt.nodes.clear()
    bg = nt.nodes.new("ShaderNodeBackground")
    bg.inputs["Color"].default_value = (rgb[0], rgb[1], rgb[2], 1.0)
    bg.inputs["Strength"].default_value = 1.0
    out = nt.nodes.new("ShaderNodeOutputWorld")
    nt.links.new(bg.outputs["Background"], out.inputs["Surface"])


def make_diffuse_mat(name, rgb):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    bsdf = nt.nodes.new("ShaderNodeBsdfDiffuse")
    bsdf.inputs["Color"].default_value = (rgb[0], rgb[1], rgb[2], 1.0)
    bsdf.inputs["Roughness"].default_value = 0.0
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_emissive_mat(name, rgb, strength):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    em = nt.nodes.new("ShaderNodeEmission")
    em.inputs["Color"].default_value = (rgb[0], rgb[1], rgb[2], 1.0)
    em.inputs["Strength"].default_value = strength
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(em.outputs["Emission"], out.inputs["Surface"])
    return mat


def add_camera(sc, pos, target, lens_mm=35.0, sensor_w=36.0):
    cam_data = bpy.data.cameras.new("Cam")
    cam_data.lens = lens_mm
    cam_data.sensor_width = sensor_w
    cam_data.sensor_fit = "HORIZONTAL"
    cam_obj = bpy.data.objects.new("Cam", cam_data)
    sc.collection.objects.link(cam_obj)
    cam_obj.location = Vector(pos)
    direction = Vector(target) - Vector(pos)
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    sc.camera = cam_obj


def add_plane(name, center, size_xy, rot_euler, mat):
    bpy.ops.mesh.primitive_plane_add(size=1.0, location=center, rotation=rot_euler)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = (size_xy[0], size_xy[1], 1.0)
    obj.data.materials.append(mat)
    return obj


def add_box(name, center, size_xyz, mat):
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=center)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = size_xyz
    obj.data.materials.append(mat)
    return obj


def add_uv_sphere(name, center, radius, mat):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=32, ring_count=16, radius=radius, location=center)
    obj = bpy.context.active_object
    obj.name = name
    for p in obj.data.polygons:
        p.use_smooth = True
    obj.data.materials.append(mat)
    return obj


def add_point_light(sc, name, pos, rgb, power_w, radius=0.0):
    ldata = bpy.data.lights.new(name, type="POINT")
    ldata.color = rgb
    ldata.energy = power_w
    ldata.shadow_soft_size = radius
    lobj = bpy.data.objects.new(name, ldata)
    sc.collection.objects.link(lobj)
    lobj.location = Vector(pos)
    return lobj


def add_sun_light(sc, name, dir_to_sun, rgb, irradiance, angle_deg=1.0):
    ldata = bpy.data.lights.new(name, type="SUN")
    ldata.color = rgb
    ldata.energy = irradiance
    ldata.angle = math.radians(angle_deg)
    lobj = bpy.data.objects.new(name, ldata)
    sc.collection.objects.link(lobj)
    # Sun shines along local -Z, so local +Z points toward the sun.
    lobj.rotation_euler = Vector(dir_to_sun).normalized().to_track_quat("Z", "Y").to_euler()
    return lobj


def render_to(sc, out_path):
    sc.render.filepath = out_path
    bpy.ops.render.render(write_still=True)
    print(f"[rendering_golden] wrote {out_path}")


def scene_01_emissive_and_diffuse_point(out_dir):
    sc = clear_scene()
    set_world_solid(sc, (0.0, 0.0, 0.0))
    add_camera(sc, (0.0, -3.8, 1.5), (0.15, 0.0, 0.5), 35.0, 36.0)
    add_plane("floor", (0.0, 0.0, 0.0), (12.0, 12.0), (0.0, 0.0, 0.0), make_diffuse_mat("floor_m", (0.6, 0.6, 0.6)))
    add_uv_sphere("hero_sphere", (0.0, 0.0, 0.5), 0.5, make_diffuse_mat("terra", (0.75, 0.25, 0.15)))
    add_uv_sphere("emit_sphere", (1.1, 0.2, 0.35), 0.25, make_emissive_mat("emit", (1.0, 0.85, 0.6), 4.0))
    add_point_light(sc, "key_pt", (-1.6, -1.8, 2.5), (1.0, 1.0, 1.0), 120.0, 0.0)
    render_to(sc, os.path.join(out_dir, "01_emissive_and_diffuse_point.blender.png"))


def scene_02_sun_and_three_materials(out_dir):
    sc = clear_scene()
    set_world_solid(sc, (0.08, 0.10, 0.14))
    add_camera(sc, (0.0, -4.4, 1.8), (0.0, 0.0, 0.45), 35.0, 36.0)
    add_plane("floor", (0.0, 0.0, 0.0), (14.0, 14.0), (0.0, 0.0, 0.0), make_diffuse_mat("floor_m", (0.55, 0.55, 0.58)))
    add_box("box_r", (-1.1, 0.0, 0.4), (0.7, 0.7, 0.8), make_diffuse_mat("red_m", (0.80, 0.15, 0.15)))
    add_uv_sphere("sph_g", (0.0, 0.0, 0.45), 0.45, make_diffuse_mat("green_m", (0.15, 0.70, 0.25)))
    add_box("box_b", (1.1, 0.0, 0.4), (0.7, 0.7, 0.8), make_diffuse_mat("blue_m", (0.18, 0.32, 0.82)))
    add_sun_light(sc, "sun", (-0.45, -0.55, 0.7), (1.0, 0.98, 0.94), 3.0, 1.0)
    render_to(sc, os.path.join(out_dir, "02_sun_and_three_materials.blender.png"))


def scene_03_two_point_lights_cornell(out_dir):
    sc = clear_scene()
    set_world_solid(sc, (0.0, 0.0, 0.0))
    add_camera(sc, (0.0, -3.6, 1.15), (0.0, 0.4, 0.85), 32.0, 36.0)
    white_m = make_diffuse_mat("white_m", (0.75, 0.75, 0.75))
    add_plane("floor", (0.0, 0.0, 0.0), (3.2, 4.0), (0.0, 0.0, 0.0), make_diffuse_mat("floor_m", (0.65, 0.65, 0.65)))
    add_plane("back", (0.0, 2.0, 1.4), (3.2, 2.8), (math.pi * 0.5, 0.0, 0.0), white_m)
    add_plane("left", (-1.6, 0.0, 1.4), (2.8, 4.0), (0.0, math.pi * 0.5, 0.0), make_diffuse_mat("left_m", (0.75, 0.12, 0.12)))
    add_plane("right", (1.6, 0.0, 1.4), (2.8, 4.0), (0.0, -math.pi * 0.5, 0.0), make_diffuse_mat("right_m", (0.12, 0.70, 0.18)))
    add_box("center_cube", (0.0, 0.3, 0.35), (0.7, 0.7, 0.7), make_diffuse_mat("cube_m", (0.78, 0.78, 0.78)))
    add_point_light(sc, "warm_key", (-0.8, -0.7, 2.1), (1.0, 0.88, 0.72), 90.0, 0.0)
    add_point_light(sc, "cool_fill", (0.9, -1.0, 1.6), (0.70, 0.82, 1.0), 40.0, 0.0)
    render_to(sc, os.path.join(out_dir, "03_two_point_lights_cornell.blender.png"))


def main():
    default_out = os.path.join(tempfile.gettempdir(), "aetheria", "blender_rendering_golden")
    out_dir = os.environ.get("AETHERIA_BLENDER_RENDERING_GOLDEN_DIR", default_out)
    os.makedirs(out_dir, exist_ok=True)
    scene_01_emissive_and_diffuse_point(out_dir)
    scene_02_sun_and_three_materials(out_dir)
    scene_03_two_point_lights_cornell(out_dir)
    print(f"[rendering_golden] done in {out_dir} (Blender {bpy.app.version_string})")


if __name__ == "__main__":
    main()
