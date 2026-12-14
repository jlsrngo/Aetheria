"""Generate Grease Pencil v3 numeric JSON fixtures & golden PNG renders in Blender (pin 065ab41f+).

Usage:
    blender --background --python benchmarks/gp_parity/generate_blender_gp_fixtures.py -- --out benchmarks/gp_parity/golden
"""

import argparse
import json
import math
import os
import sys
from pathlib import Path

import bpy  # type: ignore
from mathutils import Vector  # type: ignore


def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    p = argparse.ArgumentParser()
    p.add_argument("--out", default="benchmarks/gp_parity/golden")
    return p.parse_args(argv)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def setup_camera_and_render(out_path: Path, width: int = 128, height: int = 128):
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE_NEXT"
    scene.render.resolution_x = width
    scene.render.resolution_y = height
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.filepath = str(out_path)

    cam_data = bpy.data.cameras.new("Cam")
    cam_obj = bpy.data.objects.new("Cam", cam_data)
    scene.collection.objects.link(cam_obj)
    cam_obj.location = (0.0, -3.5, 0.0)
    cam_obj.rotation_euler = (math.radians(90.0), 0.0, 0.0)
    scene.camera = cam_obj
    return scene


def export_gp_stroke_fixture(out_dir: Path):
    clear_scene()
    gp_data = bpy.data.grease_pencils_v3.new("FixtureGP")
    layer = gp_data.layers.new("ink")
    frame = layer.frames.new(0)
    drawing = frame.drawing
    drawing.add_strokes([4])
    stroke = drawing.strokes[0]
    coords = [(0.0, 0.0, 0.0), (0.1, 0.0, 0.0), (0.2, 0.0, 0.0), (2.0, 0.0, 0.0)]
    for i, co in enumerate(coords):
        stroke.points[i].position = co
        stroke.points[i].radius = 0.05

    gp_obj = bpy.data.objects.new("FixtureGP", gp_data)
    bpy.context.scene.collection.objects.link(gp_obj)

    mod = gp_obj.modifiers.new(name="Simplify", type="GREASE_PENCIL_SIMPLIFY")
    mod.mode = "MERGE"
    mod.distance = 0.15

    depsgraph = bpy.context.evaluated_depsgraph_get()
    eval_obj = gp_obj.evaluated_get(depsgraph)
    eval_drawing = eval_obj.data.layers[0].current_frame().drawing
    pts = [list(p.position) for p in eval_drawing.strokes[0].points]
    (out_dir / "simplify_merge.json").write_text(json.dumps({"points": pts}, indent=2))


def render_basic_stroke_golden(out_dir: Path):
    clear_scene()
    scene = setup_camera_and_render(out_dir / "basic_stroke.png")
    gp_data = bpy.data.grease_pencils_v3.new("GoldenGP")
    layer = gp_data.layers.new("ink")
    frame = layer.frames.new(0)
    drawing = frame.drawing
    drawing.add_strokes([2])
    s = drawing.strokes[0]
    s.points[0].position = (-0.8, 0.0, 0.0)
    s.points[0].radius = 0.12
    s.points[1].position = (0.8, 0.0, 0.0)
    s.points[1].radius = 0.12
    mat = bpy.data.materials.new("Red")
    bpy.data.materials.create_gpencil_data(mat)
    mat.grease_pencil.color = (1.0, 0.0, 0.0, 1.0)
    gp_data.materials.append(mat)
    gp_obj = bpy.data.objects.new("GoldenGP", gp_data)
    scene.collection.objects.link(gp_obj)
    bpy.ops.render.render(write_still=True)


def main():
    args = parse_args()
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    export_gp_stroke_fixture(out_dir)
    render_basic_stroke_golden(out_dir)


if __name__ == "__main__":
    main()
