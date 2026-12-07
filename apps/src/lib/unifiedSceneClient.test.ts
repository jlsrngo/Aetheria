import { describe, expect, it, vi, beforeEach } from "vitest";
import {
  buildUnifiedScene,
  clampUnifiedTime,
  createClothPreviewSolver,
  DEFAULT_CHARACTER_ACTIONS,
  evaluateUnifiedScene,
  exportUnifiedSceneGlb,
  formatUnifiedTimecode,
  renderUnifiedSceneFrame,
  type RawClothBindingSpec,
} from "./unifiedSceneClient";

const apiFetchMock = vi.fn();

vi.mock("./api", () => ({
  API_BASE: "http://127.0.0.1:4096/api",
  activeDirectory: () => "E:/MockWorkspace",
  apiFetch: (...args: unknown[]) => apiFetchMock(...args),
}));

describe("unifiedSceneClient", () => {
  beforeEach(() => {
    apiFetchMock.mockReset();
  });

  it("clamps timeline scrub values and formats SMPTE-style timecodes", () => {
    expect(clampUnifiedTime(-1.5, 4.0)).toBe(0);
    expect(clampUnifiedTime(2.25, 4.0)).toBe(2.25);
    expect(clampUnifiedTime(9.0, 4.0)).toBe(4.0);
    expect(formatUnifiedTimecode(0, 30)).toBe("00:00.00");
    expect(formatUnifiedTimecode(62.5, 30)).toBe("01:02.15");
  });

  it("calls build, evaluate, render, and export endpoints with strict typed payloads", async () => {
    apiFetchMock
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            success: true,
            data: {
              sceneId: "uscene_1",
              objectId: "hero_character",
              durationSec: 4.0,
              entities: [],
              rigHygiene: {
                passed: true,
                bone_count: 16,
                binding_count: 15,
                non_unit_weight_vertices: 0,
                unnormalized_quaternion_count: 0,
                warnings: [],
              },
              clothBindings: [],
              bakedMaterialCount: 15,
              motionFrameCount: 240,
            },
          }),
          { status: 200 }
        )
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            success: true,
            data: {
              sceneId: "uscene_1",
              timeS: 1.2,
              motionAppliedBones: ["root", "thigh_l", "arm_r"],
              bonePoses: { root: { head: [0, 0.5, 0], tail: [0, 0.5, 0.86] } },
              partCount: 15,
              groundState: "OnGround",
              footY: 0.0,
              clothMaxDisplacement: 0.04,
              clothBindings: [],
            },
          }),
          { status: 200 }
        )
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            success: true,
            data: {
              sceneId: "uscene_1",
              timeS: 1.2,
              width: 320,
              height: 384,
              backend: "wgpu",
              pngBase64: "iVBORw0KGgo=",
              backendSummary: "Intel UHD",
              renderMs: 42,
            },
          }),
          { status: 200 }
        )
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            success: true,
            data: {
              sceneId: "uscene_1",
              format: "glb",
              byteLength: 4096,
              meshCount: 15,
              primitiveCount: 15,
              validated: true,
              savedPath: "E:/MockWorkspace/exports/hero.glb",
              glbBase64: null,
            },
          }),
          { status: 200 }
        )
      );

    const built = await buildUnifiedScene({
      objectId: "hero_character",
      sequence: DEFAULT_CHARACTER_ACTIONS,
    });
    expect(built.sceneId).toBe("uscene_1");
    expect(built.rigHygiene.passed).toBe(true);

    const evaluated = await evaluateUnifiedScene({
      sceneId: built.sceneId,
      timeS: 1.2,
      stepPhysics: true,
      stepCloth: true,
    });
    expect(evaluated.groundState).toBe("OnGround");
    expect(evaluated.partCount).toBe(15);

    const rendered = await renderUnifiedSceneFrame({
      sceneId: built.sceneId,
      timeS: 1.2,
      backend: "wgpu",
    });
    expect(rendered.pngBase64).toBe("iVBORw0KGgo=");

    const exported = await exportUnifiedSceneGlb({
      sceneId: built.sceneId,
      outputPath: "exports/hero.glb",
    });
    expect(exported.validated).toBe(true);
    expect(exported.savedPath).toContain("hero.glb");
    expect(apiFetchMock).toHaveBeenCalledTimes(4);
  });

  it("wires Rust ClothBindingSpec into TinyNedoClothAdapter preview solver", () => {
    const raw: RawClothBindingSpec = {
      entity_id: "cloak",
      parent_bone: "chest",
      pinned_vertices: [0, 1, 2, 3],
      gravity: [0, -9.81, 0],
      damping: 0.985,
      stiffness: 0.85,
    };
    const { adapter, stepPreview } = createClothPreviewSolver(raw);
    expect(adapter.backend).toBe("cpu-xpbd-fallback");
    let frame = stepPreview(1 / 60, 0.2);
    for (let i = 0; i < 20; i++) {
      frame = stepPreview(1 / 60, 0.2);
    }
    expect(frame.entityId).toBe("cloak");
    expect(frame.maxDisplacement).toBeGreaterThan(0.005);
    expect(Number.isFinite(frame.maxDisplacement)).toBe(true);
    adapter.dispose();
  });
});
