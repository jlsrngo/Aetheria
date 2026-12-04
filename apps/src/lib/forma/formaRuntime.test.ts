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
    } finally {
      session.free();
    }
  });
});
