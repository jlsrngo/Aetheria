"""Generate live Blender 5.3.1 rigging parity golden JSON (`scripts/generate-blender-rigging-golden.py`).

Produces exact Z-up Blender armature pose matrices (`skin_mat`, `pose_mat`, `world_head`,
`world_tail`, `world_rot_xyzw`) and evaluated mesh vertex positions (LBS & DQS) for:
  1. `fk_chain_roll`        - 3-bone chain with non-zero bone rolls & local rotations
  2. `fk_chain_scale_full`  - 3-bone chain with parent non-uniform scale (Full inherit)
  3. `fk_chain_scale_none`  - 3-bone chain with parent non-uniform scale (None inherit)
  4. `ik_two_bone`          - 2-bone IK chain (reachable target, no pole)
  5. `ik_two_bone_pole`     - 2-bone IK chain (reachable target + pole target)
  6. `constraints_copy`     - COPY_LOCATION (inf=0.5), COPY_ROTATION (REPLACE), LIMIT_LOCATION, LIMIT_ROTATION
  7. `constraints_track`    - DAMPED_TRACK (TRACK_Y) & CHILD_OF (bound inverse)
  8. `skinning_lbs_tube`    - 20-vertex 2-bone prism, ArmatureModifier preserve_volume=False (bend_90 & twist_120)
  9. `skinning_dqs_tube`    - 20-vertex 2-bone prism, ArmatureModifier preserve_volume=True  (bend_90 & twist_120)

Usage:
  blender.exe --background --factory-startup --python-exit-code 1 --python scripts/generate-blender-rigging-golden.py
Output path:
  AETHERIA_BLENDER_RIGGING_GOLDEN_JSON (default: %TEMP%/aetheria/blender_rigging_golden.json)
"""

import json
import math
import os
import tempfile
import bpy
from mathutils import Euler, Matrix, Quaternion, Vector


def mat4_to_col_major(m: Matrix) -> list[float]:
    """Export mathutils.Matrix (row-major indexing m[row][col]) as column-major 16 floats for glam::Mat4."""
    out = []
    for c in range(4):
        for r in range(4):
            out.append(float(m[r][c]))
    return out


def quat_to_xyzw(q: Quaternion) -> list[float]:
    qn = q.normalized()
    return [float(qn.x), float(qn.y), float(qn.z), float(qn.w)]


def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def create_armature(name: str, bone_defs: list[dict]):
    arm_data = bpy.data.armatures.new(name + "_Data")
    arm_obj = bpy.data.objects.new(name, arm_data)
    bpy.context.collection.objects.link(arm_obj)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.object.mode_set(mode="EDIT")
    created = {}
    for bd in bone_defs:
        eb = arm_data.edit_bones.new(bd["name"])
        eb.head = Vector(bd["head"])
        eb.tail = Vector(bd["tail"])
        eb.roll = float(bd.get("roll", 0.0))
        parent_name = bd.get("parent")
        if parent_name:
            eb.parent = created[parent_name]
            eb.use_connect = bool(bd.get("connected", False))
        inherit = bd.get("inherit_scale")
        if inherit:
            eb.inherit_scale = inherit
        created[bd["name"]] = eb
    bpy.ops.object.mode_set(mode="OBJECT")
    return arm_obj


def snapshot_armature(arm_obj) -> dict:
    bpy.context.view_layer.update()
    deps = bpy.context.evaluated_depsgraph_get()
    eval_arm = arm_obj.evaluated_get(deps)
    mw = eval_arm.matrix_world
    bones_out = {}
    for pb in eval_arm.pose.bones:
        rest_world = mw @ pb.bone.matrix_local
        pose_world = mw @ pb.matrix
        skin_mat = pose_world @ rest_world.inverted()
        world_head = mw @ pb.head
        world_tail = mw @ pb.tail
        world_rot = pose_world.to_3x3().normalized().to_quaternion()
        bones_out[pb.name] = {
            "rest_head": [float(x) for x in (mw @ pb.bone.head_local)],
            "rest_tail": [float(x) for x in (mw @ pb.bone.tail_local)],
            "world_head": [float(x) for x in world_head],
            "world_tail": [float(x) for x in world_tail],
            "world_rot_xyzw": quat_to_xyzw(world_rot),
            "pose_mat_cols": mat4_to_col_major(pose_world),
            "skin_mat_cols": mat4_to_col_major(skin_mat),
        }
    return bones_out


def scenario_fk_chain_roll() -> dict:
    reset_scene()
    bone_defs = [
        {"name": "root", "parent": None, "head": [0, 0, 0], "tail": [0, 0, 1], "roll": math.radians(45.0)},
        {"name": "mid", "parent": "root", "head": [0, 0, 1], "tail": [0, 0, 2], "roll": math.radians(-30.0)},
        {"name": "tip", "parent": "mid", "head": [0, 0, 2], "tail": [0, 0, 2.8], "roll": math.radians(20.0)},
    ]
    arm = create_armature("FK_Roll", bone_defs)
    bpy.ops.object.mode_set(mode="POSE")
    p_root = arm.pose.bones["root"]
    p_root.rotation_mode = "XYZ"
    p_root.rotation_euler = Euler((math.radians(60.0), 0.0, 0.0), "XYZ")
    p_mid = arm.pose.bones["mid"]
    p_mid.rotation_mode = "XYZ"
    p_mid.rotation_euler = Euler((0.0, 0.0, math.radians(30.0)), "XYZ")
    p_tip = arm.pose.bones["tip"]
    p_tip.rotation_mode = "XYZ"
    p_tip.rotation_euler = Euler((math.radians(-25.0), math.radians(15.0), 0.0), "XYZ")
    bpy.ops.object.mode_set(mode="OBJECT")
    return {
        "bone_defs": bone_defs,
        "pose_euler_xyz_deg": {
            "root": [60.0, 0.0, 0.0],
            "mid": [0.0, 0.0, 30.0],
            "tip": [-25.0, 15.0, 0.0],
        },
        "bones": snapshot_armature(arm),
    }


def scenario_fk_scale(inherit_mode: str) -> dict:
    reset_scene()
    bone_defs = [
        {"name": "root", "parent": None, "head": [0, 0, 0], "tail": [0, 0, 1], "roll": 0.0},
        {
            "name": "child",
            "parent": "root",
            "head": [0, 0, 1],
            "tail": [0, 0, 2],
            "roll": 0.0,
            "inherit_scale": inherit_mode,
        },
    ]
    arm = create_armature(f"FK_Scale_{inherit_mode}", bone_defs)
    bpy.ops.object.mode_set(mode="POSE")
    p_root = arm.pose.bones["root"]
    p_root.rotation_mode = "XYZ"
    p_root.rotation_euler = Euler((0.0, 0.0, 0.0), "XYZ")
    p_root.scale = Vector((1.5, 1.2, 0.8))
    bpy.ops.object.mode_set(mode="OBJECT")
    return {
        "inherit_scale": inherit_mode,
        "root_scale": [1.5, 1.2, 0.8],
        "bone_defs": bone_defs,
        "bones": snapshot_armature(arm),
    }


def scenario_ik(use_pole: bool) -> dict:
    reset_scene()
    knee_y = -0.05 if use_pole else 0.0
    bone_defs = [
        {"name": "upper", "parent": None, "head": [0.0, 0.0, 0.0], "tail": [0.0, knee_y, 1.0], "roll": 0.0},
        {"name": "lower", "parent": "upper", "head": [0.0, knee_y, 1.0], "tail": [0.0, 0.0, 2.0], "roll": 0.0, "connected": True},
    ]
    arm = create_armature("IK_TwoBone", bone_defs)
    target_pos = [0.9, 0.25, 1.1]
    pole_pos = [0.0, -1.5, 1.0]

    target_obj = bpy.data.objects.new("IK_Target", None)
    target_obj.location = Vector(target_pos)
    bpy.context.collection.objects.link(target_obj)

    pole_obj = None
    if use_pole:
        pole_obj = bpy.data.objects.new("IK_Pole", None)
        pole_obj.location = Vector(pole_pos)
        bpy.context.collection.objects.link(pole_obj)

    bpy.ops.object.mode_set(mode="POSE")
    pb = arm.pose.bones["lower"]
    c = pb.constraints.new("IK")
    c.target = target_obj
    c.chain_count = 2
    c.use_tail = True
    c.iterations = 500
    if use_pole:
        c.pole_target = pole_obj
        c.pole_angle = math.radians(-90.0)
    bpy.ops.object.mode_set(mode="OBJECT")

    return {
        "bone_defs": bone_defs,
        "target": target_pos,
        "pole": pole_pos if use_pole else None,
        "pole_angle_deg": -90.0 if use_pole else 0.0,
        "bones": snapshot_armature(arm),
    }


def scenario_constraints_copy() -> dict:
    reset_scene()
    bone_defs = [
        {"name": "ctrl", "parent": None, "head": [0.0, 0.0, 0.0], "tail": [0.0, 0.0, 1.0], "roll": 0.0},
        {"name": "copy_loc", "parent": None, "head": [2.0, 0.0, 0.0], "tail": [2.0, 0.0, 1.0], "roll": 0.0},
        {"name": "copy_rot", "parent": None, "head": [4.0, 0.0, 0.0], "tail": [4.0, 0.0, 1.0], "roll": 0.0},
        {"name": "lim_loc", "parent": None, "head": [6.0, 0.0, 0.0], "tail": [6.0, 0.0, 1.0], "roll": 0.0},
        {"name": "lim_rot", "parent": None, "head": [8.0, 0.0, 0.0], "tail": [8.0, 0.0, 1.0], "roll": 0.0},
    ]
    arm = create_armature("Constraints_Copy", bone_defs)
    bpy.ops.object.mode_set(mode="POSE")

    p_ctrl = arm.pose.bones["ctrl"]
    # Note: bone rest points +Z, so bone local Y is world +Z, local X is world +X, local Z is world -Y.
    p_ctrl.location = Vector((0.4, 0.6, -0.2))
    p_ctrl.rotation_mode = "XYZ"
    p_ctrl.rotation_euler = Euler((math.radians(35.0), math.radians(15.0), math.radians(-20.0)), "XYZ")

    c_loc = arm.pose.bones["copy_loc"].constraints.new("COPY_LOCATION")
    c_loc.target = arm
    c_loc.subtarget = "ctrl"
    c_loc.owner_space = "WORLD"
    c_loc.target_space = "WORLD"
    c_loc.influence = 0.5

    c_rot = arm.pose.bones["copy_rot"].constraints.new("COPY_ROTATION")
    c_rot.target = arm
    c_rot.subtarget = "ctrl"
    c_rot.owner_space = "WORLD"
    c_rot.target_space = "WORLD"
    c_rot.mix_mode = "REPLACE"
    c_rot.influence = 1.0

    p_ll = arm.pose.bones["lim_loc"]
    p_ll.location = Vector((1.5, 2.0, -3.0))
    c_ll = p_ll.constraints.new("LIMIT_LOCATION")
    c_ll.owner_space = "LOCAL"
    c_ll.use_min_x = True
    c_ll.use_max_x = True
    c_ll.min_x = -0.5
    c_ll.max_x = 0.5
    c_ll.use_min_y = True
    c_ll.use_max_y = True
    c_ll.min_y = -0.25
    c_ll.max_y = 0.75
    c_ll.use_min_z = True
    c_ll.use_max_z = True
    c_ll.min_z = -0.4
    c_ll.max_z = 0.4

    p_lr = arm.pose.bones["lim_rot"]
    p_lr.rotation_mode = "XYZ"
    p_lr.rotation_euler = Euler((math.radians(80.0), math.radians(-60.0), math.radians(45.0)), "XYZ")
    c_lr = p_lr.constraints.new("LIMIT_ROTATION")
    c_lr.owner_space = "LOCAL"
    c_lr.use_limit_x = True
    c_lr.min_x = math.radians(-30.0)
    c_lr.max_x = math.radians(40.0)
    c_lr.use_limit_y = True
    c_lr.min_y = math.radians(-20.0)
    c_lr.max_y = math.radians(20.0)
    c_lr.use_limit_z = True
    c_lr.min_z = math.radians(-15.0)
    c_lr.max_z = math.radians(25.0)

    bpy.ops.object.mode_set(mode="OBJECT")
    return {
        "bone_defs": bone_defs,
        "bones": snapshot_armature(arm),
    }


def scenario_constraints_track() -> dict:
    reset_scene()
    bone_defs = [
        {"name": "target", "parent": None, "head": [1.5, 1.0, 2.0], "tail": [1.5, 1.0, 2.5], "roll": 0.0},
        {"name": "aim", "parent": None, "head": [0.0, 0.0, 0.0], "tail": [0.0, 0.0, 1.0], "roll": 0.0},
        {"name": "mover", "parent": None, "head": [3.0, 0.0, 0.0], "tail": [3.0, 0.0, 1.0], "roll": 0.0},
        {"name": "prop", "parent": None, "head": [3.5, 0.2, 0.8], "tail": [3.5, 0.2, 1.3], "roll": 0.0},
    ]
    arm = create_armature("Constraints_Track", bone_defs)
    bpy.ops.object.mode_set(mode="POSE")

    c_track = arm.pose.bones["aim"].constraints.new("DAMPED_TRACK")
    c_track.target = arm
    c_track.subtarget = "target"
    c_track.track_axis = "TRACK_Y"
    c_track.influence = 1.0

    # ChildOf inverse matrix = rest inverse of target bone
    c_child = arm.pose.bones["prop"].constraints.new("CHILD_OF")
    c_child.target = arm
    c_child.subtarget = "mover"
    c_child.inverse_matrix = arm.data.bones["mover"].matrix_local.inverted()

    # Now move & rotate mover
    p_mover = arm.pose.bones["mover"]
    p_mover.location = Vector((0.5, 1.0, -0.3))
    p_mover.rotation_mode = "XYZ"
    p_mover.rotation_euler = Euler((math.radians(45.0), 0.0, math.radians(-30.0)), "XYZ")

    bpy.ops.object.mode_set(mode="OBJECT")
    return {
        "bone_defs": bone_defs,
        "bones": snapshot_armature(arm),
    }


def make_tube_mesh_and_weights():
    """20-vertex square prism along Z in [0, 2] with smooth linear weights between 'upper' and 'lower'."""
    rings_z = [0.0, 0.5, 1.0, 1.5, 2.0]
    w_lower_per_ring = [0.0, 0.25, 0.5, 0.75, 1.0]
    r = 0.2
    corners = [(-r, -r), (r, -r), (r, r), (-r, r)]
    verts = []
    weights = []  # [{"upper": w0, "lower": w1}]
    for rz, wl in zip(rings_z, w_lower_per_ring):
        wu = 1.0 - wl
        for cx, cy in corners:
            verts.append([cx, cy, rz])
            weights.append({"upper": wu, "lower": wl})
    faces = []
    for ring in range(len(rings_z) - 1):
        base0 = ring * 4
        base1 = (ring + 1) * 4
        for i in range(4):
            j = (i + 1) % 4
            faces.append([base0 + i, base0 + j, base1 + j, base1 + i])
    return verts, faces, weights


def scenario_skinning(preserve_volume: bool) -> dict:
    reset_scene()
    bone_defs = [
        {"name": "upper", "parent": None, "head": [0.0, 0.0, 0.0], "tail": [0.0, 0.0, 1.0], "roll": 0.0},
        {"name": "lower", "parent": "upper", "head": [0.0, 0.0, 1.0], "tail": [0.0, 0.0, 2.0], "roll": 0.0, "connected": True},
    ]
    arm = create_armature("Skin_Arm", bone_defs)
    rest_verts, faces, weights = make_tube_mesh_and_weights()

    mesh = bpy.data.meshes.new("Skin_Tube_Mesh")
    mesh.from_pydata([tuple(v) for v in rest_verts], [], faces)
    mesh.update()
    mesh_obj = bpy.data.objects.new("Skin_Tube", mesh)
    bpy.context.collection.objects.link(mesh_obj)

    vg_u = mesh_obj.vertex_groups.new(name="upper")
    vg_l = mesh_obj.vertex_groups.new(name="lower")
    for vi, w in enumerate(weights):
        if w["upper"] > 0.0:
            vg_u.add([vi], w["upper"], "REPLACE")
        if w["lower"] > 0.0:
            vg_l.add([vi], w["lower"], "REPLACE")

    mod = mesh_obj.modifiers.new("Armature", type="ARMATURE")
    mod.object = arm
    mod.use_deform_preserve_volume = preserve_volume

    poses_out = {}
    test_poses = {
        "bend_90": (math.radians(90.0), 0.0, 0.0),
        "twist_120": (0.0, math.radians(120.0), 0.0),
        "bend_45_twist_60": (math.radians(45.0), math.radians(60.0), 0.0),
    }
    for pose_name, eul_xyz in test_poses.items():
        bpy.ops.object.mode_set(mode="POSE")
        pb = arm.pose.bones["lower"]
        pb.rotation_mode = "XYZ"
        pb.rotation_euler = Euler(eul_xyz, "XYZ")
        bpy.ops.object.mode_set(mode="OBJECT")
        bpy.context.view_layer.update()

        bones_snap = snapshot_armature(arm)
        deps = bpy.context.evaluated_depsgraph_get()
        eval_obj = mesh_obj.evaluated_get(deps)
        eval_mesh = eval_obj.to_mesh()
        deformed = [[float(c) for c in (eval_obj.matrix_world @ v.co)] for v in eval_mesh.vertices]
        eval_obj.to_mesh_clear()

        poses_out[pose_name] = {
            "lower_euler_xyz_rad": [float(x) for x in eul_xyz],
            "bones": bones_snap,
            "deformed_verts": deformed,
        }

    return {
        "preserve_volume": preserve_volume,
        "bone_defs": bone_defs,
        "rest_verts": rest_verts,
        "faces": faces,
        "weights": weights,
        "poses": poses_out,
    }


def main():
    default_out = os.path.join(tempfile.gettempdir(), "aetheria", "blender_rigging_golden.json")
    out_path = os.environ.get("AETHERIA_BLENDER_RIGGING_GOLDEN_JSON", default_out)
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)

    payload = {
        "blender_version": bpy.app.version_string,
        "blender_hash": bpy.app.build_hash.decode("utf-8", errors="ignore") if isinstance(bpy.app.build_hash, bytes) else str(bpy.app.build_hash),
        "scenarios": {
            "fk_chain_roll": scenario_fk_chain_roll(),
            "fk_chain_scale_full": scenario_fk_scale("FULL"),
            "fk_chain_scale_none": scenario_fk_scale("NONE"),
            "ik_two_bone": scenario_ik(False),
            "ik_two_bone_pole": scenario_ik(True),
            "constraints_copy": scenario_constraints_copy(),
            "constraints_track": scenario_constraints_track(),
            "skinning_lbs_tube": scenario_skinning(False),
            "skinning_dqs_tube": scenario_skinning(True),
        },
    }

    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(payload, f, indent=2)
    print(f"[rigging_golden] wrote {out_path} (Blender {payload['blender_version']} hash={payload['blender_hash']})")


if __name__ == "__main__":
    main()
