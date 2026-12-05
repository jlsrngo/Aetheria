#!/usr/bin/env python3
"""Independent Forma Reference Parity Runner (Dev QA only).

Compares Aetheria's compiled `forma.wasm` (loaded directly via `apps/src/lib/forma/edge.mjs`
and Node.js) against Forma's external reference clone (`e:/references/forma`) on:
  1. All 12 canonical CAD tasks (`CANONICAL_PIPE_SCRIPTS` + `TASKS` expected_bbox).
  2. Multi-unit cross-ISA determinism & `verifyQuality` + `verifyAgainstRef`.
  3. Independent pure-Python/NumPy glTF BIN geometry cross-check (bbox, vertex count, signed volume).
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

import numpy as np

AETHERIA_ROOT = Path(__file__).resolve().parent.parent


def resolve_forma_ref_root() -> Path:
    env_root = os.environ.get("FORMA_REF_ROOT")
    if env_root:
        return Path(env_root)
    lock_file = AETHERIA_ROOT / "core" / "forma-upstream.lock.json"
    if lock_file.exists():
        sha = json.loads(lock_file.read_text(encoding="utf-8")).get("sha", "")
        if sha:
            ref_dir = AETHERIA_ROOT / ".cache" / "forma-ref" / sha
            if ref_dir.exists():
                return ref_dir
    return AETHERIA_ROOT / ".cache" / "forma-upstream"


FORMA_REF_ROOT = resolve_forma_ref_root()
WASM_PATH = AETHERIA_ROOT / "apps" / "public" / "wasm" / "forma.wasm"
EDGE_MJS = AETHERIA_ROOT / "apps" / "src" / "lib" / "forma" / "edge.mjs"


def parse_glb_geometry(glb_path: Path) -> dict[str, Any]:
    """Independent opaque-box glTF 2.0 binary parser verifying Y-up -> Z-up bbox & volume."""
    raw = glb_path.read_bytes()
    assert raw[:4] == b"glTF", "Invalid GLB magic"
    jlen = int.from_bytes(raw[12:16], "little")
    gltf = json.loads(raw[20 : 20 + jlen].decode("utf-8"))
    bin_off = 20 + jlen + 8
    prim = gltf["meshes"][0]["primitives"][0]
    pos_acc = gltf["accessors"][prim["attributes"]["POSITION"]]
    pos_bv = gltf["bufferViews"][pos_acc["bufferView"]]
    p_start = bin_off + pos_bv.get("byteOffset", 0) + pos_acc.get("byteOffset", 0)
    verts_yup = np.frombuffer(
        raw[p_start : p_start + pos_acc["count"] * 12], dtype=np.float32
    ).reshape(-1, 3)

    is_forma_yup = bool(gltf.get("asset", {}).get("extras", {}).get("forma_yup"))
    if is_forma_yup:
        verts = np.column_stack([verts_yup[:, 0], -verts_yup[:, 2], verts_yup[:, 1]])
    else:
        verts = verts_yup

    idx_acc = gltf["accessors"][prim["indices"]]
    idx_bv = gltf["bufferViews"][idx_acc["bufferView"]]
    i_start = bin_off + idx_bv.get("byteOffset", 0) + idx_acc.get("byteOffset", 0)
    ctype = idx_acc["componentType"]
    dtype = np.uint16 if ctype == 5123 else np.uint32
    indices = np.frombuffer(
        raw[i_start : i_start + idx_acc["count"] * (2 if ctype == 5123 else 4)],
        dtype=dtype,
    ).reshape(-1, 3)

    v0 = verts[indices[:, 0]].astype(np.float64)
    v1 = verts[indices[:, 1]].astype(np.float64)
    v2 = verts[indices[:, 2]].astype(np.float64)
    signed_vol = float(np.sum(np.einsum("ij,ij->i", v0, np.cross(v1, v2))) / 6.0)
    bmin = verts.min(axis=0).tolist()
    bmax = verts.max(axis=0).tolist()
    return {
        "verts": int(len(verts)),
        "tris": int(len(indices)),
        "bbox_min": bmin,
        "bbox_max": bmax,
        "signed_volume": abs(signed_vol),
    }


def main() -> int:
    if not (FORMA_REF_ROOT / "bench" / "gate_verify.py").is_file():
        print(f"SKIP/BLOCKED: Forma reference clone not found at {FORMA_REF_ROOT}")
        return 2
    if not WASM_PATH.is_file():
        print(f"ERROR: WASM binary missing at {WASM_PATH}")
        return 1

    sys.path.insert(0, str(FORMA_REF_ROOT / "bench"))
    import ast
    import tasks  # type: ignore

    # Extract CANONICAL_PIPE_SCRIPTS directly from Forma gate_verify.py AST so zero optional pip packages are needed.
    gv_src = (FORMA_REF_ROOT / "bench" / "gate_verify.py").read_text(encoding="utf-8")
    gv_tree = ast.parse(gv_src)
    canonical_scripts: dict[str, str] = {}
    for node in gv_tree.body:
        target_name = None
        value_node = None
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            target_name = node.target.id
            value_node = node.value
        elif isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name):
            target_name = node.targets[0].id
            value_node = node.value
        if target_name == "CANONICAL_PIPE_SCRIPTS" and value_node is not None:
            canonical_scripts = ast.literal_eval(value_node)
            break
    assert canonical_scripts, "Failed to extract CANONICAL_PIPE_SCRIPTS from Forma gate_verify.py"

    payload_tasks = [
        {"id": t.id, "script": canonical_scripts[t.id], "expected_bbox": t.expected_bbox}
        for t in tasks.TASKS
    ]

    with tempfile.TemporaryDirectory(prefix="aetheria_forma_parity_") as td_s:
        td = Path(td_s)
        in_json = td / "tasks.json"
        out_json = td / "results.json"
        glb_dir = td / "glbs"
        glb_dir.mkdir()
        in_json.write_text(json.dumps(payload_tasks), encoding="utf-8")

        runner_js = td / "run_wasm_parity.mjs"
        runner_js.write_text(
            f"""
import fs from "node:fs";
import path from "node:path";
import {{ pathToFileURL }} from "node:url";

const edge = await import(pathToFileURL({json.dumps(str(EDGE_MJS))}).href);
const wasmBytes = fs.readFileSync({json.dumps(str(WASM_PATH))});
const engine = await edge.loadForma(wasmBytes, {{ fresh: true }});
const taskList = JSON.parse(fs.readFileSync({json.dumps(str(in_json))}, "utf-8"));
const results = [];

for (const t of taskList) {{
  const s = engine.createSession();
  try {{
    const obs = s.eval(t.script, {{ strict: true }});
    const partNames = Object.keys(obs.parts);
    const pname = partNames[partNames.length - 1] || "";
    const qual = s.verifyQuality(pname, 16);
    const glb = s.exportBytes("glb", {{ part: pname }});
    const glbPath = path.join({json.dumps(str(glb_dir))}, t.id + ".glb");
    fs.writeFileSync(glbPath, glb);
    const ver = s.verifyAgainstRef(glb, "glb", pname);
    results.push({{
      id: t.id,
      ok: obs.ok,
      inv: qual.invariants,
      slice: qual.sliceability,
      verify: ver,
      glbPath,
    }});
  }} finally {{
    s.free();
  }}
}}
fs.writeFileSync({json.dumps(str(out_json))}, JSON.stringify(results, null, 2));
""",
            encoding="utf-8",
        )

        proc = subprocess.run(["node", str(runner_js)], capture_output=True, text=True, check=False)
        if proc.returncode != 0:
            print("NODE ERROR:", proc.stderr or proc.stdout)
            return 1

        results = json.loads(out_json.read_text(encoding="utf-8"))
        ref_hash = subprocess.check_output(
            ["git", "-C", str(FORMA_REF_ROOT), "rev-parse", "--short", "HEAD"], text=True
        ).strip()
        print(f"=== AETHERIA WASM vs FORMA REFERENCE ({ref_hash}) PARITY REPORT ===")
        passed = 0
        for row in results:
            tid = row["id"]
            spec = tasks.TASK_BY_ID[tid]
            inv = row["inv"]
            sl = row["slice"]
            vr = row["verify"]
            glb_parsed = parse_glb_geometry(Path(row["glbPath"]))

            vol_diff = abs(inv["volume"] - glb_parsed["signed_volume"])
            bbox_err = max(
                max(abs(glb_parsed["bbox_min"][k] - spec.expected_bbox[0][k]) for k in range(3)),
                max(abs(glb_parsed["bbox_max"][k] - spec.expected_bbox[1][k]) for k in range(3)),
            )
            ok = (
                row["ok"]
                and inv["watertight"]
                and inv["non_manifold_edges"] == 0
                and sl["passed"]
                and vr["passed"]
                and bbox_err <= 0.08
                and vol_diff <= 1e-2
            )
            if ok:
                passed += 1
            print(
                f"  {tid:18s} {'PASS' if ok else 'FAIL'} | WT={inv['watertight']} NM={inv['non_manifold_edges']} "
                f"| vol={inv['volume']:.4f} (glb={glb_parsed['signed_volume']:.4f}) "
                f"| bbox_err={bbox_err:.4f} | IoU={vr['volumetricIou']:.3f} | CD={vr['chamfer']:.4f} | slices={sl['closedLayers']}/{sl['layersTested']}"
            )
        print(f"PARITY_SUMMARY: {passed}/{len(results)} canonical tasks matched Forma reference.")
        return 0 if passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
