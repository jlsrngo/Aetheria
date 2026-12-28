import argparse
import base64
import json
import os
import subprocess
import time
import urllib.request
import numpy as np
import onnxruntime as ort
from PIL import Image

MEAN = np.array([0.485, 0.456, 0.406], dtype=np.float32)
STD = np.array([0.229, 0.224, 0.225], dtype=np.float32)


def preprocess(img_path: str) -> np.ndarray:
    im = Image.open(img_path).convert("RGB").resize((224, 224), Image.Resampling.BICUBIC)
    arr = np.asarray(im, dtype=np.float32) / 255.0
    arr = (arr - MEAN) / STD
    return np.transpose(arr, (2, 0, 1))[None, ...]


def predict_spec(model_path: str, schema_path: str, img_path: str):
    schema = json.load(open(schema_path, "r", encoding="utf-8"))
    sess = ort.InferenceSession(model_path, providers=["CPUExecutionProvider"])
    x = preprocess(img_path)
    t0 = time.time()
    floats, style_logits, lock_logits = sess.run(None, {"image": x})
    infer_ms = (time.time() - t0) * 1000.0

    morphs, sculpt, hair = {}, {}, {}
    for val, spec in zip(floats[0], schema["float_fields"]):
        denorm = float(spec["min"] + np.clip(val, 0.0, 1.0) * (spec["max"] - spec["min"]))
        if spec["group"] == "morph":
            morphs[spec["name"]] = round(denorm, 4)
        elif spec["group"] == "sculpt":
            sculpt[spec["name"]] = round(denorm, 5)
        else:
            hair[spec["name"]] = round(denorm, 4)

    style = schema["hair_styles"][int(np.argmax(style_logits[0]))]
    hero_lock = schema["hero_locks"][int(np.argmax(lock_logits[0]))]
    spec_out = {
        "base": {"asset": "cc0_head", "morphs": morphs},
        "sculpt_layers": [
            {"op": "crease", "zone": "glabella", "depth": sculpt["glabella_crease"], "sharpness": 1.2},
            {"op": "inflate", "zone": "brow_ridge", "amount": sculpt["brow_ridge_inflate"]},
            {"op": "carve", "zone": "cheek_hollow", "amount": sculpt["cheek_hollow_carve"]},
            {"op": "sharpen", "zone": "jawline", "strength": sculpt["jawline_sharpen"]},
        ],
        "hair_groom": {
            "style": style,
            "part_x": hair["part_x"],
            "volume": hair["volume"],
            "wave_amp": hair["wave_amp"],
            "wave_freq": hair["wave_freq"],
            "groove": hair["groove"],
            "hero_lock": hero_lock,
        },
    }
    return spec_out, infer_ms


def build_forma_script(spec: dict, clay: bool) -> str:
    m = spec["base"]["morphs"]
    sc = {item["zone"]: item for item in spec["sculpt_layers"]}
    hg = spec["hair_groom"]
    skin_rgb = (0.76, 0.67, 0.56) if clay else (0.80, 0.68, 0.58)
    hair_rgb = (0.73, 0.64, 0.53) if clay else (0.58, 0.46, 0.30)
    brow_rgb = (0.62, 0.52, 0.42) if clay else (0.40, 0.31, 0.21)
    lines = [
        f'h0 = head_base_mesh(scale=1.0, male={m["male"]}, jaw_width={m["jaw_width"]}, '
        f'chin_proj={m["chin_proj"]}, chin_square={m["chin_square"]}, cheek_width={m["cheek_width"]}, '
        f'cheek_hollow={m["cheek_hollow"]}, nose_length={m["nose_length"]}, nose_width={m["nose_width"]}, '
        f'nose_proj={m["nose_proj"]}, mouth_width={m["mouth_width"]}, lip_fullness={m["lip_fullness"]}, '
        f'smile={m["smile"]}, eyes_closed={m["eyes_closed"]}, ear_size={m["ear_size"]}, subsurf=1)',
        f'h1 = head_sculpt(h0, op="crease", zone="glabella", amount={sc["glabella"]["depth"]}, sharpness=1.2)',
        f'h2 = head_sculpt(h1, op="inflate", zone="brow_ridge", amount={sc["brow_ridge"]["amount"]})',
        f'h3 = head_sculpt(h2, op="carve", zone="cheek_hollow", amount={sc["cheek_hollow"]["amount"]})',
        f'h4 = head_sculpt(h3, op="sharpen", zone="jawline", amount={sc["jawline"]["strength"]})',
        f'head = head_bust_trim(h4, cut=0.145) | mat("head", color={skin_rgb}, roughness=0.74)',
        f'hair = head_hair_groom(h4, style="{hg["style"]}", part={hg["part_x"]}, volume={hg["volume"]}, '
        f'wave_amp={hg["wave_amp"]}, wave_freq={hg["wave_freq"]}, clumps=44, strands=5, '
        f'groove={hg["groove"]}, hero_lock="{hg["hero_lock"]}") | mat("hair", color={hair_rgb}, roughness=0.74)',
        f'brows = head_brows(h4) | mat("brow", color={brow_rgb}, roughness=0.76)',
    ]
    if m["eyes_closed"] < 0.55:
        lines.append('eyes = head_eyes(h4) | mat("eye", color=(0.82, 0.78, 0.74), roughness=0.45)')
    lines.extend(['del("h0")', 'del("h1")', 'del("h2")', 'del("h3")', 'del("h4")'])
    return "\n".join(lines)


def render_with_aetheria(spec: dict, out_dir: str, engine_exe: str, port: int, clay: bool):
    os.makedirs(out_dir, exist_ok=True)
    os.makedirs(os.path.join(out_dir, "models"), exist_ok=True)
    base = f"http://127.0.0.1:{port}"
    env = os.environ.copy()
    env["PORT"] = str(port)
    proc = subprocess.Popen(
        [engine_exe, "--headless", "--port", str(port)],
        cwd=out_dir,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    def auth():
        pw_path = os.path.join(os.path.expanduser("~"), ".aetheria", "dev-server-password")
        raw = open(pw_path, "r", encoding="utf-8").read().strip()
        return "Basic " + base64.b64encode(raw.encode()).decode()

    def req(method, path, body=None):
        r = urllib.request.Request(
            base + path,
            data=json.dumps(body).encode() if body else None,
            headers={
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
                "Authorization": auth(),
            },
            method=method,
        )
        with urllib.request.urlopen(r, timeout=180) as resp:
            return json.loads(resp.read().decode())

    try:
        for _ in range(60):
            try:
                if req("GET", "/api/health").get("healthy"):
                    break
            except Exception:
                time.sleep(0.3)
        req("POST", "/api/desktop/init-workspace", {"folderPath": out_dir})
        script = build_forma_script(spec, clay=clay)
        req(
            "POST",
            "/mcp",
            {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "rig_studio",
                    "arguments": {
                        "action": "forma_pipe",
                        "script": script,
                        "scene": True,
                        "session": False,
                        "strict": False,
                        "outputPath": "models/predicted_head.glb",
                    },
                },
            },
        )
        glb = os.path.join(out_dir, "models", "predicted_head.glb")
        for label, orbit, pitch, dist in [
            ("predicted_front", 0.0, 2.0, 0.46),
            ("predicted_3q", -22.0, 4.0, 0.46),
            ("predicted_side", 86.0, 3.0, 0.48),
        ]:
            rv = req(
                "POST",
                "/api/studio/viewport/render",
                {
                    "modelPath": glb,
                    "width": 768,
                    "height": 768,
                    "orbitDeg": orbit,
                    "pitchDeg": pitch,
                    "distance": dist,
                    "pan": [0.0, 0.0],
                    "profile": "pbr",
                    "showFloor": False,
                    "backgroundColor": [0.95, 0.95, 0.96, 1.0],
                },
            )
            out_png = os.path.join(out_dir, f"{label}.png")
            with open(out_png, "wb") as f:
                f.write(base64.b64decode(rv["data"]["pngBase64"]))
            print(f"SAVED: {out_png} | tris={rv['data']['triangleCount']} | render_ms={rv['data']['renderMs']}")
    finally:
        proc.terminate()
        proc.wait(timeout=5)


def main():
    ap = argparse.ArgumentParser(description="Test head_predictor_convnext_int8.onnx with Aetheria")
    ap.add_argument("--model", default="head_predictor_convnext_int8.onnx")
    ap.add_argument("--schema", default="schema.json")
    ap.add_argument("--image", required=True)
    ap.add_argument("--render", action="store_true")
    ap.add_argument("--clay", action="store_true")
    ap.add_argument("--out-dir", default="predicted_out")
    ap.add_argument("--engine", default=os.path.join("target", "debug", "aetheria-engine.exe"))
    ap.add_argument("--port", type=int, default=4250)
    args = ap.parse_args()

    spec, infer_ms = predict_spec(args.model, args.schema, args.image)
    print(f"INFERENCE (CPU): {infer_ms:.1f} ms")
    print(json.dumps(spec, indent=2))
    if args.render:
        render_with_aetheria(spec, os.path.abspath(args.out_dir), os.path.abspath(args.engine), args.port, args.clay)


if __name__ == "__main__":
    main()
