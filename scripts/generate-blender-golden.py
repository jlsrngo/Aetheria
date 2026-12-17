"""Fase 4 differential oracle fixture generator for headless Blender 5.1.x.

Run with:
    blender -b --factory-startup --python scripts/generate-blender-golden.py

Writes the JSON path specified by AETHERIA_BLENDER_GOLDEN_JSON (or
%TEMP%/opencode/blender_golden.json by default).
"""

import json
import math
import os
import tempfile
import bpy
import bmesh

DEFAULT_OUT = os.path.join(tempfile.gettempdir(), "opencode", "blender_golden.json")
OUT = os.environ.get("AETHERIA_BLENDER_GOLDEN_JSON", DEFAULT_OUT)
os.makedirs(os.path.dirname(OUT), exist_ok=True)

result = {
    "_meta": {
        "blender_version": list(bpy.app.version),
        "blender_version_string": bpy.app.version_string,
        "blender_build_hash": bpy.app.build_hash.decode("utf-8", errors="replace"),
    }
}

bpy.ops.wm.read_factory_settings(use_empty=True)


def make_cube(name="Cube", size=2.0, shift=(0.0, 0.0, 0.0)):
    mesh = bpy.data.meshes.new(name)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    bpy.context.view_layer.objects.active = obj
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=size)
    if shift != (0.0, 0.0, 0.0):
        for v in bm.verts:
            v.co.x += shift[0]
            v.co.y += shift[1]
            v.co.z += shift[2]
    return mesh, obj, bm


def dump_mesh(mesh):
    return {
        "verts": [list(v.co) for v in mesh.vertices],
        "faces": [list(p.vertices) for p in mesh.polygons],
    }


def apply_and_dump(obj):
    depsgraph = bpy.context.evaluated_depsgraph_get()
    eval_obj = obj.evaluated_get(depsgraph)
    eval_mesh = eval_obj.to_mesh()
    data = dump_mesh(eval_mesh)
    eval_obj.to_mesh_clear()
    return data


# --- 1. Bevel (general: all edges, width 0.1, segs 1/4, WIDTH & DEPTH modes) ---
mesh, obj, bm = make_cube("BevelAll")
bmesh.ops.bevel(
    bm,
    geom=list(bm.edges),
    offset=0.1,
    segments=1,
    profile=0.5,
    affect="EDGES",
)
bm.to_mesh(mesh)
bm.free()
result["bevel"] = dump_mesh(mesh)

for seg, otype, key in [
    (4, "OFFSET", "bevel_seg4"),
    (1, "WIDTH", "bevel_width"),
    (1, "DEPTH", "bevel_depth"),
]:
    m, o, b = make_cube(key)
    bmesh.ops.bevel(
        b,
        geom=list(b.edges),
        offset=0.1,
        offset_type=otype,
        segments=seg,
        profile=0.5,
        affect="EDGES",
    )
    b.to_mesh(m)
    b.free()
    result[key] = dump_mesh(m)

# --- 2. Bevel (vertical prism edges) ---
mesh, obj, bm = make_cube("BevelVert")
vert_edges = [e for e in bm.edges if abs(e.verts[0].co.z - e.verts[1].co.z) > 1.9]
bmesh.ops.bevel(bm, geom=vert_edges, offset=0.1, segments=1, profile=0.5)
bm.to_mesh(mesh)
bm.free()
result["bevel_vertical"] = dump_mesh(mesh)

# --- 3. Poke (K4) ---
mesh, obj, bm = make_cube("Poke")
bmesh.ops.poke(bm, faces=list(bm.faces))
bm.to_mesh(mesh)
bm.free()
result["poke"] = dump_mesh(mesh)

# --- 4. Triangulate (asymmetric trapezoid prism, unique beauty diagonals) ---
mesh = bpy.data.meshes.new("Prism")
obj = bpy.data.objects.new("Prism", mesh)
bpy.context.collection.objects.link(obj)
bm = bmesh.new()
pv = [(0, 0, 0), (3, 0, 0), (2, 2, 0), (0, 2, 0), (0, 0, 1), (3, 0, 1), (2, 2, 1), (0, 2, 1)]
vs = [bm.verts.new(p) for p in pv]
for f in [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]:
    bm.faces.new([vs[i] for i in f])
bmesh.ops.triangulate(bm, faces=list(bm.faces))
bm.to_mesh(mesh)
bm.free()
result["triangulate"] = dump_mesh(mesh)

# --- 5. Vertex bevel (K2/K16 vmesh cubic: seg 1/3/4/6) ---
for seg, key in [
    (1, "vertex_bevel_seg1"),
    (3, "vertex_bevel_seg3"),
    (4, "vertex_bevel_seg4"),
    (6, "vertex_bevel_seg6"),
]:
    mesh, obj, bm = make_cube(key)
    cv = [
        v
        for v in bm.verts
        if abs(v.co.x - 1.0) < 1e-9 and abs(v.co.y - 1.0) < 1e-9 and abs(v.co.z - 1.0) < 1e-9
    ][0]
    bmesh.ops.bevel(bm, geom=[cv], offset=0.6, segments=seg, profile=0.5, affect="VERTICES")
    bm.to_mesh(mesh)
    bm.free()
    result[key] = dump_mesh(mesh)

# --- 6. Inset region (K3) ---
mesh, obj, bm = make_cube("Inset")
top_faces = [f for f in bm.faces if f.normal.z > 0.9]
bmesh.ops.inset_region(bm, faces=top_faces, thickness=0.25, depth=0.0, use_even_offset=True)
bm.to_mesh(mesh)
bm.free()
result["inset"] = dump_mesh(mesh)

# --- 7. Extrude face region (K3) ---
mesh, obj, bm = make_cube("Extrude")
top_face = [f for f in bm.faces if f.normal.z > 0.9][0]
ret = bmesh.ops.extrude_face_region(bm, geom=[top_face])
for g in ret["geom"]:
    if isinstance(g, bmesh.types.BMVert):
        g.co.z += 0.5
bm.to_mesh(mesh)
bm.free()
result["extrude"] = dump_mesh(mesh)

# --- 8. Solidify (K6) ---
mesh2 = bpy.data.meshes.new("Quad")
obj2 = bpy.data.objects.new("Quad", mesh2)
bpy.context.collection.objects.link(obj2)
bpy.context.view_layer.objects.active = obj2
bm2 = bmesh.new()
vs = [bm2.verts.new((x, y, 0.0)) for x, y in [(0, 0), (2, 0), (2, 1), (0, 1)]]
bm2.faces.new(vs)
bm2.to_mesh(mesh2)
bm2.free()
mod = obj2.modifiers.new(name="Solidify", type="SOLIDIFY")
mod.thickness = 0.2
mod.offset = 0.0
result["solidify"] = apply_and_dump(obj2)

# --- 9. K1 Beautify AREA on a convex kite with suboptimal diagonal ---
mesh = bpy.data.meshes.new("KiteBeautify")
obj = bpy.data.objects.new("KiteBeautify", mesh)
bpy.context.collection.objects.link(obj)
bm = bmesh.new()
# Convex kite in XY: (0,0), (2,-0.5), (3,0), (2,0.5) split along long diagonal (0)-(2).
kv = [bm.verts.new(p) for p in [(0.0, 0.0, 0.0), (2.0, -0.5, 0.0), (3.0, 0.0, 0.0), (2.0, 0.5, 0.0)]]
bm.faces.new([kv[0], kv[1], kv[2]])
bm.faces.new([kv[0], kv[2], kv[3]])
bm.edges.ensure_lookup_table()
bmesh.ops.beautify_fill(bm, faces=list(bm.faces), edges=list(bm.edges), method="AREA")
bm.to_mesh(mesh)
bm.free()
result["beautify_area"] = dump_mesh(mesh)

# --- 10. K4 Subsurf Catmull-Clark L1 & L2 (control cage + OpenSubdiv limit surface) ---
for lvl, key in [(1, "subsurf_l1"), (2, "subsurf_l2")]:
    mesh, obj, bm = make_cube(key)
    bm.to_mesh(mesh)
    bm.free()
    mod = obj.modifiers.new(name="Subsurf", type="SUBSURF")
    mod.levels = lvl
    mod.render_levels = lvl
    mod.use_limit_surface = True
    result[key] = apply_and_dump(obj)

    mesh_c, obj_c, bm_c = make_cube(f"{key}_cage")
    bm_c.to_mesh(mesh_c)
    bm_c.free()
    mod_c = obj_c.modifiers.new(name="SubsurfCage", type="SUBSURF")
    mod_c.levels = lvl
    mod_c.render_levels = lvl
    mod_c.use_limit_surface = False
    result[f"{key}_cage"] = apply_and_dump(obj_c)

# --- 11. K7 Boolean EXACT (Union / Difference / Intersect on coplanar overlapping boxes) ---
for op_name, key in [("UNION", "boolean_union"), ("DIFFERENCE", "boolean_diff"), ("INTERSECT", "boolean_intersect")]:
    ma, oa, bma = make_cube(f"{key}_A", size=2.0, shift=(0.0, 0.0, 0.0))
    bma.to_mesh(ma)
    bma.free()
    mb, ob, bmb = make_cube(f"{key}_B", size=2.0, shift=(1.0, 0.0, 0.0))
    bmb.to_mesh(mb)
    bmb.free()
    mod = oa.modifiers.new(name="Bool", type="BOOLEAN")
    mod.operation = op_name
    mod.solver = "EXACT"
    mod.object = ob
    result[key] = apply_and_dump(oa)

# --- 12. K8 Smooth modifier (factor 0.5, iterations 1 on cube) ---
mesh, obj, bm = make_cube("SmoothCube")
bm.to_mesh(mesh)
bm.free()
mod = obj.modifiers.new(name="Smooth", type="SMOOTH")
mod.factor = 0.5
mod.iterations = 1
result["smooth_1"] = apply_and_dump(obj)

# --- 13. K10 SimpleDeform Twist (90 deg around Z on cube) ---
mesh, obj, bm = make_cube("TwistCube")
bm.to_mesh(mesh)
bm.free()
mod = obj.modifiers.new(name="Twist", type="SIMPLE_DEFORM")
mod.deform_method = "TWIST"
mod.deform_axis = "Z"
mod.angle = math.radians(90.0)
result["simple_deform_twist"] = apply_and_dump(obj)

# --- 14. K13 Convex Hull ---
mesh = bpy.data.meshes.new("Hull")
obj = bpy.data.objects.new("Hull", mesh)
bpy.context.collection.objects.link(obj)
bm = bmesh.new()
hull_pts = [
    (1.0, 0.0, 0.0),
    (-1.0, 0.0, 0.0),
    (0.0, 1.0, 0.0),
    (0.0, -1.0, 0.0),
    (0.0, 0.0, 1.0),
    (0.0, 0.0, -1.0),
    (0.1, 0.2, 0.1),   # interior
    (-0.2, -0.1, 0.15), # interior
]
bvs = [bm.verts.new(p) for p in hull_pts]
ret = bmesh.ops.convex_hull(bm, input=bvs)
# Remove interior unused vertices
geom_used = set(ret["geom"])
for v in list(bm.verts):
    if v not in geom_used:
        bm.verts.remove(v)
bm.to_mesh(mesh)
bm.free()
result["convex_hull"] = dump_mesh(mesh)

# --- 15. K13 / GeoNode Dual Mesh on cube ---
mesh, obj, bm = make_cube("DualCube")
bm.to_mesh(mesh)
bm.free()
gn_mod = obj.modifiers.new(name="GN_Dual", type="NODES")
ng = bpy.data.node_groups.new("DualTree", "GeometryNodeTree")
ng.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
ng.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
n_in = ng.nodes.new("NodeGroupInput")
n_dual = ng.nodes.new("GeometryNodeDualMesh")
n_out = ng.nodes.new("NodeGroupOutput")
ng.links.new(n_in.outputs[0], n_dual.inputs[0])
ng.links.new(n_dual.outputs[0], n_out.inputs[0])
gn_mod.node_group = ng
result["dual_mesh"] = apply_and_dump(obj)

# --- 16. K14 Shrinkwrap NearestSurface (1x1x1 cube projected onto 2x2x2 cube) ---
mt, ot, bmt = make_cube("ShrinkTarget", size=2.0)
bmt.to_mesh(mt)
bmt.free()
ms, os_, bms = make_cube("ShrinkSrc", size=1.0)
bms.to_mesh(ms)
bms.free()
mod = os_.modifiers.new(name="Shrinkwrap", type="SHRINKWRAP")
mod.wrap_method = "NEAREST_SURFACEPOINT"
mod.target = ot
mod.offset = 0.0
result["shrinkwrap_nearest"] = apply_and_dump(os_)

# --- 17. K15 Mirror X (cube shifted +2 on X) ---
mesh, obj, bm = make_cube("MirrorCube", size=2.0, shift=(2.0, 0.0, 0.0))
bm.to_mesh(mesh)
bm.free()
mod = obj.modifiers.new(name="Mirror", type="MIRROR")
mod.use_axis = (True, False, False)
mod.use_bisect_axis = (False, False, False)
result["mirror_x"] = apply_and_dump(obj)

# --- 18. K17 Array Linear (count=3, constant offset (3, 0, 0)) ---
mesh, obj, bm = make_cube("ArrayCube", size=2.0)
bm.to_mesh(mesh)
bm.free()
mod = obj.modifiers.new(name="Array", type="ARRAY")
mod.count = 3
mod.use_relative_offset = False
mod.use_constant_offset = True
mod.constant_offset_displace = (3.0, 0.0, 0.0)
result["array_linear"] = apply_and_dump(obj)

# --- 19. K18 Bisect Plane (cube sliced at z = 0.25) ---
mesh, obj, bm = make_cube("BisectCube", size=2.0)
bmesh.ops.bisect_plane(
    bm,
    geom=list(bm.verts) + list(bm.edges) + list(bm.faces),
    plane_co=(0.0, 0.0, 0.25),
    plane_no=(0.0, 0.0, 1.0),
)
bm.to_mesh(mesh)
bm.free()
result["bisect_plane"] = dump_mesh(mesh)

# --- 20. GeoNode SetPosition (offset along vertex normal +0.25 on cube) ---
mesh, obj, bm = make_cube("GnSetPos")
bm.to_mesh(mesh)
bm.free()
gn_mod2 = obj.modifiers.new(name="GN_SetPos", type="NODES")
ng2 = bpy.data.node_groups.new("SetPosTree", "GeometryNodeTree")
ng2.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
ng2.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
n_in2 = ng2.nodes.new("NodeGroupInput")
n_set = ng2.nodes.new("GeometryNodeSetPosition")
n_out2 = ng2.nodes.new("NodeGroupOutput")
n_set.inputs["Offset"].default_value = (0.25, -0.5, 1.0)
ng2.links.new(n_in2.outputs[0], n_set.inputs["Geometry"])
ng2.links.new(n_set.outputs["Geometry"], n_out2.inputs[0])
gn_mod2.node_group = ng2
result["geonode_set_position"] = apply_and_dump(obj)

# --- 21. UV Addendum P2: Cube Project, Smart UV Project, LSCM/Conformal & ABF Unwrap ---
def dump_uvs(mesh):
    uv_layer = mesh.uv_layers.active
    face_uvs = []
    for p in mesh.polygons:
        face_uvs.append([[uv_layer.data[li].uv.x, uv_layer.data[li].uv.y] for li in p.loop_indices])
    return {
        "verts": [list(v.co) for v in mesh.vertices],
        "faces": [list(p.vertices) for p in mesh.polygons],
        "uvs": face_uvs,
    }

# 21a. UV Unwrap (ANGLE_BASED = ABF and CONFORMAL = LSCM) on an open hemisphere dome
def make_open_dome(name):
    mesh = bpy.data.meshes.new(name)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bm = bmesh.new()
    # 2-ring open dome (9 verts, 8 faces: 4 center tris + 4 outer quads -> clean open disk topology)
    v_top = bm.verts.new((0.0, 0.0, 1.0))
    r1 = []
    r2 = []
    for k in range(4):
        ang = k * (math.pi * 0.5)
        r1.append(bm.verts.new((0.7 * math.cos(ang), 0.7 * math.sin(ang), 0.7)))
        r2.append(bm.verts.new((1.0 * math.cos(ang), 1.0 * math.sin(ang), 0.0)))
    for k in range(4):
        kn = (k + 1) % 4
        bm.faces.new([v_top, r1[k], r1[kn]])
        bm.faces.new([r1[k], r2[k], r2[kn], r1[kn]])
    bm.to_mesh(mesh)
    bm.free()
    mesh.uv_layers.new(name="UVMap")
    return mesh, obj

for method, key in [("ANGLE_BASED", "uv_unwrap_abf"), ("CONFORMAL", "uv_unwrap_lscm")]:
    bpy.ops.object.select_all(action="DESELECT")
    m_d, o_d = make_open_dome(key)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.unwrap(method=method, margin=0.02)
    bpy.ops.object.mode_set(mode="OBJECT")
    result[key] = dump_uvs(m_d)

# 21b. UV Smart Project on 2x2x2 cube
bpy.ops.object.select_all(action="DESELECT")
mc, oc, bmc = make_cube("UvSmartCube")
bmc.to_mesh(mc)
bmc.free()
mc.uv_layers.new(name="UVMap")
oc.select_set(True)
bpy.context.view_layer.objects.active = oc
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.smart_project(angle_limit=math.radians(66.0), island_margin=0.02)
bpy.ops.object.mode_set(mode="OBJECT")
result["uv_smart_project"] = dump_uvs(mc)

# 21c. UV Cube Project on 2x2x2 cube
bpy.ops.object.select_all(action="DESELECT")
mc2, oc2, bmc2 = make_cube("UvCubeProj")
bmc2.to_mesh(mc2)
bmc2.free()
mc2.uv_layers.new(name="UVMap")
oc2.select_set(True)
bpy.context.view_layer.objects.active = oc2
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.cube_project(cube_size=2.0)
bpy.ops.object.mode_set(mode="OBJECT")
result["uv_cube_project"] = dump_uvs(mc2)

# --- 22. K-GP8 Grease Pencil cubic ease-in-out + Kelvinlet grab formula 6 oracle ---
# Evaluated inside Blender Python using exact Blender easing_cubic_in_out and
# BKE_kelvinlet_grab formula 6 constants (nu=0.4).
def blender_cubic_in_out(t):
    t2 = t * 2.0
    if t2 < 1.0:
        return 0.5 * t2 * t2 * t2
    t2 -= 2.0
    return 0.5 * (t2 * t2 * t2 + 2.0)

result["gp_cubic_ease"] = {
    "samples": [blender_cubic_in_out(i / 8.0) for i in range(9)],
}

nu = 0.4
a = 1.0 / (4.0 * math.pi)
b = a / (4.0 * (1.0 - nu))
rs = 2.0
def k_grab(r):
    re = math.sqrt(r * r + rs * rs)
    return (a - b) / re + (b * r * r) / (re * re * re) + a * rs * rs / (2.0 * re * re * re)

k0 = k_grab(0.0)
result["sculpt_kelvinlet_grab"] = {
    "rs": rs,
    "ratios": [[r, k_grab(r) / k0] for r in [0.0, 0.5, 1.0, 2.0, 4.0, 8.0]],
}

# --- 23. Additional UV + K14 Shrinkwrap TargetProject + Solidify NonManifold oracles ---
# 23a. K14 Shrinkwrap TargetProject on a 3x3 plane above a UV sphere
bpy.ops.object.select_all(action="DESELECT")
bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=10, radius=1.0, location=(0.0, 0.0, 0.0))
sph_tgt = bpy.context.active_object
bpy.ops.mesh.primitive_grid_add(x_subdivisions=3, y_subdivisions=3, size=1.0, location=(0.0, 0.0, 0.0))
pln_src = bpy.context.active_object
for v in pln_src.data.vertices:
    v.co.z = 1.5
sw2 = pln_src.modifiers.new(name="SW_TP", type="SHRINKWRAP")
sw2.target = sph_tgt
sw2.wrap_method = "TARGET_PROJECT"
sw2.wrap_mode = "ON_SURFACE"
sw2.offset = 0.1
result["shrinkwrap_target_project"] = apply_and_dump(pln_src)

# 23b. K6 Solidify non-manifold T-wall (3-fin junction sharing edge z=0..1 at origin)
bpy.ops.object.select_all(action="DESELECT")
m_nm = bpy.data.meshes.new("NmT")
o_nm = bpy.data.objects.new("NmT", m_nm)
bpy.context.collection.objects.link(o_nm)
bpy.context.view_layer.objects.active = o_nm
bm_nm = bmesh.new()
va = bm_nm.verts.new((0.0, 0.0, 0.0))
vb = bm_nm.verts.new((0.0, 0.0, 1.0))
vx0 = bm_nm.verts.new((1.0, 0.0, 0.0))
vx1 = bm_nm.verts.new((1.0, 0.0, 1.0))
vy0 = bm_nm.verts.new((0.0, 1.0, 0.0))
vy1 = bm_nm.verts.new((0.0, 1.0, 1.0))
vxn0 = bm_nm.verts.new((-1.0, 0.0, 0.0))
vxn1 = bm_nm.verts.new((-1.0, 0.0, 1.0))
bm_nm.faces.new([va, vx0, vx1, vb])
bm_nm.faces.new([va, vy0, vy1, vb])
bm_nm.faces.new([va, vxn0, vxn1, vb])
bm_nm.to_mesh(m_nm)
bm_nm.free()
sol_nm = o_nm.modifiers.new(name="SolNM", type="SOLIDIFY")
sol_nm.solidify_mode = "NON_MANIFOLD"
sol_nm.thickness = 0.1
sol_nm.offset = 0.0
result["solidify_nonmanifold"] = apply_and_dump(o_nm)

# 23c. UV Follow Active Quads on bent 3-quad strip
bpy.ops.object.select_all(action="DESELECT")
m_fq = bpy.data.meshes.new("FollowQuads")
o_fq = bpy.data.objects.new("FollowQuads", m_fq)
bpy.context.collection.objects.link(o_fq)
bpy.context.view_layer.objects.active = o_fq
bm_fq = bmesh.new()
v0 = bm_fq.verts.new((0.0, 0.0, 0.0))
v1 = bm_fq.verts.new((1.0, 0.0, 0.0))
v2 = bm_fq.verts.new((1.0, 1.0, 0.0))
v3 = bm_fq.verts.new((0.0, 1.0, 0.0))
v4 = bm_fq.verts.new((2.0, 0.2, 0.0))
v5 = bm_fq.verts.new((2.0, 1.2, 0.0))
v6 = bm_fq.verts.new((3.0, 0.6, 0.0))
v7 = bm_fq.verts.new((3.0, 1.6, 0.0))
fq0 = bm_fq.faces.new([v0, v1, v2, v3])
bm_fq.faces.new([v1, v4, v5, v2])
bm_fq.faces.new([v4, v6, v7, v5])
bm_fq.faces.active = fq0
bm_fq.to_mesh(m_fq)
bm_fq.free()
uvl = m_fq.uv_layers.new(name="UVMap")
uvl.data[0].uv = (0.0, 0.0)
uvl.data[1].uv = (0.25, 0.0)
uvl.data[2].uv = (0.25, 0.25)
uvl.data[3].uv = (0.0, 0.25)
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.follow_active_quads(mode="LENGTH_AVERAGE")
bpy.ops.object.mode_set(mode="OBJECT")
result["uv_follow_active_quads"] = dump_uvs(m_fq)

# 23d. UV Cylinder & Sphere projection on open cylinder/sphere
bpy.ops.object.select_all(action="DESELECT")
bpy.ops.mesh.primitive_cylinder_add(vertices=12, radius=1.0, depth=2.0, end_fill_type="NOTHING")
o_cyl = bpy.context.active_object
o_cyl.data.uv_layers.new(name="UVMap")
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.cylinder_project(direction="ALIGN_TO_OBJECT", align="POLAR_ZY", radius=1.0, clip_to_bounds=True, scale_to_bounds=True)
bpy.ops.object.mode_set(mode="OBJECT")
result["uv_cylinder_project"] = dump_uvs(o_cyl.data)

bpy.ops.object.select_all(action="DESELECT")
bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, radius=1.0)
o_sph = bpy.context.active_object
o_sph.data.uv_layers.new(name="UVMap")
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.sphere_project(direction="ALIGN_TO_OBJECT", align="POLAR_ZY", clip_to_bounds=True, scale_to_bounds=True)
bpy.ops.object.mode_set(mode="OBJECT")
result["uv_sphere_project"] = dump_uvs(o_sph.data)

# --- 24. Audit Round 1 Differential Oracles ---
# 24a. Wireframe closed manifold (thickness=0.2, offset=0.0 on 2x2x2 cube)
mw_m, ow_o, bmw = make_cube("WireframeCube")
bmw.to_mesh(mw_m); bmw.free()
m_wire = ow_o.modifiers.new(name="Wire", type="WIREFRAME")
m_wire.thickness = 0.2
m_wire.offset = 0.0
result["wireframe_cube"] = apply_and_dump(ow_o)

# 24b. SimpleDeform Taper (factor=0.5 along Z) & Bend (90 deg around Z and X) on subdivided cube
for mode, ax, val, key in [
    ("TAPER", "Z", 0.5, "simple_deform_taper_z"),
    ("BEND", "Z", math.radians(90.0), "simple_deform_bend_z"),
    ("BEND", "X", math.radians(90.0), "simple_deform_bend_x"),
]:
    msd, osd, bmsd = make_cube(key)
    bmsd.to_mesh(msd); bmsd.free()
    sub = osd.modifiers.new(name="Sub", type="SUBSURF")
    sub.levels = 2; sub.render_levels = 2; sub.subdivision_type = "SIMPLE"
    sd = osd.modifiers.new(name="Deform", type="SIMPLE_DEFORM")
    sd.deform_method = mode; sd.deform_axis = ax
    if mode == "BEND":
        sd.angle = val
    else:
        sd.factor = val
    result[key] = apply_and_dump(osd)

# 24c. Smooth (factor=0.5, iterations=3) on cube
msm, osm, bmsm = make_cube("SmoothCube3")
bmsm.to_mesh(msm); bmsm.free()
ms3 = osm.modifiers.new(name="Sm3", type="SMOOTH")
ms3.factor = 0.5; ms3.iterations = 3
result["smooth_3"] = apply_and_dump(osm)

# 24d. EdgeSplit (split_angle=30 deg) on 12x6 UV sphere
bpy.ops.object.select_all(action="DESELECT")
bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=6, radius=1.0)
oes = bpy.context.active_object
es_mod = oes.modifiers.new(name="EdgeSplit", type="EDGE_SPLIT")
es_mod.split_angle = math.radians(30.0)
result["edgesplit_sphere"] = apply_and_dump(oes)

# 24e. Screw (angle=360 deg, steps=8, screw_offset=1.0) on slanted segment (1,0,0)->(2,0,1)
msc = bpy.data.meshes.new("ScrewSeg"); osc = bpy.data.objects.new("ScrewSeg", msc)
bpy.context.collection.objects.link(osc); bpy.context.view_layer.objects.active = osc
bmsc = bmesh.new()
sv0 = bmsc.verts.new((1.0, 0.0, 0.0)); sv1 = bmsc.verts.new((2.0, 0.0, 1.0))
bmsc.edges.new([sv0, sv1])
bmsc.to_mesh(msc); bmsc.free()
sc_mod = osc.modifiers.new(name="Screw", type="SCREW")
sc_mod.angle = math.radians(360.0); sc_mod.steps = 8; sc_mod.screw_offset = 1.0
result["screw_helix"] = apply_and_dump(osc)

# 24f. Decimate Collapse (ratio=0.5) on 16x8 UV sphere
bpy.ops.object.select_all(action="DESELECT")
bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=8, radius=1.0)
odec = bpy.context.active_object
dec_mod = odec.modifiers.new(name="Dec", type="DECIMATE")
dec_mod.decimate_type = "COLLAPSE"; dec_mod.ratio = 0.5
result["decimate_sphere_05"] = apply_and_dump(odec)

# 24g. Array FIT_LENGTH (5.5 with relative_offset=(1,0,0) on 2x2x2 cube)
mar, oar, bmar = make_cube("ArrayFit")
bmar.to_mesh(mar); bmar.free()
ar_mod = oar.modifiers.new(name="ArrFit", type="ARRAY")
ar_mod.fit_type = "FIT_LENGTH"; ar_mod.fit_length = 5.5
ar_mod.use_relative_offset = True; ar_mod.relative_offset_displace = (1.0, 0.0, 0.0)
result["array_fit_length"] = apply_and_dump(oar)

# 24h. Stacked Subsurf(L1, limit_surface) + Solidify(thickness=0.1, offset=-1.0) on cube
mstk, ostk, bmstk = make_cube("SubSol")
bmstk.to_mesh(mstk); bmstk.free()
s_mod = ostk.modifiers.new(name="Sub", type="SUBSURF")
s_mod.levels = 1; s_mod.render_levels = 1; s_mod.use_limit_surface = True
sol_mod = ostk.modifiers.new(name="Sol", type="SOLIDIFY")
sol_mod.thickness = 0.1; sol_mod.offset = -1.0; sol_mod.use_even_offset = True
result["subsurf_solidify_stack"] = apply_and_dump(ostk)

# 24i. GeoNodes ExtrudeMesh (FACES, individual=True, offset_scale=0.5 along normal) on cube
mgn, ogn, bmgn = make_cube("GnExtrudeInd")
bmgn.to_mesh(mgn); bmgn.free()
gn_e = ogn.modifiers.new(name="GN_Ext", type="NODES")
ng_e = bpy.data.node_groups.new("ExtIndTree", "GeometryNodeTree")
ng_e.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
ng_e.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
ni_e = ng_e.nodes.new("NodeGroupInput")
ne_e = ng_e.nodes.new("GeometryNodeExtrudeMesh")
no_e = ng_e.nodes.new("NodeGroupOutput")
ne_e.mode = "FACES"
ne_e.inputs["Offset Scale"].default_value = 0.5
ne_e.inputs["Individual"].default_value = True
ng_e.links.new(ni_e.outputs[0], ne_e.inputs["Mesh"])
ng_e.links.new(ne_e.outputs["Mesh"], no_e.inputs[0])
gn_e.node_group = ng_e
result["geonode_extrude_individual"] = apply_and_dump(ogn)

# --- 25. Audit Round 2: Bevel profiles & clamp, Mirror Cross, Cylinder Boolean Diff, Concave Tri, Remesh Voxel, GeoNode Pipeline ---
for prof, clamp, w, k in [
    (0.25, False, 0.2, "bevel_prof_025"),
    (0.75, False, 0.2, "bevel_prof_075"),
    (0.5, True, 2.0, "bevel_clamp"),
]:
    mb, ob, bmb = make_cube(k)
    bmesh.ops.bevel(bmb, geom=list(bmb.edges), offset=w, segments=4, profile=prof, clamp_overlap=clamp, affect="EDGES")
    bmb.to_mesh(mb); bmb.free()
    result[k] = dump_mesh(mb)

# 25b. Mirror bisect crossing X=0
mm_m, om_o, bm_m = make_cube("MirrorCross", shift=(0.5, 0.0, 0.0))
bm_m.to_mesh(mm_m); bm_m.free()
mm_mod = om_o.modifiers.new(name="MirrorCross", type="MIRROR")
mm_mod.use_axis = (True, False, False); mm_mod.use_bisect_axis = (True, False, False)
result["mirror_cross"] = apply_and_dump(om_o)

# 25c. Cylinder Boolean Difference (16-seg r=0.6 at x=0.2)
bpy.ops.object.select_all(action="DESELECT")
m_bc, o_bc, bm_bc = make_cube("BoolCylCube")
bm_bc.to_mesh(m_bc); bm_bc.free()
bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.6, depth=3.0, location=(0.2, 0.0, 0.0))
o_cyl = bpy.context.active_object
bool_mod = o_bc.modifiers.new(name="BoolCyl", type="BOOLEAN")
bool_mod.operation = "DIFFERENCE"; bool_mod.solver = "EXACT"; bool_mod.object = o_cyl
result["bool_box_minus_cyl"] = apply_and_dump(o_bc)

# 25d. Remesh Voxel 0.5 on cube
mr_m, or_o, bmr = make_cube("RemeshV05")
bmr.to_mesh(mr_m); bmr.free()
rm_mod = or_o.modifiers.new(name="RemeshV05", type="REMESH")
rm_mod.mode = "VOXEL"; rm_mod.voxel_size = 0.5
result["remesh_v05"] = apply_and_dump(or_o)

# 25e. GeoNodes Pipeline: Cube -> Subdivide(1) -> Extrude(individual=True, scale=0.2) -> DualMesh
mgp, ogp, bmgp = make_cube("GnPipe")
bmgp.to_mesh(mgp); bmgp.free()
gn_p = ogp.modifiers.new(name="GN_Pipe", type="NODES")
ng_p = bpy.data.node_groups.new("PipeTree", "GeometryNodeTree")
ng_p.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
ng_p.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
ni_p = ng_p.nodes.new("NodeGroupInput")
ns_p = ng_p.nodes.new("GeometryNodeSubdivideMesh"); ns_p.inputs["Level"].default_value = 1
ne_p = ng_p.nodes.new("GeometryNodeExtrudeMesh"); ne_p.mode = "FACES"; ne_p.inputs["Offset Scale"].default_value = 0.2; ne_p.inputs["Individual"].default_value = True
nd_p = ng_p.nodes.new("GeometryNodeDualMesh")
no_p = ng_p.nodes.new("NodeGroupOutput")
ng_p.links.new(ni_p.outputs[0], ns_p.inputs["Mesh"])
ng_p.links.new(ns_p.outputs["Mesh"], ne_p.inputs["Mesh"])
ng_p.links.new(ne_p.outputs["Mesh"], nd_p.inputs["Mesh"])
ng_p.links.new(nd_p.outputs["Dual Mesh"], no_p.inputs[0])
gn_p.node_group = ng_p
result["gn_sub_ext_dual"] = apply_and_dump(ogp)

# --- 26. Audit Round 3 Differential Oracles ---
# 26a. Catmull-Clark limit surface L2 on 2x2x2 cube
msl_m, osl_o, bmsl = make_cube("SubsurfLimitL2")
bmsl.to_mesh(msl_m); bmsl.free()
msl_mod = osl_o.modifiers.new(name="SubsurfLimit", type="SUBSURF")
msl_mod.levels = 2; msl_mod.render_levels = 2; msl_mod.use_limit_surface = True
result["subsurf_limit_l2"] = apply_and_dump(osl_o)

# 26b. Simple Deform STRETCH on Z (subdivided 2x2x2 cube, factor=0.5)
msd_m, osd_o, bmsd = make_cube("StretchZ")
bmesh.ops.subdivide_edges(bmsd, edges=list(bmsd.edges), cuts=5, use_grid_fill=True)
bmsd.to_mesh(msd_m); bmsd.free()
sd_mod = osd_o.modifiers.new(name="StretchZ", type="SIMPLE_DEFORM")
sd_mod.deform_method = "STRETCH"; sd_mod.deform_axis = "Z"; sd_mod.factor = 0.5
result["deform_stretch_z"] = apply_and_dump(osd_o)

# 26c. Lattice 2x2x2 deform on subdivided cube (+0.6, +0.6, +0.6 on corner (+X,+Y,+Z))
mlt_m, olt_o, bmlt = make_cube("LatticeCube")
bmesh.ops.subdivide_edges(bmlt, edges=list(bmlt.edges), cuts=5, use_grid_fill=True)
bmlt.to_mesh(mlt_m); bmlt.free()
lat_data = bpy.data.lattices.new("Lat")
lat_data.points_u = 2; lat_data.points_v = 2; lat_data.points_w = 2
lat_data.interpolation_type_u = "KEY_LINEAR"
lat_data.interpolation_type_v = "KEY_LINEAR"
lat_data.interpolation_type_w = "KEY_LINEAR"
lat_obj = bpy.data.objects.new("LatObj", lat_data)
lat_obj.scale = (2.0, 2.0, 2.0)
bpy.context.collection.objects.link(lat_obj)
for pt in lat_data.points:
    if pt.co.x > 0.0 and pt.co.y > 0.0 and pt.co.z > 0.0:
        pt.co_deform = (pt.co.x + 0.3, pt.co.y + 0.3, pt.co.z + 0.3)
lt_mod = olt_o.modifiers.new(name="Lat", type="LATTICE")
lt_mod.object = lat_obj
result["lattice_corner"] = apply_and_dump(olt_o)

# 26d. Skin modifier on L-skeleton [(0,0,0), (0,0,1), (1,0,1)] radius=0.2
mskn_m = bpy.data.meshes.new("SkinL")
oskn_o = bpy.data.objects.new("SkinL", mskn_m)
bpy.context.collection.objects.link(oskn_o)
bpy.context.view_layer.objects.active = oskn_o
bmskn = bmesh.new()
sv0 = bmskn.verts.new((0.0, 0.0, 0.0))
sv1 = bmskn.verts.new((0.0, 0.0, 1.0))
sv2 = bmskn.verts.new((1.0, 0.0, 1.0))
bmskn.edges.new([sv0, sv1])
bmskn.edges.new([sv1, sv2])
bmskn.to_mesh(mskn_m); bmskn.free()
oskn_o.modifiers.new(name="Skin", type="SKIN")
mskn_m.skin_vertices[0].data[0].use_root = True
for d in mskn_m.skin_vertices[0].data:
    d.radius = (0.2, 0.2)
result["skin_l_elbow"] = apply_and_dump(oskn_o)

# 26e. GeoNodes Bezier CurveToMesh with CurveCircle profile (filled caps)
mcb, ocb, bmcb = make_cube("CurvePipe")
bmcb.to_mesh(mcb); bmcb.free()
gn_cb = ocb.modifiers.new(name="GN_Pipe", type="NODES")
ng_cb = bpy.data.node_groups.new("CurvePipeTree", "GeometryNodeTree")
ng_cb.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
nc_bez = ng_cb.nodes.new("GeometryNodeCurvePrimitiveBezierSegment")
nc_bez.mode = "POSITION"
nc_bez.inputs["Resolution"].default_value = 12
nc_bez.inputs["Start"].default_value = (0.0, 0.0, 0.0)
nc_bez.inputs["Start Handle"].default_value = (0.5, 1.0, 0.0)
nc_bez.inputs["End Handle"].default_value = (1.5, -1.0, 0.0)
nc_bez.inputs["End"].default_value = (2.0, 0.0, 0.0)
nc_prof = ng_cb.nodes.new("GeometryNodeCurvePrimitiveCircle")
nc_prof.inputs["Resolution"].default_value = 8
nc_prof.inputs["Radius"].default_value = 0.1
nc_c2m = ng_cb.nodes.new("GeometryNodeCurveToMesh")
nc_c2m.inputs["Fill Caps"].default_value = True
no_cb = ng_cb.nodes.new("NodeGroupOutput")
ng_cb.links.new(nc_bez.outputs["Curve"], nc_c2m.inputs["Curve"])
ng_cb.links.new(nc_prof.outputs["Curve"], nc_c2m.inputs["Profile Curve"])
ng_cb.links.new(nc_c2m.outputs["Mesh"], no_cb.inputs[0])
gn_cb.node_group = ng_cb
result["gn_bezier_pipe"] = apply_and_dump(ocb)

# 26f. UV Pack Islands on cube after smart_project
bpy.ops.object.select_all(action="DESELECT")
mc_p, oc_p, bmc_p = make_cube("UvPackCube")
bmc_p.to_mesh(mc_p); bmc_p.free()
mc_p.uv_layers.new(name="UVMap")
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.smart_project(angle_limit=math.radians(66.0), island_margin=0.02)
bpy.ops.uv.pack_islands(margin=0.02)
bpy.ops.object.mode_set(mode="OBJECT")
result["uv_pack_cube"] = dump_uvs(mc_p)

# 26g. Cast sphere (factor=0.5, radius=1.5) on subdivided cube
mcst_m, ocst_o, bmcst = make_cube("CastCube")
bmesh.ops.subdivide_edges(bmcst, edges=list(bmcst.edges), cuts=3, use_grid_fill=True)
bmcst.to_mesh(mcst_m); bmcst.free()
cst_mod = ocst_o.modifiers.new(name="Cast", type="CAST")
cst_mod.cast_type = "SPHERE"; cst_mod.factor = 0.5; cst_mod.radius = 1.5; cst_mod.use_radius_as_size = True
result["cast_sphere_05"] = apply_and_dump(ocst_o)

# 26h. Screw 360 around Z on profile loop (r=1..2, z=0..1, 12 steps)
mscr_m = bpy.data.meshes.new("ScrewRing")
oscr_o = bpy.data.objects.new("ScrewRing", mscr_m)
bpy.context.collection.objects.link(oscr_o)
bpy.context.view_layer.objects.active = oscr_o
bmscr = bmesh.new()
p0 = bmscr.verts.new((1.0, 0.0, 0.0))
p1 = bmscr.verts.new((2.0, 0.0, 0.0))
p2 = bmscr.verts.new((2.0, 0.0, 1.0))
p3 = bmscr.verts.new((1.0, 0.0, 1.0))
for a, b in [(p0, p1), (p1, p2), (p2, p3), (p3, p0)]:
    bmscr.edges.new([a, b])
bmscr.to_mesh(mscr_m); bmscr.free()
scr_mod = oscr_o.modifiers.new(name="Screw", type="SCREW")
scr_mod.axis = "Z"; scr_mod.angle = math.tau; scr_mod.steps = 12; scr_mod.render_steps = 12; scr_mod.use_merge_vertices = True
result["screw_360"] = apply_and_dump(oscr_o)

# --- 27. Slice E: Remesh (BLOCKS / SMOOTH / SHARP) & WeightedNormal ---
for r_mode, key in [("BLOCKS", "remesh_blocks_d3"), ("SMOOTH", "remesh_smooth_d3"), ("SHARP", "remesh_sharp_d3")]:
    mrm, orm, bmrm = make_cube(key)
    bmrm.to_mesh(mrm); bmrm.free()
    rm_mod = orm.modifiers.new(name="Remesh", type="REMESH")
    rm_mod.mode = r_mode
    rm_mod.octree_depth = 3
    result[key] = apply_and_dump(orm)

# WeightedNormal after Bevel (face_area_with_angle, keep_sharp=True)
mwn, own, bmwn = make_cube("WeightedNormalCube")
bmwn.to_mesh(mwn); bmwn.free()
bev_wn = own.modifiers.new(name="Bevel", type="BEVEL")
bev_wn.width = 0.2; bev_wn.segments = 1
wn_mod = own.modifiers.new(name="WeightedNormal", type="WEIGHTED_NORMAL")
wn_mod.mode = "FACE_AREA_WITH_ANGLE"
wn_mod.weight = 50
wn_mod.keep_sharp = True
dg_wn = bpy.context.evaluated_depsgraph_get()
ev_wn = own.evaluated_get(dg_wn)
em_wn = ev_wn.to_mesh()
corner_normals_wn = [[float(cn.vector.x), float(cn.vector.y), float(cn.vector.z)] for cn in em_wn.corner_normals]
result["weighted_normal_cube"] = {
    "verts": [[float(v.co.x), float(v.co.y), float(v.co.z)] for v in em_wn.vertices],
    "faces": [list(p.vertices) for p in em_wn.polygons],
    "corner_normals": corner_normals_wn,
}
ev_wn.to_mesh_clear()

# --- 28. Slice D: Displace along normal (Inflate oracle) & Smooth ---
minf, oinf, bminf = make_cube("SculptInflateCube")
bmesh.ops.subdivide_edges(bminf, edges=list(bminf.edges), cuts=3, use_grid_fill=True)
bminf.to_mesh(minf); bminf.free()
d_mod = oinf.modifiers.new(name="Displace", type="DISPLACE")
d_mod.direction = "NORMAL"; d_mod.mid_level = 0.0; d_mod.strength = 0.15
result["sculpt_inflate_015"] = apply_and_dump(oinf)

# --- 29. Slice F GeoNodes F34-F39 ---
def eval_gn_mesh_and_edges(name, build_fn):
    m, o, bm = make_cube(name)
    bm.to_mesh(m); bm.free()
    gn = o.modifiers.new(name="GN", type="NODES")
    ng = bpy.data.node_groups.new(name + "_Tree", "GeometryNodeTree")
    ng.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
    no = ng.nodes.new("NodeGroupOutput")
    out_sock = build_fn(ng)
    ng.links.new(out_sock, no.inputs[0])
    gn.node_group = ng
    dg = bpy.context.evaluated_depsgraph_get()
    ev = o.evaluated_get(dg)
    em = ev.to_mesh()
    data = {
        "verts": [[float(v.co.x), float(v.co.y), float(v.co.z)] for v in em.vertices],
        "edges": [[int(e.vertices[0]), int(e.vertices[1])] for e in em.edges],
        "faces": [list(p.vertices) for p in em.polygons],
    }
    ev.to_mesh_clear()
    return data

def build_circle_none(ng):
    n = ng.nodes.new("GeometryNodeMeshCircle")
    n.fill_type = "NONE"
    n.inputs["Vertices"].default_value = 12
    n.inputs["Radius"].default_value = 1.5
    return n.outputs["Mesh"]

def build_mesh_line(ng):
    n = ng.nodes.new("GeometryNodeMeshLine")
    n.mode = "OFFSET"
    n.inputs["Count"].default_value = 8
    n.inputs["Start Location"].default_value = (0.0, 0.0, 0.0)
    n.inputs["Offset"].default_value = (0.25, 0.5, 0.0)
    return n.outputs["Mesh"]

def build_mesh_cube_sub3(ng):
    n = ng.nodes.new("GeometryNodeMeshCube")
    n.inputs["Size"].default_value = (2.0, 3.0, 4.0)
    n.inputs["Vertices X"].default_value = 3
    n.inputs["Vertices Y"].default_value = 3
    n.inputs["Vertices Z"].default_value = 3
    return n.outputs["Mesh"]

def build_curve_circle_fill(ng):
    c = ng.nodes.new("GeometryNodeCurvePrimitiveCircle")
    c.inputs["Resolution"].default_value = 16
    c.inputs["Radius"].default_value = 1.0
    f = ng.nodes.new("GeometryNodeFillCurve")
    f.inputs["Mode"].default_value = "N-gons"
    ng.links.new(c.outputs["Curve"], f.inputs["Curve"])
    return f.outputs["Mesh"]

def build_fill_curve_annulus(ng):
    co = ng.nodes.new("GeometryNodeCurvePrimitiveCircle")
    co.inputs["Resolution"].default_value = 32
    co.inputs["Radius"].default_value = 2.0
    ci = ng.nodes.new("GeometryNodeCurvePrimitiveCircle")
    ci.inputs["Resolution"].default_value = 24
    ci.inputs["Radius"].default_value = 1.0
    jg = ng.nodes.new("GeometryNodeJoinGeometry")
    ng.links.new(co.outputs["Curve"], jg.inputs["Geometry"])
    ng.links.new(ci.outputs["Curve"], jg.inputs["Geometry"])
    fc = ng.nodes.new("GeometryNodeFillCurve")
    fc.inputs["Mode"].default_value = "N-gons"
    ng.links.new(jg.outputs["Geometry"], fc.inputs["Curve"])
    return fc.outputs["Mesh"]

def build_string_to_curves_fill(ng):
    st = ng.nodes.new("GeometryNodeStringToCurves")
    st.inputs["String"].default_value = "AO"
    st.inputs["Size"].default_value = 1.0
    ri = ng.nodes.new("GeometryNodeRealizeInstances")
    ng.links.new(st.outputs["Curve Instances"], ri.inputs["Geometry"])
    fc = ng.nodes.new("GeometryNodeFillCurve")
    ng.links.new(ri.outputs["Geometry"], fc.inputs["Curve"])
    return fc.outputs["Mesh"]

result["gn_mesh_circle_none"] = eval_gn_mesh_and_edges("GNMeshCircleNone", build_circle_none)
result["gn_mesh_line"] = eval_gn_mesh_and_edges("GNMeshLine", build_mesh_line)
result["gn_mesh_cube_sub3"] = eval_gn_mesh_and_edges("GNMeshCubeSub3", build_mesh_cube_sub3)
result["gn_curve_circle_fill"] = eval_gn_mesh_and_edges("GNCurveCircleFill", build_curve_circle_fill)
result["gn_fill_curve_annulus"] = eval_gn_mesh_and_edges("GNFillAnnulus", build_fill_curve_annulus)
result["gn_string_to_curves_fill"] = eval_gn_mesh_and_edges("GNStringFill", build_string_to_curves_fill)

# --- 30. Slice F IO: Live Blender 5.3.1 exports across all 7 interchange formats ---
IO_DIR = os.path.join(os.path.dirname(OUT), "blender_io_golden")
os.makedirs(IO_DIR, exist_ok=True)
bpy.ops.object.select_all(action="DESELECT")
mio, oio, bmio = make_cube("GoldenIOBox", size=2.0)
bmio.to_mesh(mio); bmio.free()
uv_layer = mio.uv_layers.new(name="UVMap")
ca = mio.color_attributes.new(name="Col", type="FLOAT_COLOR", domain="CORNER")
for p in mio.polygons:
    for li in p.loop_indices:
        ca.data[li].color = (0.2, 0.6, 0.9, 1.0)
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.cube_project(cube_size=1.0)
bpy.ops.object.mode_set(mode="OBJECT")
oio.select_set(True)
bpy.context.view_layer.objects.active = oio
result["io_golden_ref"] = dump_mesh(mio)

bpy.ops.wm.obj_export(filepath=os.path.join(IO_DIR, "golden_mesh.obj"), export_selected_objects=True, export_uv=True, export_normals=True, export_colors=True, export_materials=True)
bpy.ops.export_scene.gltf(filepath=os.path.join(IO_DIR, "golden_mesh.glb"), use_selection=True, export_attributes=True, export_yup=True)
bpy.ops.export_scene.fbx(filepath=os.path.join(IO_DIR, "golden_mesh.fbx"), use_selection=True, colors_type="SRGB")
bpy.ops.wm.usd_export(filepath=os.path.join(IO_DIR, "golden_mesh.usda"), selected_objects_only=True, export_uvmaps=True, export_mesh_colors=True, export_normals=True)
bpy.ops.wm.usd_export(filepath=os.path.join(IO_DIR, "golden_mesh.usdc"), selected_objects_only=True, export_uvmaps=True, export_mesh_colors=True, export_normals=True)
bpy.ops.wm.alembic_export(filepath=os.path.join(IO_DIR, "golden_mesh.abc"), selected=True, uvs=True, normals=True, vcolors=True)
bpy.ops.wm.ply_export(filepath=os.path.join(IO_DIR, "golden_mesh.ply"), export_selected_objects=True, export_uv=True, export_normals=True, export_colors="SRGB", ascii_format=True)
bpy.ops.wm.stl_export(filepath=os.path.join(IO_DIR, "golden_mesh.stl"), export_selected_objects=True, ascii_format=False)
result["io_golden_dir"] = IO_DIR

with open(OUT, "w", encoding="utf-8") as f:
    json.dump(result, f)

print("GOLDEN_WRITTEN", OUT, "sections=", len(result) - 1, "blender=", bpy.app.version_string)
