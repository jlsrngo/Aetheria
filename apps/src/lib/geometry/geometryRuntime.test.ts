import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { FormaEngine, loadForma } from "./edge.mjs";
import { handleFormaWorkerRequest } from "./geometry.worker";

const PRODUCTION_WASM_PATH = path.resolve(process.cwd(), "public", "wasm", "geometry.wasm");

function resolveCompiledWasmPath(): string | null {
  const candidates = [
    PRODUCTION_WASM_PATH,
    path.resolve(process.cwd(), "..", "target", "wasm32-unknown-unknown", "wasm-release", "geometry_wasm.wasm"),
    path.resolve(process.cwd(), "..", "target", "wasm32-unknown-unknown", "debug", "geometry_wasm.wasm"),
  ];
  return candidates.find((p) => fs.existsSync(p)) ?? null;
}

const COMPILED_WASM_PATH = resolveCompiledWasmPath();

const IR_CHARACTER_PIPE = [
  'foot_l = box(0.0950, 0.1900, 0.0750) | bevel("all", w=0.0040, segs=1) | move(-0.1100, -0.0400, 0.0375) | mat(name="accent", color=(0.200, 0.300, 0.550), metallic=0.10, roughness=0.50)',
  'foot_r = box(0.0950, 0.1900, 0.0750) | bevel("all", w=0.0040, segs=1) | move(0.1100, -0.0400, 0.0375) | mat(name="accent", color=(0.200, 0.300, 0.550), metallic=0.10, roughness=0.50)',
  'leg_l = cyl(r=0.0625, h=0.7600, segs=20) | move(-0.1100, 0.0000, 0.4550) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'leg_r = cyl(r=0.0625, h=0.7600, segs=20) | move(0.1100, 0.0000, 0.4550) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'pelvis = box(0.2400, 0.1600, 0.1400) | bevel("all", w=0.0080, segs=1) | move(0.0000, 0.0000, 0.9000) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'torso = box(0.2600, 0.1800, 0.4200) | bevel("all", w=0.0100, segs=1) | move(0.0000, 0.0000, 1.1800) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'head = sphere(r=0.5, segs=16) | scale(0.2000, 0.1920, 0.2400) | move(0.0000, 0.0000, 1.5400) | mat(name="skin", color=(0.960, 0.800, 0.700), metallic=0.02, roughness=0.62)',
].join("\n");

const IR_VEHICLE_PIPE = [
  'chassis = box(3.6000, 1.7500, 0.6090) | bevel("all", w=0.0365, segs=1) | move(0.0000, 0.0000, 0.6245) | mat(name="primary", color=(0.760, 0.180, 0.180), metallic=0.60, roughness=0.35)',
  'cabin = box(1.9800, 1.5050, 0.5510) | bevel("all", w=0.0331, segs=1) | move(-0.1000, 0.0000, 1.2045) | mat(name="accent", color=(0.590, 0.760, 0.880), metallic=0.10, roughness=0.18)',
  'wheel_front_l = cyl(r=0.3200, h=0.2400, segs=20) | scale(1.0000, 1.0000, 1.0) | rot(90.00, 0.00, 0.00) | move(-1.1000, -0.8200, 0.3200) | mat(name="secondary", color=(0.140, 0.140, 0.160), metallic=0.15, roughness=0.72)',
  'wheel_rear_l = cyl(r=0.3200, h=0.2400, segs=20) | rot(90.00, 0.00, 0.00) | move(1.1000, -0.8200, 0.3200) | mat(name="secondary", color=(0.140, 0.140, 0.160), metallic=0.15, roughness=0.72)',
].join("\n");

describe.skipIf(!COMPILED_WASM_PATH)("Forma WASM browser runtime & worker parity", () => {
  it("evaluates Forma-Pipe scripts, extracts features, supports tx rollback, and exports GLB/STEP/3MF", async () => {
    const wasmBytes = fs.readFileSync(COMPILED_WASM_PATH!);
    const engine = await loadForma(wasmBytes, { fresh: true });
    const session = engine.createSession();

    try {
      const obs = session.eval(
        "bracket = box(2, 1, 0.25) | bevel(top_rim, 0.03) | sub(cyl(0.2, 0.5), at=(0, 0, -0.1))",
        { strict: true },
      );
      expect(obs.ok).toBe(true);
      expect(Object.keys(obs.parts)).toEqual(["bracket"]);
      expect(obs.parts.bracket?.watertight).toBe(true);
      expect(obs.parts.bracket?.non_manifold_edges).toBe(0);

      const feats = session.features("bracket");
      expect(feats.features.cylinders.length).toBeGreaterThanOrEqual(1);
      expect(feats.features.planes.length).toBeGreaterThanOrEqual(2);

      // Transactional checkpoint & rollback
      session.tx("checkpoint", "clean");
      expect(() => session.eval("broken = box(-1, 1, 1)")).toThrow();
      session.tx("rollback", "clean");

      const glb = session.exportBytes("glb");
      expect(Buffer.from(glb.slice(0, 4)).toString("ascii")).toBe("glTF");

      const step = new TextDecoder().decode(session.exportBytes("step"));
      expect(step).toContain("ISO-10303-21");

      const mf = session.exportBytes("3mf");
      expect(mf[0]).toBe(0x50); // ZIP 'P'
      expect(mf[1]).toBe(0x4b); // ZIP 'K'

      // Cross-ISA Quality Audit (16-layer Z-sliceability + 128x128 UV overlap) & Self-Reference Verification
      const uvObs = session.eval("unwrapped = box(2.4, 1.6, 0.8, z0=0) | cut(cyl(0.35, 1.2)) | unwrap(45, 0.01)", {
        strict: true,
      });
      expect(uvObs.ok).toBe(true);
      const quality = session.verifyQuality("unwrapped", 16);
      expect(quality.invariants.watertight).toBe(true);
      expect(quality.invariants.non_manifold_edges).toBe(0);
      expect(quality.sliceability.passed).toBe(true);
      expect(quality.sliceability.closedLayers).toBeGreaterThanOrEqual(15);
      expect(quality.uvAudit.hasUvs).toBe(true);
      expect(quality.uvAudit.clean).toBe(true);
      expect(quality.uvAudit.oobUvs).toBe(0);

      const refGlb = session.exportBytes("glb", { part: "unwrapped" });
      const verify = session.verifyAgainstRef(refGlb, "glb", "unwrapped");
      expect(verify.passed).toBe(true);
      expect(verify.volumetricIou).toBeGreaterThanOrEqual(0.95);
      expect(verify.normalConsistency).toBeGreaterThanOrEqual(0.93);
    } finally {
      session.free();
    }
  });

  it("handles worker eval, scene export (materials preserved), features, verifyQuality, and clean error propagation", async () => {
    const wasmBytes = fs.readFileSync(COMPILED_WASM_PATH!);

    // 1. Character IR in worker
    const evalChar = await handleFormaWorkerRequest({
      id: 1,
      op: "eval",
      code: IR_CHARACTER_PIPE,
      strict: true,
      wasmUrl: wasmBytes,
    });
    expect(evalChar.ok).toBe(true);
    if (!evalChar.ok) throw new Error(evalChar.error);
    expect(evalChar.observation?.ok).toBe(true);
    expect(Object.keys(evalChar.observation?.parts ?? {})).toEqual([
      "foot_l",
      "foot_r",
      "head",
      "leg_l",
      "leg_r",
      "pelvis",
      "torso",
    ]);
    for (const part of Object.values(evalChar.observation?.parts ?? {})) {
      expect(part.watertight).toBe(true);
      expect(part.non_manifold_edges).toBe(0);
    }

    // 2. Scene GLB export from worker preserves material chunk inside glTF JSON
    const glbRes = await handleFormaWorkerRequest({
      id: 2,
      op: "export",
      code: IR_CHARACTER_PIPE,
      format: "glb",
      scene: true,
      wasmUrl: wasmBytes,
    });
    expect(glbRes.ok).toBe(true);
    if (!glbRes.ok || !glbRes.bytes) throw new Error("scene export failed");
    expect(Buffer.from(glbRes.bytes.slice(0, 4)).toString("ascii")).toBe("glTF");
    const jsonLen = new DataView(glbRes.bytes.buffer, glbRes.bytes.byteOffset + 12, 4).getUint32(0, true);
    const gltf = JSON.parse(new TextDecoder().decode(glbRes.bytes.slice(20, 20 + jsonLen)));
    expect(Array.isArray(gltf.materials)).toBe(true);
    expect(gltf.materials.length).toBeGreaterThanOrEqual(3);

    // 3. Vehicle IR features & quality check via worker
    const qualVeh = await handleFormaWorkerRequest({
      id: 3,
      op: "verifyQuality",
      code: IR_VEHICLE_PIPE,
      part: "wheel_front_l",
      layers: 16,
      wasmUrl: wasmBytes,
    });
    expect(qualVeh.ok).toBe(true);
    if (!qualVeh.ok || !qualVeh.quality) throw new Error("verifyQuality failed");
    expect(qualVeh.quality.invariants.watertight).toBe(true);
    expect(qualVeh.quality.invariants.bbox_min[2]).toBeCloseTo(0.0, 3);
    expect(qualVeh.quality.sliceability.passed).toBe(true);

    // 4. Error propagation in worker
    const badRes = await handleFormaWorkerRequest({
      id: 4,
      op: "eval",
      code: "broken = box(-1, 1, 1)",
      strict: true,
      wasmUrl: wasmBytes,
    });
    expect(badRes.ok).toBe(false);
    if (!badRes.ok) {
      expect(badRes.error.length).toBeGreaterThan(0);
    }

    // 5. Universal Construction Enhanced Profile & Variable-Profile / Tapered Sweep parity
    const universalScript = [
      'duct = sweep(profiles=[[(-0.18,-0.18),(0.18,-0.18),(0.18,0.18),(-0.18,0.18)],[(0.10,0.0),(0.0,0.10),(-0.10,0.0),(0.0,-0.10)]], path=[(0,0,0),(0.08,0.10,0.4),(0.22,0.16,0.8)], twist=20)',
      'lock = sweep(profile=[(0.04,0.0),(0.0,0.025),(-0.04,0.0),(0.0,-0.02)], path=[(0.35,0,0.6),(0.40,0,0.4),(0.42,-0.02,0.15)], scales=[(0.0,0.8),(0.4,1.25),(1.0,0.15)])',
    ].join("\n");
    const enhEval = await handleFormaWorkerRequest({
      id: 5,
      op: "eval",
      code: universalScript,
      strict: true,
      profile: "enhanced",
      wasmUrl: wasmBytes,
    });
    expect(enhEval.ok).toBe(true);
    if (!enhEval.ok) throw new Error(enhEval.error);
    expect(enhEval.observation?.parts.duct?.watertight).toBe(true);
    expect(enhEval.observation?.parts.duct?.non_manifold_edges).toBe(0);
    expect(enhEval.observation?.parts.lock?.watertight).toBe(true);
    expect(enhEval.observation?.parts.lock?.non_manifold_edges).toBe(0);
  });

  it("verifies production public/wasm/geometry.wasm exports all C-ABI symbols, Sculta ops, and fails fast without silent downgrade", async () => {
    expect(fs.existsSync(PRODUCTION_WASM_PATH)).toBe(true);
    const prodBytes = fs.readFileSync(PRODUCTION_WASM_PATH);
    const mod = await WebAssembly.compile(prodBytes);
    const exportNames = WebAssembly.Module.exports(mod).map((e) => e.name);
    for (const required of [
      "memory",
      "forma_session_set_profile",
      "forma_session_eval_with_unit",
      "forma_session_mark_rendered",
      "forma_session_verify_quality",
      "forma_session_verify_against",
    ]) {
      expect(exportNames).toContain(required);
    }

    const engine = await loadForma(prodBytes, { fresh: true });
    const session = engine.createSession();
    try {
      expect(session.setProfile("enhanced")).toBe("enhanced");
      expect(session.canMarkRendered()).toBe(true);

      // Atomic unit override rolls back unit cleanly on error
      expect(() => session.eval("bad = box(-1, 1, 1)", { unit: "mm", strict: true })).toThrow();
      const afterErr = session.eval("ok_box = box(1, 1, 1)", { strict: true });
      expect(afterErr.text).not.toContain("unit=mm");

      // Sculta badf9ba features: modulo %, vcolor (COLOR_0), pivot("base"), and markRendered
      const scultaScript = [
        "n = 5 % 3",
        'body = box(n, 1, 1, z0=0) | vcolor(low=(0.2, 0.3, 0.8), high=(0.9, 0.8, 0.4), axis="z") | pivot("base")',
      ].join("\n");
      const obs = session.eval(scultaScript, { strict: true, profile: "enhanced" });
      expect(obs.ok).toBe(true);
      expect(obs.parts.body?.watertight).toBe(true);
      expect(obs.parts.body?.size[0]).toBeCloseTo(2.0, 4);

      const glb = session.exportSceneBytes("glb");
      const jsonLen = new DataView(glb.buffer, glb.byteOffset + 12, 4).getUint32(0, true);
      const gltf = JSON.parse(new TextDecoder().decode(glb.slice(20, 20 + jsonLen)));
      const hasColor0 = (gltf.meshes ?? []).some((m: { primitives?: Array<{ attributes?: Record<string, number> }> }) =>
        (m.primitives ?? []).some((p) => typeof p.attributes?.COLOR_0 === "number"),
      );
      expect(hasColor0).toBe(true);

      session.markRendered();
      expect(session.syncStatus().stale_render).toBe(false);
      session.eval("helper = box(0.2, 0.2, 0.2)\nbody = body | add(helper)", { strict: true });
      const afterEdit = session.syncStatus();
      expect(afterEdit.stale_render).toBe(true);
      expect(Array.isArray(afterEdit.consumed_helpers)).toBe(true);
      expect(afterEdit.consumed_helpers).toContain("helper");
      session.markRendered();
      expect(session.syncStatus().stale_render).toBe(false);
    } finally {
      session.free();
    }

      // Ensure setProfile throws explicitly instead of silently downgrading when WASM export is missing
    const fakeEngine = new FormaEngine({
      exports: {
        memory: new WebAssembly.Memory({ initial: 1 }),
        forma_session_new: () => 1,
        forma_session_free: () => {},
      },
    } as unknown as WebAssembly.Instance);
    const fakeSession = fakeEngine.createSession();
    expect(() => fakeSession.setProfile("enhanced")).toThrow(/forma_session_set_profile/);
    fakeSession.free();
  });

  it("supports Sculta afcc929 features (torus rings=, segs=3 floor, long thread>16 turns, hole bridges, noncanonical WASM content-type)", async () => {
    const prodBytes = fs.readFileSync(PRODUCTION_WASM_PATH);
    // cb30e01: noncanonical content-type with charset must still load cleanly via arrayBuffer fallback
    const nonCanonicalRes = new Response(prodBytes, {
      status: 200,
      headers: { "content-type": "application/wasm; charset=utf-8" },
    });
    const engine = await loadForma(nonCanonicalRes, { fresh: true });
    const session = engine.createSession();
    try {
      const script = [
        "ring = torus(1.0, 0.25, segs=8, rings=4)",
        "tri_pipe = pipe(0.5, 0.3, 1.0, segs=3)",
        "long_bolt = thread(0.08, 0.10, 0.02, 20, segs=16)",
        "plate = extrude2d([(-1,-1),(1,-1),(1,1),(-1,1)], 0, 0.2, holes=[[(-0.3,-0.3),(0.3,-0.3),(0.3,0.3),(-0.3,0.3)]])",
      ].join("\n");
      const obs = session.eval(script, { strict: true, profile: "enhanced" });
      expect(obs.ok).toBe(true);
      expect(obs.parts.ring?.watertight).toBe(true);
      expect(obs.parts.ring?.faces).toBe(32); // 8 * 4 quads
      expect(obs.parts.tri_pipe?.watertight).toBe(true);
      expect(obs.parts.long_bolt?.watertight).toBe(true);
      // 20 turns * 8 rings/pitch = 160 rings (> old 128-ring cap!) => > 2500 faces
      expect(obs.parts.long_bolt?.faces).toBeGreaterThan(2500);
      expect(obs.parts.plate?.watertight).toBe(true);
    } finally {
      session.free();
    }
  });
});
