"""Optional Blender headless helper script to transfer a Rigify / Mixamo humanoid armature onto a static Visual Hull `.glb`.

Usage:
    blender --background --python scripts/blender/rig_visual_hull_template.py -- \
        --input assets/props/visual-hull.glb \
        --output assets/characters/hull-blender-rigged.glb \
        [--target-height 1.66] [--voxel-remesh 0.012]

For zero-dependency pure-Rust skinning directly inside Aetheria without Blender, use:
    rig_studio(action="auto_rig_hull", inputGlbPath=..., outputPath=...)
"""

import argparse
import sys

try:
    import bpy  # type: ignore
    from mathutils import Vector  # type: ignore
except ImportError:
    bpy = None


def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    parser = argparse.ArgumentParser(description="Auto-rig Visual Hull GLB in headless Blender")
    parser.add_argument("--input", required=True, help="Input static .glb from visual_hull")
    parser.add_argument("--output", required=True, help="Output skinned humanoid .glb path")
    parser.add_argument("--target-height", type=float, default=1.66, help="World height in meters")
    parser.add_argument("--voxel-remesh", type=float, default=0.0, help="Optional voxel remesh size (0=skip)")
    return parser.parse_args(argv)


def main():
    if bpy is None:
        print("Error: run inside Blender (`blender --background --python ...`).", file=sys.stderr)
        sys.exit(2)

    args = parse_args()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=args.input)

    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    if not meshes:
        raise RuntimeError(f"No mesh objects found in {args.input}")

    bpy.ops.object.select_all(action="DESELECT")
    for m in meshes:
        m.select_set(True)
    bpy.context.view_layer.objects.active = meshes[0]
    if len(meshes) > 1:
        bpy.ops.object.join()
    mesh_obj = bpy.context.view_layer.objects.active

    # Center horizontally & ground min_y -> z=0 in Blender coordinates before scale fit
    bbox = [mesh_obj.matrix_world @ Vector(c) for c in mesh_obj.bound_box]
    min_z = min(v.z for v in bbox)
    max_z = max(v.z for v in bbox)
    h = max(max_z - min_z, 1e-4)
    scale = args.target_height / h
    cx = 0.5 * (min(v.x for v in bbox) + max(v.x for v in bbox))
    cy = 0.5 * (min(v.y for v in bbox) + max(v.y for v in bbox))
    mesh_obj.location -= Vector((cx, cy, min_z))
    mesh_obj.scale *= scale
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    if args.voxel_remesh > 0.0:
        mod = mesh_obj.modifiers.new(name="VoxelRemesh", type="REMESH")
        mod.mode = "VOXEL"
        mod.voxel_size = args.voxel_remesh
        bpy.ops.object.modifier_apply(modifier=mod.name)

    # Create standard 19-bone VRM-named armature matching Aetheria LoadedGltfModel::build_humanoid_bone_map
    arm_data = bpy.data.armatures.new("AetheriaHumanoid")
    arm_obj = bpy.data.objects.new("AetheriaHumanoid", arm_data)
    bpy.context.collection.objects.link(arm_obj)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.object.mode_set(mode="EDIT")

    h_tot = args.target_height
    eb = arm_data.edit_bones
    def add_bone(name, head, tail, parent=None):
        b = eb.new(name)
        b.head = Vector(head)
        b.tail = Vector(tail)
        if parent is not None:
            b.parent = parent
        return b

    pelvis = add_bone("hips", (0.0, 0.0, 0.51 * h_tot), (0.0, 0.0, 0.58 * h_tot))
    spine = add_bone("spine", (0.0, 0.0, 0.58 * h_tot), (0.0, 0.0, 0.69 * h_tot), pelvis)
    chest = add_bone("chest", (0.0, 0.0, 0.69 * h_tot), (0.0, 0.0, 0.82 * h_tot), spine)
    neck = add_bone("neck", (0.0, 0.0, 0.82 * h_tot), (0.0, 0.0, 0.87 * h_tot), chest)
    add_bone("head", (0.0, 0.0, 0.87 * h_tot), (0.0, 0.0, 1.00 * h_tot), neck)

    for side, sx in (("left", -1.0), ("right", 1.0)):
        clav = add_bone(f"{side}Shoulder", (0.0, 0.0, 0.80 * h_tot), (sx * 0.09 * h_tot, 0.0, 0.80 * h_tot), chest)
        uarm = add_bone(f"{side}UpperArm", (sx * 0.09 * h_tot, 0.0, 0.80 * h_tot), (sx * 0.16 * h_tot, 0.0, 0.64 * h_tot), clav)
        farm = add_bone(f"{side}LowerArm", (sx * 0.16 * h_tot, 0.0, 0.64 * h_tot), (sx * 0.21 * h_tot, 0.0, 0.49 * h_tot), uarm)
        add_bone(f"{side}Hand", (sx * 0.21 * h_tot, 0.0, 0.49 * h_tot), (sx * 0.23 * h_tot, 0.0, 0.43 * h_tot), farm)

        thigh = add_bone(f"{side}UpperLeg", (sx * 0.06 * h_tot, 0.0, 0.51 * h_tot), (sx * 0.06 * h_tot, 0.0, 0.27 * h_tot), pelvis)
        shin = add_bone(f"{side}LowerLeg", (sx * 0.06 * h_tot, 0.0, 0.27 * h_tot), (sx * 0.06 * h_tot, 0.0, 0.04 * h_tot), thigh)
        add_bone(f"{side}Foot", (sx * 0.06 * h_tot, 0.0, 0.04 * h_tot), (sx * 0.06 * h_tot, -0.10 * h_tot, 0.0), shin)

    bpy.ops.object.mode_set(mode="OBJECT")
    mesh_obj.select_set(True)
    arm_obj.select_set(True)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.object.parent_set(type="ARMATURE_AUTO")

    bpy.ops.export_scene.gltf(filepath=args.output, export_format="GLB", export_apply=False)
    print(f"Exported rigged hull GLB -> {args.output}")


if __name__ == "__main__":
    main()
