"""B2 differential oracle fixture generator for headless Blender 5.3.1 Physics.

Generates real per-frame golden data from Blender (Bullet RigidBody, Mantaflow
Liquid/Smoke, Cloth, Hair Dynamics, Ocean Tessendorf FFT, SoftBody Goal, Dynamic
Paint Waves, and Wind/Vortex Force Fields) matching all scenarios in
`core/motion/tests/blender_physics_parity.rs`.

Run with:
    blender -b --factory-startup --python-exit-code 1 --python scripts/generate-blender-physics-golden.py

Writes JSON path from `AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON` (or
`%TEMP%/aetheria/blender_physics_golden.json` by default).
"""

import json
import math
import os
import shutil
import tempfile
import bpy
import bmesh


DEFAULT_OUT = os.path.join(tempfile.gettempdir(), "aetheria", "blender_physics_golden.json")
OUT = os.environ.get("AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON", DEFAULT_OUT)
os.makedirs(os.path.dirname(OUT), exist_ok=True)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def to_yup(v):
    """Convert Blender Z-up (x, y, z) to Aetheria Y-up (x, z, -y)."""
    return [float(v[0]), float(v[2]), float(-v[1])]


result = {
    "_meta": {
        "blender_version": list(bpy.app.version),
        "blender_version_string": bpy.app.version_string,
        "blender_build_hash": bpy.app.build_hash.decode("utf-8", errors="replace"),
        "axes_note": "Values exported in Aetheria Y-up coordinates matching motion/tests/blender_physics_parity.rs.",
    }
}

# ---------------------------------------------------------------------------
# 1a. RigidBody Freefall (sphere r=0.25 at y0=10.0, g=-9.81, 30 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 31
sc.gravity = (0.0, 0.0, -9.81)
bpy.ops.rigidbody.world_add()
sc.rigidbody_world.substeps_per_frame = 10
sc.rigidbody_world.solver_iterations = 10

bpy.ops.mesh.primitive_ico_sphere_add(radius=0.25, location=(0.0, 0.0, 10.0))
ball = bpy.context.active_object
bpy.ops.rigidbody.object_add()
ball.rigid_body.collision_shape = "SPHERE"
ball.rigid_body.mass = 1.0
ball.rigid_body.linear_damping = 0.0
ball.rigid_body.use_deactivation = False

freefall_frames = []
for f in range(1, 32):
    sc.frame_set(f)
    freefall_frames.append({
        "step": f - 1,
        "t": round((f - 1) / 60.0, 6),
        "y": round(float(ball.matrix_world.translation.z), 6),
    })
result["rb_freefall"] = {
    "y0": 10.0,
    "gravity": -9.81,
    "dt": 1.0 / 60.0,
    "frames": freefall_frames,
}

# ---------------------------------------------------------------------------
# 1b. RigidBody 5-box stack (size=0.8, centers 0.4 + i*0.805, 90 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 91
sc.gravity = (0.0, 0.0, -9.81)
bpy.ops.rigidbody.world_add()
sc.rigidbody_world.substeps_per_frame = 10
sc.rigidbody_world.solver_iterations = 10

bpy.ops.mesh.primitive_plane_add(size=12.0, location=(0.0, 0.0, 0.0))
g_obj = bpy.context.active_object
bpy.ops.rigidbody.object_add()
g_obj.rigid_body.type = "PASSIVE"
g_obj.rigid_body.friction = 0.8

stack_boxes = []
for i in range(5):
    bpy.ops.mesh.primitive_cube_add(size=0.8, location=(0.0, 0.0, 0.4 + i * 0.805))
    b = bpy.context.active_object
    bpy.ops.rigidbody.object_add()
    b.rigid_body.collision_shape = "BOX"
    b.rigid_body.mass = 1.0
    b.rigid_body.friction = 0.8
    b.rigid_body.restitution = 0.0
    stack_boxes.append(b)

stack_frames = []
for f in range(1, 92):
    sc.frame_set(f)
    stack_frames.append({
        "step": f - 1,
        "boxes_y": [round(float(b.matrix_world.translation.z), 6) for b in stack_boxes],
    })
result["rb_stack_5box"] = {
    "frames": stack_frames,
    "final_top_y": stack_frames[-1]["boxes_y"][-1],
}

# ---------------------------------------------------------------------------
# 1c. RigidBody thin wall vs fast projectile (120 m/s): Bullet tunnels vs Jolt CCD
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 10
sc.gravity = (0.0, 0.0, 0.0)
bpy.ops.rigidbody.world_add()
sc.rigidbody_world.substeps_per_frame = 10

bpy.ops.mesh.primitive_cube_add(size=1.0, location=(2.0, 5.0, 2.0))
wall = bpy.context.active_object
wall.scale = (0.06, 4.0, 4.0)
bpy.ops.object.transform_apply(scale=True)
bpy.ops.rigidbody.object_add()
wall.rigid_body.type = "PASSIVE"
wall.rigid_body.collision_shape = "BOX"

bpy.ops.mesh.primitive_ico_sphere_add(radius=0.08, location=(0.0, 5.0, 2.0))
proj = bpy.context.active_object
bpy.ops.rigidbody.object_add()
proj.rigid_body.collision_shape = "SPHERE"
proj.rigid_body.mass = 0.5
proj.rigid_body.linear_damping = 0.0

bpy.ops.mesh.primitive_cube_add(size=0.4, location=(-2.25, 5.0, 2.0))
bat = bpy.context.active_object
bpy.ops.rigidbody.object_add()
bat.rigid_body.type = "ACTIVE"
bat.rigid_body.kinematic = True
bat.rigid_body.collision_shape = "BOX"
bat.keyframe_insert("location", frame=1)
bat.location = (-0.05, 5.0, 2.0)
bat.keyframe_insert("location", frame=2)
bat.keyframe_insert("location", frame=3)

ccd_frames = []
for f in range(1, 10):
    sc.frame_set(f)
    ccd_frames.append({
        "step": f - 1,
        "x": round(float(proj.matrix_world.translation.x), 6),
    })
result["rb_ccd_projectile"] = {
    "wall_x": 2.0,
    "bullet_substeps_10_frames": ccd_frames,
    "note": "Blender Bullet default substeps=10 without swept-sphere CCD tunnels through 0.06m thin wall; JoltPhysics CCD stops/bounces at x < 2.05.",
}

# ---------------------------------------------------------------------------
# 2. Mantaflow Liquid Dam Break (36 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 37
sc.gravity = (0.0, 0.0, -9.81)
liq_cache = os.path.join(tempfile.gettempdir(), "aetheria", "manta_liquid_cache")
shutil.rmtree(liq_cache, ignore_errors=True)

bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.7, 0.5, 0.7))
ldom = bpy.context.active_object
ldom.scale = (1.4, 1.0, 1.4)
bpy.ops.object.transform_apply(scale=True)
ldmod = ldom.modifiers.new("Fluid", "FLUID")
ldmod.fluid_type = "DOMAIN"
lds = ldmod.domain_settings
lds.domain_type = "LIQUID"
lds.resolution_max = 16
lds.use_mesh = True
lds.cache_directory = liq_cache
lds.cache_type = "ALL"

bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.30, 0.50, 0.60))
lflow = bpy.context.active_object
lflow.scale = (0.3, 0.5, 0.9)
bpy.ops.object.transform_apply(scale=True)
lfmod = lflow.modifiers.new("Fluid", "FLUID")
lfmod.fluid_type = "FLOW"
lfs = lfmod.flow_settings
lfs.flow_type = "LIQUID"
lfs.flow_behavior = "GEOMETRY"

with bpy.context.temp_override(object=ldom, active_object=ldom):
    bpy.ops.fluid.bake_all()

liq_frames = []
for f in range(1, 38):
    sc.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get()
    eval_obj = ldom.evaluated_get(dg)
    me = eval_obj.to_mesh()
    n_v = len(me.vertices)
    if n_v > 0:
        avg_z = sum(v.co.z for v in me.vertices) / n_v
        max_x = max(v.co.x for v in me.vertices)
    else:
        avg_z = 0.0
        max_x = 0.0
    eval_obj.to_mesh_clear()
    liq_frames.append({
        "step": f - 1,
        "verts": n_v,
        "com_y": round(float(avg_z), 6),
        "max_x": round(float(max_x), 6),
    })
shutil.rmtree(liq_cache, ignore_errors=True)
result["liquid_dam_break"] = {"frames": liq_frames}

# ---------------------------------------------------------------------------
# 3a. Cloth 9x9 over moving sphere (45 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 46
sc.gravity = (0.0, 0.0, -9.81)

bpy.ops.mesh.primitive_uv_sphere_add(radius=0.35, location=(-0.15, 0.0, 0.25))
csph = bpy.context.active_object
csph.keyframe_insert("location", frame=1)
csph.location = (0.15, 0.0, 0.25)
csph.keyframe_insert("location", frame=46)
for fcurve in csph.animation_data.action.layers[0].strips[0].channelbag(csph.animation_data.action_slot).fcurves:
    for kp in fcurve.keyframe_points:
        kp.interpolation = "LINEAR"
csph.modifiers.new("Col", "COLLISION")

bm = bmesh.new()
grid_v = [[bm.verts.new((-0.6 + 1.2 * ix / 8.0, -0.6 + 1.2 * iy / 8.0, 0.65)) for ix in range(9)] for iy in range(9)]
for iy in range(8):
    for ix in range(8):
        bm.faces.new((grid_v[iy][ix], grid_v[iy][ix + 1], grid_v[iy + 1][ix + 1], grid_v[iy + 1][ix]))
cm = bpy.data.meshes.new("Cloth")
bm.to_mesh(cm)
bm.free()
cloth_o = bpy.data.objects.new("Cloth", cm)
sc.collection.objects.link(cloth_o)
vg = cloth_o.vertex_groups.new(name="pin")
vg.add([iy * 9 for iy in range(9)], 1.0, "REPLACE")
cmod = cloth_o.modifiers.new("Cloth", "CLOTH")
cmod.settings.vertex_group_mass = "pin"

cloth_frames = []
for f in range(1, 47):
    sc.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get()
    eval_c = cloth_o.evaluated_get(dg)
    cme = eval_c.to_mesh()
    sph_loc = csph.evaluated_get(dg).matrix_world.translation
    unpinned = [(cloth_o.matrix_world @ v.co) for i, v in enumerate(cme.vertices) if i % 9 != 0]
    min_d = min((p - sph_loc).length for p in unpinned)
    avg_y = sum(p.z for p in unpinned) / len(unpinned)
    # Track far right center vertex (iy=4, ix=8 -> idx 44) and center (iy=4, ix=4 -> idx 40).
    p_mid = cloth_o.matrix_world @ cme.vertices[40].co
    p_tip = cloth_o.matrix_world @ cme.vertices[44].co
    eval_c.to_mesh_clear()
    cloth_frames.append({
        "step": f - 1,
        "sphere_x": round(float(sph_loc.x), 6),
        "avg_y": round(float(avg_y), 6),
        "min_dist_to_sphere": round(float(min_d), 6),
        "center_pos": [round(v, 6) for v in to_yup(p_mid)],
        "free_edge_pos": [round(v, 6) for v in to_yup(p_tip)],
    })
result["cloth_moving_sphere"] = {"sphere_radius": 0.35, "frames": cloth_frames}

# ---------------------------------------------------------------------------
# 3b. Hair dynamics over static sphere (30 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 31
sc.gravity = (0.0, 0.0, -9.81)

bpy.ops.mesh.primitive_uv_sphere_add(radius=0.28, location=(0.0, 0.0, 1.0))
hsph = bpy.context.active_object
hsph.modifiers.new("Col", "COLLISION")

bpy.ops.mesh.primitive_plane_add(size=0.16, location=(0.0, 0.0, 1.32))
hobj = bpy.context.active_object
hobj.rotation_euler = (0.25, 0.25, 0.0)
hmod = hobj.modifiers.new("Hair", "PARTICLE_SYSTEM")
hps = hobj.particle_systems[0]
hps.settings.type = "HAIR"
hps.settings.count = 6
hps.settings.hair_length = 0.45
hps.settings.hair_step = 8
hps.use_hair_dynamics = True
hps.cloth.settings.pin_stiffness = 0.0
hps.cloth.settings.bending_stiffness = 0.05
hps.cloth.settings.quality = 5

hair_frames = []
for f in range(1, 32):
    sc.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get()
    heval = hobj.evaluated_get(dg).particle_systems[0]
    sph_loc = hsph.matrix_world.translation
    tips_z = []
    ratios = []
    min_d = 1e9
    for pt in heval.particles:
        pts_w = [hobj.matrix_world @ k.co for k in pt.hair_keys]
        tips_z.append(pts_w[-1].z)
        slen = sum((pts_w[k + 1] - pts_w[k]).length for k in range(len(pts_w) - 1))
        ratios.append(slen / 0.45)
        for pw in pts_w[1:]:
            min_d = min(min_d, (pw - sph_loc).length)
    hair_frames.append({
        "step": f - 1,
        "avg_tip_y": round(float(sum(tips_z) / len(tips_z)), 6),
        "avg_len_ratio": round(float(sum(ratios) / len(ratios)), 6),
        "min_dist_to_sphere": round(float(min_d), 6),
    })
result["hair_static_sphere"] = {"head_radius": 0.28, "frames": hair_frames}

# ---------------------------------------------------------------------------
# 4. Ocean Tessendorf FFT (wave_scale=1.5 vs 1.0, t=0.0 vs t=0.8)
# ---------------------------------------------------------------------------
def eval_ocean(wave_scale, time_s):
    clear_scene()
    bpy.ops.mesh.primitive_plane_add(size=2.0)
    op = bpy.context.active_object
    om = op.modifiers.new("Ocean", "OCEAN")
    om.geometry_mode = "GENERATE"
    om.resolution = 6
    om.spatial_size = 20
    om.wind_velocity = 14.0
    om.wave_alignment = 0.85
    om.wave_scale_min = 2.0
    om.wave_scale = wave_scale
    om.choppiness = 1.0
    om.spectrum = "JONSWAP"
    om.time = time_s
    dg = bpy.context.evaluated_depsgraph_get()
    eo = op.evaluated_get(dg)
    me = eo.to_mesh()
    n = len(me.vertices)
    rms_h = math.sqrt(sum(v.co.z ** 2 for v in me.vertices) / n)
    eo.to_mesh_clear()
    return rms_h, n


o_rms_15_t0, o_n = eval_ocean(1.5, 0.0)
o_rms_15_t08, _ = eval_ocean(1.5, 0.8)
o_rms_10_t0, _ = eval_ocean(1.0, 0.0)
result["ocean_jonswap"] = {
    "verts": o_n,
    "rms_h_scale15_t0": round(o_rms_15_t0, 6),
    "rms_h_scale15_t08": round(o_rms_15_t08, 6),
    "rms_h_scale10_t0": round(o_rms_10_t0, 6),
    "scale_ratio": round(o_rms_15_t0 / max(1e-9, o_rms_10_t0), 6),
}

# ---------------------------------------------------------------------------
# 5. Mantaflow Smoke Buoyant Plume (res=16, 20 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 21
smk_cache = os.path.join(tempfile.gettempdir(), "aetheria", "manta_smoke_cache")
shutil.rmtree(smk_cache, ignore_errors=True)

bpy.ops.mesh.primitive_cube_add(size=1.2, location=(0.0, 0.0, 0.6))
sdom = bpy.context.active_object
sdmod = sdom.modifiers.new("Fluid", "FLUID")
sdmod.fluid_type = "DOMAIN"
sds = sdmod.domain_settings
sds.domain_type = "GAS"
sds.resolution_max = 16
sds.cache_directory = smk_cache
sds.cache_type = "ALL"

bpy.ops.mesh.primitive_uv_sphere_add(radius=0.25, location=(0.0, 0.0, 0.25))
sflow = bpy.context.active_object
sfmod = sflow.modifiers.new("Fluid", "FLUID")
sfmod.fluid_type = "FLOW"
sfs = sfmod.flow_settings
sfs.flow_type = "SMOKE"
sfs.flow_behavior = "INFLOW"
sfs.density = 1.0
sfs.temperature = 1.5

with bpy.context.temp_override(object=sdom, active_object=sdom):
    bpy.ops.fluid.bake_all()

smoke_frames = []
for f in range(1, 22):
    sc.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get()
    dm = sdom.evaluated_get(dg).modifiers["Fluid"].domain_settings
    nx, ny, nz = dm.domain_resolution
    dens = list(dm.density_grid)
    tot = float(sum(dens))
    com_rel_h = 0.0
    if tot > 1e-6:
        z_sum = 0.0
        for iz in range(nz):
            for iy in range(ny):
                for ix in range(nx):
                    z_sum += dens[(iz * ny + iy) * nx + ix] * (iz + 0.5) / nz
        com_rel_h = z_sum / tot
    smoke_frames.append({
        "step": f - 1,
        "total_density": round(tot, 6),
        "com_rel_h": round(com_rel_h, 6),
    })
shutil.rmtree(smk_cache, ignore_errors=True)
result["smoke_buoyant_plume"] = {"frames": smoke_frames}

# ---------------------------------------------------------------------------
# 6a. SoftBody goal=0.5 (cube 0.5 at y=2.0, 30 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 31
sc.gravity = (0.0, 0.0, -9.81)

bpy.ops.mesh.primitive_cube_add(size=0.5, location=(0.0, 0.0, 2.0))
sbo = bpy.context.active_object
sbmod = sbo.modifiers.new("SB", "SOFT_BODY")
sbs = sbmod.settings
sbs.use_goal = True
sbs.goal_default = 0.5
sbs.goal_spring = 0.5
sbs.mass = 1.0

sb_frames = []
for f in range(1, 32):
    sc.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get()
    eval_sb = sbo.evaluated_get(dg)
    me = eval_sb.to_mesh()
    avg_z = sum((sbo.matrix_world @ v.co).z for v in me.vertices) / len(me.vertices)
    eval_sb.to_mesh_clear()
    sb_frames.append({"step": f - 1, "avg_y": round(float(avg_z), 6)})
result["softbody_goal_05"] = {"frames": sb_frames}

# ---------------------------------------------------------------------------
# 6b. Dynamic Paint Waves (17x17 plane, brush r=0.25 x=-0.5..0.5, 20 steps @ 60fps)
# ---------------------------------------------------------------------------
clear_scene()
sc = bpy.context.scene
sc.render.fps = 60
sc.frame_start = 1
sc.frame_end = 21

bpy.ops.mesh.primitive_grid_add(x_subdivisions=16, y_subdivisions=16, size=2.0, location=(0.0, 0.0, 0.0))
canv = bpy.context.active_object
bpy.ops.mesh.primitive_uv_sphere_add(radius=0.25, location=(-0.5, 0.0, 0.0))
br = bpy.context.active_object
br.keyframe_insert("location", frame=1)
br.location = (0.5, 0.0, 0.0)
br.keyframe_insert("location", frame=21)
for fcurve in br.animation_data.action.layers[0].strips[0].channelbag(br.animation_data.action_slot).fcurves:
    for kp in fcurve.keyframe_points:
        kp.interpolation = "LINEAR"

dp_c = canv.modifiers.new("DP", "DYNAMIC_PAINT")
dp_c.ui_type = "CANVAS"
with bpy.context.temp_override(object=canv, active_object=canv):
    bpy.ops.dpaint.type_toggle(type="CANVAS")
cs = dp_c.canvas_settings.canvas_surfaces[0]
cs.surface_type = "WAVE"
cs.frame_start = 1
cs.frame_end = 21

dp_b = br.modifiers.new("DPB", "DYNAMIC_PAINT")
dp_b.ui_type = "BRUSH"
with bpy.context.temp_override(object=br, active_object=br):
    bpy.ops.dpaint.type_toggle(type="BRUSH")

dp_frames = []
for f in range(1, 22):
    sc.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get()
    eval_c = canv.evaluated_get(dg)
    dme = eval_c.to_mesh()
    zs = [v.co.z for v in dme.vertices]
    eval_c.to_mesh_clear()
    dp_frames.append({
        "step": f - 1,
        "min_h": round(float(min(zs)), 6),
        "max_h": round(float(max(zs)), 6),
    })
result["dynamic_paint_waves"] = {"frames": dp_frames}

# ---------------------------------------------------------------------------
# 6c. Force Fields: Wind (Plane +X, flow=0) & Vortex (Point +Z, ts=1/60)
# ---------------------------------------------------------------------------
def run_particle_field(kind, shape, fps, frame_end, timestep):
    clear_scene()
    sc = bpy.context.scene
    sc.render.fps = fps
    sc.frame_start = 1
    sc.frame_end = frame_end
    sc.gravity = (0.0, 0.0, 0.0)

    bpy.ops.object.effector_add(type=kind, location=(0.0, 0.0, 0.0))
    ef = bpy.context.active_object
    if kind == "WIND":
        ef.rotation_euler = (0.0, math.pi / 2.0, 0.0)  # +X
    ef.field.strength = 5.0
    ef.field.falloff_power = 0.0
    ef.field.shape = shape
    ef.field.flow = 0.0

    bm = bmesh.new()
    bm.verts.new((0.0, 0.0, 0.0))
    pme = bpy.data.meshes.new("P")
    bm.to_mesh(pme)
    bm.free()
    po = bpy.data.objects.new("P", pme)
    sc.collection.objects.link(po)
    po.location = (1.0, 0.0, 0.0)
    po.modifiers.new("PS", "PARTICLE_SYSTEM")
    ps = po.particle_systems[0].settings
    ps.count = 1
    ps.frame_start = 1
    ps.frame_end = 1
    ps.lifetime = 100
    ps.physics_type = "NEWTON"
    ps.normal_factor = 0.0
    ps.mass = 1.0
    ps.effector_weights.gravity = 0.0
    ps.timestep = timestep

    frames = []
    for f in range(1, frame_end + 1):
        sc.frame_set(f)
        dg = bpy.context.evaluated_depsgraph_get()
        pt = po.evaluated_get(dg).particle_systems[0].particles[0]
        loc = [round(float(v), 6) for v in pt.location]
        vel = [round(float(v), 6) for v in pt.velocity]
        frames.append({
            "step": f - 1,
            "pos": loc,
            "vel": vel,
            "radius": round(float(pt.location.length), 6),
        })
    return frames


wind_60_default_ts = run_particle_field("WIND", "PLANE", 60, 31, 0.04)
wind_accel_default_ts = (wind_60_default_ts[1]["vel"][0] - wind_60_default_ts[0]["vel"][0]) * 60.0
wind_60 = run_particle_field("WIND", "PLANE", 60, 31, 1.0 / 60.0)
# Note: in particle step dv = a * (1/fps), so Blender acceleration = dv / (1/fps)
wind_accel_x = (wind_60[1]["vel"][0] - wind_60[0]["vel"][0]) * 60.0
vortex_pt_frames = run_particle_field("VORTEX", "POINT", 60, 31, 1.0 / 60.0)

result["force_fields"] = {
    "wind_plane_x_accel_default_ts": round(wind_accel_default_ts, 6),
    "wind_plane_x_accel": round(wind_accel_x, 6),
    "wind_60fps_frames": wind_60_default_ts,
    "vortex_point_z_frames": vortex_pt_frames,
}

with open(OUT, "w", encoding="utf-8") as fp:
    json.dump(result, fp, indent=2)
print(f"Wrote Blender physics golden JSON to {OUT}")
