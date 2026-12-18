"""Generate 1:1 Blender 5.3.1 shading golden reference JSON via headless Cycles bake."""
import json
import os
import sys
import bpy

OUT = os.environ.get("AETHERIA_BLENDER_SHADING_GOLDEN_JSON", "blender_shading_golden.json")
RES = 64

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = 16
scene.cycles.use_denoising = False
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
# Ensure world is black so indirect/diffuse color passes only measure surface/light
world = bpy.data.worlds.new("World")
scene.world = world
world.use_nodes = True
bg = world.node_tree.nodes.get("Background")
if bg:
    bg.inputs["Color"].default_value = (0.0, 0.0, 0.0, 1.0)
    bg.inputs["Strength"].default_value = 0.0


def make_unit_quad(name="Quad"):
    mesh = bpy.data.meshes.new(name)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    mesh.from_pydata([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    for loop_idx, uv in enumerate([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]):
        uv_layer.data[loop_idx].uv = uv
    mesh.update()
    return obj


def bake_graph(name, build_fn, bake_type="DIFFUSE", pass_filter={"COLOR"}, setup_scene_fn=None):
    bpy.ops.object.select_all(action="DESELECT")
    obj = make_unit_quad(name) if setup_scene_fn is None else setup_scene_fn()
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)

    mat = bpy.data.materials.new(name=f"Mat_{name}")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    out_node = nt.nodes.new("ShaderNodeOutputMaterial")
    pr = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(pr.outputs["BSDF"], out_node.inputs["Surface"])

    build_fn(nt, pr)

    img = bpy.data.images.new(f"Bake_{name}", width=RES, height=RES, alpha=False, float_buffer=True)
    img.colorspace_settings.name = "Non-Color" if bake_type == "NORMAL" else "Linear Rec.709"
    tex_node = nt.nodes.new("ShaderNodeTexImage")
    tex_node.image = img
    nt.nodes.active = tex_node
    obj.data.materials.append(mat)

    scene.render.bake.use_pass_direct = "DIRECT" in pass_filter
    scene.render.bake.use_pass_indirect = "INDIRECT" in pass_filter
    scene.render.bake.use_pass_color = "COLOR" in pass_filter
    scene.render.bake.margin = 0
    bpy.ops.object.bake(type=bake_type)

    px = list(img.pixels)  # RGBA float, row-major bottom-to-top
    rgba = [[round(px[i], 6), round(px[i + 1], 6), round(px[i + 2], 6), round(px[i + 3], 6)] for i in range(0, len(px), 4)]
    bpy.data.objects.remove(obj, do_unlink=True)
    return {"width": RES, "height": RES, "rgba_linear": rgba}


def uv_node(nt):
    tc = nt.nodes.new("ShaderNodeTexCoord")
    return tc.outputs["UV"]


result = {}

# 1. Checker
def b_checker(nt, pr):
    ck = nt.nodes.new("ShaderNodeTexChecker")
    ck.inputs["Scale"].default_value = 4.0
    ck.inputs["Color1"].default_value = (0.8, 0.2, 0.1, 1.0)
    ck.inputs["Color2"].default_value = (0.1, 0.3, 0.9, 1.0)
    nt.links.new(uv_node(nt), ck.inputs["Vector"])
    nt.links.new(ck.outputs["Color"], pr.inputs["Base Color"])

result["checker_base_color"] = bake_graph("checker", b_checker)

# 2. Wave Bands
def b_wave(nt, pr):
    wv = nt.nodes.new("ShaderNodeTexWave")
    wv.wave_type = "BANDS"
    wv.bands_direction = "X"
    wv.wave_profile = "SIN"
    wv.inputs["Scale"].default_value = 4.0
    wv.inputs["Distortion"].default_value = 0.0
    wv.inputs["Detail"].default_value = 0.0
    nt.links.new(uv_node(nt), wv.inputs["Vector"])
    nt.links.new(wv.outputs["Fac"], pr.inputs["Base Color"])

result["wave_bands_color"] = bake_graph("wave", b_wave)

# 3. Brick
def b_brick(nt, pr):
    br = nt.nodes.new("ShaderNodeTexBrick")
    br.offset = 0.5
    br.offset_frequency = 2
    br.squash = 1.0
    br.inputs["Scale"].default_value = 4.0
    br.inputs["Mortar Size"].default_value = 0.02
    br.inputs["Mortar Smooth"].default_value = 0.0
    br.inputs["Bias"].default_value = 0.0
    br.inputs["Brick Width"].default_value = 0.5
    br.inputs["Row Height"].default_value = 0.25
    br.inputs["Color1"].default_value = (0.7, 0.2, 0.1, 1.0)
    br.inputs["Color2"].default_value = (0.5, 0.3, 0.1, 1.0)
    br.inputs["Mortar"].default_value = (0.05, 0.05, 0.05, 1.0)
    nt.links.new(uv_node(nt), br.inputs["Vector"])
    nt.links.new(br.outputs["Color"], pr.inputs["Base Color"])

result["brick_mortar_color"] = bake_graph("brick", b_brick)

# 4. ColorRamp + HSV
def b_ramp_hsv(nt, pr):
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(uv_node(nt), sep.inputs["Vector"])
    cr = nt.nodes.new("ShaderNodeValToRGB")
    cr.color_ramp.elements[0].position = 0.0
    cr.color_ramp.elements[0].color = (1.0, 0.0, 0.0, 1.0)
    cr.color_ramp.elements[1].position = 1.0
    cr.color_ramp.elements[1].color = (0.0, 0.0, 1.0, 1.0)
    nt.links.new(sep.outputs["X"], cr.inputs["Fac"])
    hsv = nt.nodes.new("ShaderNodeHueSaturation")
    hsv.inputs["Hue"].default_value = 0.5
    hsv.inputs["Saturation"].default_value = 1.0
    hsv.inputs["Value"].default_value = 1.0
    nt.links.new(cr.outputs["Color"], hsv.inputs["Color"])
    nt.links.new(hsv.outputs["Color"], pr.inputs["Base Color"])

result["colorramp_hsv_mix"] = bake_graph("ramp_hsv", b_ramp_hsv)

# 5. Bump + Wave -> Tangent Normal
def b_bump(nt, pr):
    wv = nt.nodes.new("ShaderNodeTexWave")
    wv.wave_type = "BANDS"
    wv.bands_direction = "X"
    wv.wave_profile = "SIN"
    wv.inputs["Scale"].default_value = 2.0
    wv.inputs["Distortion"].default_value = 0.0
    wv.inputs["Detail"].default_value = 0.0
    nt.links.new(uv_node(nt), wv.inputs["Vector"])
    bmp = nt.nodes.new("ShaderNodeBump")
    bmp.inputs["Strength"].default_value = 0.5
    bmp.inputs["Distance"].default_value = 0.1
    nt.links.new(wv.outputs["Fac"], bmp.inputs["Height"])
    nt.links.new(bmp.outputs["Normal"], pr.inputs["Normal"])

result["bump_wave_normal"] = bake_graph("bump", b_bump, bake_type="NORMAL", pass_filter=set())

# 6. ImageTexture 2x2
def b_image(nt, pr):
    src = bpy.data.images.new("Src2x2", width=2, height=2, alpha=True, float_buffer=True)
    src.colorspace_settings.name = "Linear Rec.709"
    src.pixels = [
        0.9, 0.1, 0.1, 1.0,
        0.1, 0.9, 0.1, 1.0,
        0.1, 0.1, 0.9, 1.0,
        0.9, 0.9, 0.1, 1.0,
    ]
    tx = nt.nodes.new("ShaderNodeTexImage")
    tx.image = src
    tx.interpolation = "Linear"
    tx.extension = "REPEAT"
    nt.links.new(uv_node(nt), tx.inputs["Vector"])
    nt.links.new(tx.outputs["Color"], pr.inputs["Base Color"])

result["image_texture_sample"] = bake_graph("img", b_image)

# 7. Principled Emission HDR
def b_emit(nt, pr):
    pr.inputs["Emission Color"].default_value = (0.2, 0.6, 0.9, 1.0)
    pr.inputs["Emission Strength"].default_value = 1.0

result["principled_emit_hdr"] = bake_graph("emit", b_emit, bake_type="EMIT", pass_filter=set())

# 8. Indirect Color Bleeding (L-corner: white floor + red emissive wall)
def setup_l_corner():
    mesh = bpy.data.meshes.new("LCorner")
    obj = bpy.data.objects.new("LCorner", mesh)
    bpy.context.collection.objects.link(obj)
    verts = [
        (0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0), (0.0, 1.0, 1.0),
    ]
    faces = [(0, 1, 2, 3), (0, 3, 5, 4)]
    mesh.from_pydata(verts, [], faces)
    uv_layer = mesh.uv_layers.new(name="UVMap")
    uvs = [
        (0.0, 0.0), (0.45, 0.0), (0.45, 1.0), (0.0, 1.0),
        (0.55, 0.0), (1.0, 0.0), (1.0, 1.0), (0.55, 1.0),
    ]
    for i, uv in enumerate(uvs):
        uv_layer.data[i].uv = uv
    mesh.update()
    return obj

def b_indirect(nt, pr):
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(uv_node(nt), sep.inputs["Vector"])
    gt = nt.nodes.new("ShaderNodeMath")
    gt.operation = "GREATER_THAN"
    gt.inputs[1].default_value = 0.5
    nt.links.new(sep.outputs["X"], gt.inputs[0])
    mix_alb = nt.nodes.new("ShaderNodeMix")
    mix_alb.data_type = "RGBA"
    mix_alb.inputs[6].default_value = (0.9, 0.9, 0.9, 1.0)
    mix_alb.inputs[7].default_value = (1.0, 0.05, 0.05, 1.0)
    nt.links.new(gt.outputs["Value"], mix_alb.inputs[0])
    mix_em = nt.nodes.new("ShaderNodeMix")
    mix_em.data_type = "RGBA"
    mix_em.inputs[6].default_value = (0.0, 0.0, 0.0, 1.0)
    mix_em.inputs[7].default_value = (1.0, 0.0, 0.0, 1.0)
    nt.links.new(gt.outputs["Value"], mix_em.inputs[0])
    nt.links.new(mix_alb.outputs[2], pr.inputs["Base Color"])
    nt.links.new(mix_em.outputs[2], pr.inputs["Emission Color"])
    pr.inputs["Emission Strength"].default_value = 1.0

result["indirect_color_bleeding"] = bake_graph(
    "indirect", b_indirect, bake_type="DIFFUSE", pass_filter={"INDIRECT", "COLOR"}, setup_scene_fn=setup_l_corner
)

with open(OUT, "w", encoding="utf-8") as f:
    json.dump(result, f)
print(f"Wrote {len(result)} shading golden entries to {OUT}")
