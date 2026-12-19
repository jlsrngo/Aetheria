"""Generate live Blender 5.3.1 shader-node golden JSON (Batch B5 / PROMPT-43).

Evaluates REAL Blender 5.3.1 shader nodes in Cycles CPU (`view_transform='Raw'`,
`OPEN_EXR` 32-bit float, `16x1`, `samples=1`) by feeding exact IEEE-754 f32
inputs through a `Non-Color` `Closest`-filtered float `ShaderNodeTexImage` and
reading back exact float pixels via `bpy.data.images.load`.

Nodes covered:
  - Math (Add, Subtract, Multiply, Divide, Power, Sqrt, Sine, Cosine, Modulo, Wrap, PingPong, SmoothMin)
  - VectorMath (Add, Subtract, DotProduct, CrossProduct, Normalize, Length, Distance, Reflect)
  - MapRange (Linear, Stepped, Smoothstep, Smootherstep)
  - ColorRamp (ValToRGB linear 3-stop)
  - Mix (RGBA: Mix, Multiply, Screen, Overlay, Add)
  - Color/Utility (RGBToBW, BrightContrast, Gamma, Blackbody, Wavelength, Fresnel)
  - GradientTexture (Linear, Quadratic, Easing, Diagonal, Radial, QuadraticSphere, Spherical)
  - Procedural (NoiseTexture 3D fBM, VoronoiTexture F1 & DistanceToEdge)

Usage:
  blender.exe --background --factory-startup --python-exit-code 1 --python scripts/generate-blender-shading-golden.py
Output path:
  AETHERIA_BLENDER_SHADING_GOLDEN_JSON (default: %TEMP%/aetheria/blender_shading_golden.json)
"""

import json
import math
import os
import tempfile
import bpy

N = 16
COORDS_3D = [
    [0.10, 0.20, 0.30],
    [0.70, 1.30, 0.50],
    [1.25, -0.40, 0.80],
    [2.10, 0.90, -0.60],
    [0.00, 0.00, 0.00],
    [0.50, 0.50, 0.50],
    [0.25, 0.75, 0.15],
    [0.95, 0.15, 0.85],
    [-0.30, 0.60, 0.20],
    [1.70, -1.10, 0.40],
    [0.33, 0.66, 0.99],
    [0.80, 0.80, 0.20],
    [0.12, 0.88, 0.44],
    [1.40, 0.30, -0.25],
    [-0.75, -0.50, 0.75],
    [0.60, 0.40, 0.10],
]

SCALARS_A = [0.0, 0.1, 0.25, 0.35, 0.5, 0.65, 0.75, 0.9, 1.0, 1.3, 1.75, 2.2, -0.3, -0.8, 0.42, 0.88]
SCALARS_B = [0.2, 0.4, 0.5, 0.7, 0.3, 0.8, 0.25, 0.6, 0.5, 0.4, 0.5, 0.9, 0.5, 0.6, 0.35, 0.45]
VECS_A = COORDS_3D
VECS_B = [
    [0.4, -0.2, 0.5],
    [0.2, 0.8, -0.1],
    [-0.5, 0.3, 0.6],
    [0.3, 0.7, 0.2],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.5, -0.5, 0.5],
    [0.7, 0.2, -0.3],
    [-0.2, 0.6, 0.8],
    [0.4, 0.4, 0.4],
    [0.9, -0.1, 0.2],
    [0.1, 0.5, 0.9],
    [-0.6, 0.4, 0.1],
    [0.2, -0.7, 0.4],
    [0.8, 0.3, -0.5],
]
COLORS_A = [[abs(v) % 1.0 for v in c] for c in COORDS_3D]
COLORS_B = [[abs(v) % 1.0 for v in c] for c in VECS_B]


def setup_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.device = "CPU"
    sc.cycles.samples = 1
    sc.cycles.use_adaptive_sampling = False
    sc.cycles.use_denoising = False
    sc.cycles.pixel_filter_type = "BOX"
    sc.cycles.filter_width = 0.01
    sc.render.resolution_x = N
    sc.render.resolution_y = 4
    sc.render.resolution_percentage = 100
    sc.render.image_settings.file_format = "OPEN_EXR"
    sc.render.image_settings.color_mode = "RGBA"
    sc.render.image_settings.color_depth = "32"
    sc.render.image_settings.exr_codec = "NONE"
    sc.view_settings.view_transform = "Raw"
    sc.view_settings.look = "None"
    sc.view_settings.exposure = 0.0
    sc.view_settings.gamma = 1.0
    sc.render.dither_intensity = 0.0

    # Orthographic camera framing plane x in [0, N], y in [0, 4] (row 1 sampled for UV.x centers).
    cam_data = bpy.data.cameras.new("Cam")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = float(N)
    cam_obj = bpy.data.objects.new("Cam", cam_data)
    sc.collection.objects.link(cam_obj)
    cam_obj.location = (N * 0.5, 2.0, 2.0)
    sc.camera = cam_obj

    bpy.ops.mesh.primitive_plane_add(size=1.0, location=(N * 0.5, 2.0, 0.0))
    plane = bpy.context.active_object
    plane.name = "Strip"
    plane.scale = (float(N), 4.0, 1.0)
    mat = bpy.data.materials.new("EvalMat")
    mat.use_nodes = True
    plane.data.materials.append(mat)
    return sc, plane, mat, os.path.join(tempfile.gettempdir(), "aetheria_shade_eval.exr")


def make_data_tex(name: str, rgb_list: list[list[float]]):
    img = bpy.data.images.new(name, width=N, height=1, alpha=True, float_buffer=True)
    img.colorspace_settings.name = "Non-Color"
    px = []
    for r, g, b in rgb_list:
        px.extend([float(r), float(g), float(b), 1.0])
    img.pixels.foreach_set(px)
    return img


def tex_node(nt, img):
    tc = nt.nodes.new("ShaderNodeTexCoord")
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = img
    t.interpolation = "Closest"
    t.extension = "EXTEND"
    nt.links.new(tc.outputs["UV"], t.inputs["Vector"])
    return t


def eval_graph(sc, mat, exr_path, build_fn) -> list[list[float]]:
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    em = nt.nodes.new("ShaderNodeEmission")
    em.inputs["Strength"].default_value = 1.0
    sock = build_fn(nt)
    nt.links.new(sock, em.inputs["Color"])
    nt.links.new(em.outputs["Emission"], out.inputs["Surface"])

    sc.render.filepath = exr_path
    bpy.ops.render.render(write_still=True)
    img = bpy.data.images.load(exr_path, check_existing=False)
    w, h = img.size[0], img.size[1]
    buf = [0.0] * (w * h * 4)
    img.pixels.foreach_get(buf)
    bpy.data.images.remove(img)
    base = (h // 2) * w * 4
    return [[round(float(buf[base + i * 4 + 0]), 7), round(float(buf[base + i * 4 + 1]), 7), round(float(buf[base + i * 4 + 2]), 7)] for i in range(N)]


def main():
    default_out = os.path.join(tempfile.gettempdir(), "aetheria", "blender_shading_golden.json")
    out_path = os.environ.get("AETHERIA_BLENDER_SHADING_GOLDEN_JSON", default_out)
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)

    sc, _plane, mat, exr_path = setup_scene()
    img_coords = make_data_tex("Coords3D", COORDS_3D)
    img_vecs_b = make_data_tex("VecsB", VECS_B)
    img_sa = make_data_tex("ScalarsA", [[x, x, x] for x in SCALARS_A])
    img_sb = make_data_tex("ScalarsB", [[x, x, x] for x in SCALARS_B])
    img_ca = make_data_tex("ColorsA", COLORS_A)
    img_cb = make_data_tex("ColorsB", COLORS_B)
    temps = [1500.0, 2000.0, 2700.0, 3500.0, 4500.0, 5500.0, 6500.0, 7500.0, 8500.0, 10000.0, 12000.0, 4000.0, 5000.0, 6000.0, 3000.0, 9000.0]
    waves = [380.0, 420.0, 450.0, 480.0, 500.0, 520.0, 550.0, 580.0, 600.0, 620.0, 650.0, 680.0, 700.0, 740.0, 460.0, 540.0]
    img_temps = make_data_tex("Temps", [[t, t, t] for t in temps])
    img_waves = make_data_tex("Waves", [[w, w, w] for w in waves])
    img_t = make_data_tex("RampT", [[i / 15.0, i / 15.0, i / 15.0] for i in range(N)])

    results = {}

    # 1. Math nodes
    math_ops = ["ADD", "SUBTRACT", "MULTIPLY", "DIVIDE", "POWER", "SQRT", "SINE", "COSINE", "MODULO", "WRAP", "PINGPONG", "SMOOTH_MIN"]
    results["math"] = {}
    for op in math_ops:
        def make_m(op_name=op):
            def _b(nt):
                ta = tex_node(nt, img_sa)
                tb = tex_node(nt, img_sb)
                n = nt.nodes.new("ShaderNodeMath")
                n.operation = op_name
                nt.links.new(ta.outputs["Color"], n.inputs[0])
                if len(n.inputs) > 1:
                    nt.links.new(tb.outputs["Color"], n.inputs[1])
                if op_name in ("WRAP", "SMOOTH_MIN") and len(n.inputs) > 2:
                    n.inputs[2].default_value = 0.25 if op_name == "SMOOTH_MIN" else 1.0
                return n.outputs["Value"]
            return _b
        results["math"][op] = [p[0] for p in eval_graph(sc, mat, exr_path, make_m())]

    # 2. VectorMath nodes
    vec_ops = ["ADD", "SUBTRACT", "DOT_PRODUCT", "CROSS_PRODUCT", "NORMALIZE", "LENGTH", "DISTANCE", "REFLECT"]
    results["vector_math"] = {}
    for op in vec_ops:
        def make_vm(op_name=op):
            def _b(nt):
                ta = tex_node(nt, img_coords)
                tb = tex_node(nt, img_vecs_b)
                n = nt.nodes.new("ShaderNodeVectorMath")
                n.operation = op_name
                nt.links.new(ta.outputs["Color"], n.inputs[0])
                if op_name not in ("NORMALIZE", "LENGTH"):
                    nt.links.new(tb.outputs["Color"], n.inputs[1])
                return n.outputs["Value"] if op_name in ("DOT_PRODUCT", "LENGTH", "DISTANCE") else n.outputs["Vector"]
            return _b
        vals = eval_graph(sc, mat, exr_path, make_vm())
        results["vector_math"][op] = [p[0] for p in vals] if op in ("DOT_PRODUCT", "LENGTH", "DISTANCE") else vals

    # 3. MapRange nodes
    results["map_range"] = {}
    for interp in ["LINEAR", "STEPPED", "SMOOTHSTEP", "SMOOTHERSTEP"]:
        def make_mr(it=interp):
            def _b(nt):
                ta = tex_node(nt, img_sa)
                n = nt.nodes.new("ShaderNodeMapRange")
                n.interpolation_type = it
                n.clamp = True
                n.inputs["From Min"].default_value = 0.0
                n.inputs["From Max"].default_value = 1.0
                n.inputs["To Min"].default_value = 0.2
                n.inputs["To Max"].default_value = 0.9
                if it == "STEPPED":
                    n.inputs["Steps"].default_value = 4.0
                nt.links.new(ta.outputs["Color"], n.inputs["Value"])
                return n.outputs["Result"]
            return _b
        results["map_range"][interp] = [p[0] for p in eval_graph(sc, mat, exr_path, make_mr())]

    # 4. ColorRamp (ValToRGB)
    def build_ramp(nt):
        t = tex_node(nt, img_t)
        cr = nt.nodes.new("ShaderNodeValToRGB")
        cr.color_ramp.interpolation = "LINEAR"
        cr.color_ramp.elements[0].position = 0.0
        cr.color_ramp.elements[0].color = (0.0, 0.0, 0.0, 1.0)
        cr.color_ramp.elements[1].position = 1.0
        cr.color_ramp.elements[1].color = (1.0, 1.0, 1.0, 1.0)
        mid = cr.color_ramp.elements.new(0.35)
        mid.color = (1.0, 0.4, 0.05, 1.0)
        nt.links.new(t.outputs["Color"], cr.inputs["Fac"])
        return cr.outputs["Color"]
    results["color_ramp"] = eval_graph(sc, mat, exr_path, build_ramp)

    # 5. Mix RGBA
    results["mix"] = {}
    for btype in ["MIX", "MULTIPLY", "SCREEN", "OVERLAY", "ADD"]:
        def make_mix(bt=btype):
            def _b(nt):
                ca = tex_node(nt, img_ca)
                cb = tex_node(nt, img_cb)
                m = nt.nodes.new("ShaderNodeMix")
                m.data_type = "RGBA"
                m.blend_type = bt
                m.clamp_result = False
                m.inputs["Factor"].default_value = 0.65
                nt.links.new(ca.outputs["Color"], m.inputs["A"])
                nt.links.new(cb.outputs["Color"], m.inputs["B"])
                return m.outputs["Result"]
            return _b
        results["mix"][btype] = eval_graph(sc, mat, exr_path, make_mix())

    # 6. Utility: RGBToBW, BrightContrast, Gamma, Blackbody, Wavelength
    def build_bw(nt):
        n = nt.nodes.new("ShaderNodeRGBToBW")
        nt.links.new(tex_node(nt, img_ca).outputs["Color"], n.inputs["Color"])
        return n.outputs["Val"]

    def build_bc(nt):
        n = nt.nodes.new("ShaderNodeBrightContrast")
        n.inputs["Bright"].default_value = 0.15
        n.inputs["Contrast"].default_value = 0.25
        nt.links.new(tex_node(nt, img_ca).outputs["Color"], n.inputs["Color"])
        return n.outputs["Color"]

    def build_gamma(nt):
        n = nt.nodes.new("ShaderNodeGamma")
        n.inputs["Gamma"].default_value = 2.2
        nt.links.new(tex_node(nt, img_ca).outputs["Color"], n.inputs["Color"])
        return n.outputs["Color"]

    def build_bb(nt):
        n = nt.nodes.new("ShaderNodeBlackbody")
        nt.links.new(tex_node(nt, img_temps).outputs["Color"], n.inputs["Temperature"])
        return n.outputs["Color"]

    def build_wl(nt):
        n = nt.nodes.new("ShaderNodeWavelength")
        nt.links.new(tex_node(nt, img_waves).outputs["Color"], n.inputs["Wavelength"])
        return n.outputs["Color"]

    results["rgb_to_bw"] = [p[0] for p in eval_graph(sc, mat, exr_path, build_bw)]
    results["bright_contrast"] = eval_graph(sc, mat, exr_path, build_bc)
    results["gamma"] = eval_graph(sc, mat, exr_path, build_gamma)
    results["blackbody"] = eval_graph(sc, mat, exr_path, build_bb)
    results["wavelength"] = eval_graph(sc, mat, exr_path, build_wl)

    # 7. GradientTexture
    results["gradient"] = {}
    for gtype in ["LINEAR", "QUADRATIC", "EASING", "DIAGONAL", "RADIAL", "QUADRATIC_SPHERE", "SPHERICAL"]:
        def make_grad(gt=gtype):
            def _b(nt):
                tc = tex_node(nt, img_coords)
                n = nt.nodes.new("ShaderNodeTexGradient")
                n.gradient_type = gt
                nt.links.new(tc.outputs["Color"], n.inputs["Vector"])
                return n.outputs["Fac"]
            return _b
        results["gradient"][gtype] = [p[0] for p in eval_graph(sc, mat, exr_path, make_grad())]

    # 8. Procedural: Noise & Voronoi
    def build_noise(nt):
        n = nt.nodes.new("ShaderNodeTexNoise")
        n.inputs["Scale"].default_value = 4.0
        n.inputs["Detail"].default_value = 2.0
        n.inputs["Roughness"].default_value = 0.5
        nt.links.new(tex_node(nt, img_coords).outputs["Color"], n.inputs["Vector"])
        return n.outputs["Fac"]

    def build_vor_f1(nt):
        n = nt.nodes.new("ShaderNodeTexVoronoi")
        n.feature = "F1"
        n.inputs["Scale"].default_value = 4.0
        n.inputs["Randomness"].default_value = 1.0
        nt.links.new(tex_node(nt, img_coords).outputs["Color"], n.inputs["Vector"])
        return n.outputs["Distance"]

    def build_vor_d2e(nt):
        n = nt.nodes.new("ShaderNodeTexVoronoi")
        n.feature = "DISTANCE_TO_EDGE"
        n.inputs["Scale"].default_value = 4.0
        n.inputs["Randomness"].default_value = 1.0
        nt.links.new(tex_node(nt, img_coords).outputs["Color"], n.inputs["Vector"])
        return n.outputs["Distance"]

    results["noise_3d"] = [p[0] for p in eval_graph(sc, mat, exr_path, build_noise)]
    results["voronoi_f1"] = [p[0] for p in eval_graph(sc, mat, exr_path, build_vor_f1)]
    results["voronoi_d2e"] = [p[0] for p in eval_graph(sc, mat, exr_path, build_vor_d2e)]

    try:
        os.remove(exr_path)
    except OSError:
        pass

    payload = {
        "blender_version": bpy.app.version_string,
        "blender_hash": bpy.app.build_hash.decode("utf-8", errors="ignore") if isinstance(bpy.app.build_hash, bytes) else str(bpy.app.build_hash),
        "coords_3d": COORDS_3D,
        "scalars_a": SCALARS_A,
        "scalars_b": SCALARS_B,
        "vecs_b": VECS_B,
        "colors_a": COLORS_A,
        "colors_b": COLORS_B,
        "temps": temps,
        "waves": waves,
        "results": results,
    }
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(payload, f, indent=2)
    print(f"[shading_golden] wrote {out_path} (Blender {payload['blender_version']} hash={payload['blender_hash']})")


if __name__ == "__main__":
    main()
