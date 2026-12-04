import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { loadForma } from "./edge.mjs";

function resolveCompiledWasmPath(): string {
  const candidates = [
    path.resolve(process.cwd(), "public", "wasm", "forma.wasm"),
    path.resolve(process.cwd(), "..", "target", "wasm32-unknown-unknown", "wasm-release", "forma_wasm.wasm"),
    path.resolve(process.cwd(), "..", "target", "wasm32-unknown-unknown", "debug", "forma_wasm.wasm"),
  ];
  const found = candidates.find((p) => fs.existsSync(p));
  if (!found) {
    throw new Error(`Compiled forma WASM missing; checked: ${candidates.join(", ")}`);
  }
  return found;
}

describe("Forma WASM browser runtime", () => {
  it("evaluates Forma-Pipe scripts, extracts features, supports tx rollback, and exports GLB/STEP/3MF", async () => {
    const wasmBytes = fs.readFileSync(resolveCompiledWasmPath());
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

      // Unified Construction IR Forma-Pipe script parity (Character + Vehicle) executed natively inside WASM
      const irCharObs = session.eval(
        [
          "foot_l = box(0.0950, 0.1900, 0.0750) | bevel(\"all\", w=0.0040, segs=1) | rot(0.00, 0.00, 0.00) | move(-0.1100, -0.0400, 0.0375)",
          "leg_l = cyl(r=0.0625, h=0.7600, segs=20) | rot(0.00, 0.00, 0.00) | move(-0.1100, 0.0000, 0.4550)",
          "pelvis = box(0.2400, 0.1600, 0.1400) | bevel(\"all\", w=0.0080, segs=1) | rot(0.00, 0.00, 0.00) | move(0.0000, 0.0000, 0.9000)",
          "torso = box(0.2600, 0.1800, 0.4200) | bevel(\"all\", w=0.0100, segs=1) | rot(0.00, 0.00, 0.00) | move(0.0000, 0.0000, 1.1800)",
          "head = sphere(r=0.1150, segs=16) | rot(0.00, 0.00, 0.00) | move(0.0000, 0.0000, 1.5400)",
        ].join("\n"),
        { strict: true },
      );
      expect(irCharObs.ok).toBe(true);
      expect(irCharObs.parts.head?.watertight).toBe(true);
      expect(irCharObs.parts.torso?.non_manifold_edges).toBe(0);
      const irGlb = session.exportBytes("glb");
      expect(Buffer.from(irGlb.slice(0, 4)).toString("ascii")).toBe("glTF");
    } finally {
      session.free();
    }
  });
});
