import { describe, expect, it, vi, beforeEach } from "vitest";
import {
  buildUnifiedScene,
  clampUnifiedTime,
  createClothPreviewSolver,
  DEFAULT_CHARACTER_ACTIONS,
  editUnifiedScene,
  evaluateUnifiedScene,
  exportUnifiedSceneGlb,
  fetchUnifiedSceneMesh,
  formatUnifiedTimecode,
  pickUnifiedSceneEntity,
  renderUnifiedSceneFrame,
  stepUnifiedFrame,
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
    expect(stepUnifiedFrame(0.8, 1, 4.0, 30)).toBeCloseTo(25 / 30, 3);
    expect(stepUnifiedFrame(0.8, -1, 4.0, 30)).toBeCloseTo(23 / 30, 3);
    expect(stepUnifiedFrame(0, -1, 4.0, 30)).toBe(0);
    expect(stepUnifiedFrame(4.0, 1, 4.0, 30)).toBe(4.0);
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
              entities: [
                {
                  id: "torso",
                  partType: "body_torso",
                  parent: "pelvis",
                  rigGroup: "chest",
                  meshRevision: 2,
                  conditioningProvenance: {
                    entityId: "torso",
                    sourceRevision: 1,
                    outputRevision: 2,
                    operation: "Repair",
                    inputVerts: 24,
                    outputVerts: 24,
                    inputFaces: 12,
                    outputFaces: 12,
                    preservedUvs: true,
                    preservedMaterials: true,
                    preservedTags: true,
                    watertight: true,
                  },
                  boundsMin: [-0.2, 0.9, -0.15],
                  boundsMax: [0.2, 1.45, 0.15],
                  hasBakedMaterial: true,
                },
              ],
              rigHygiene: {
                passed: true,
                boneCount: 16,
                bindingCount: 17,
                nonUnitWeightVertices: 0,
                errorCount: 0,
                warningCount: 0,
                issues: [],
              },
              clothBindings: [
                {
                  entityId: "cloak",
                  parentBone: "chest",
                  pinnedVertices: [0, 1, 2, 3],
                  gravity: [0, -9.81, 0],
                  damping: 0.985,
                  stiffness: 0.85,
                },
              ],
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
    expect(built.rigHygiene.boneCount).toBe(16);
    expect(built.entities[0]?.conditioningProvenance?.outputVerts).toBe(24);
    expect(built.entities[0]?.conditioningProvenance?.preservedUvs).toBe(true);
    expect(built.clothBindings[0]?.entityId).toBe("cloak");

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

  it("wires Rust camelCase ClothBindingSpec with real Forma cloak mesh & body capsules into TinyNedoClothAdapter", () => {
    const raw: RawClothBindingSpec = {
      entityId: "cloak",
      parentBone: "chest",
      pinnedVertices: [0, 1],
      gravity: [0, -9.81, 0],
      damping: 0.985,
      stiffness: 0.85,
      restPositionsYup: [
        [-0.2, 1.4, -0.2],
        [0.2, 1.4, -0.2],
        [-0.22, 0.7, -0.24],
        [0.22, 0.7, -0.24],
      ],
      indices: [0, 2, 1, 1, 2, 3],
    };
    const { adapter, stepPreview } = createClothPreviewSolver(raw);
    expect(adapter.backend).toBe("cpu-xpbd-fallback");
    expect(adapter.meshData.positions.length).toBe(4 * 4);
    const capsules = [{ a: [0, 0.9, 0] as [number, number, number], b: [0, 1.4, 0] as [number, number, number], radius: 0.16 }];
    let frame = stepPreview(1 / 60, 0.2, capsules);
    for (let i = 0; i < 20; i++) {
      frame = stepPreview(1 / 60, 0.2, capsules);
    }
    expect(frame.entityId).toBe("cloak");
    expect(frame.maxDisplacement).toBeGreaterThan(0.005);
    expect(Number.isFinite(frame.maxDisplacement)).toBe(true);
    adapter.dispose();
  });

  it("supports 3D viewport ray picking and live transform/material/track edits", async () => {
    apiFetchMock
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            success: true,
            data: { entityId: "torso", hitPoint: [0, 1.15, 0.1], distance: 2.8 },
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
              durationSec: 4.5,
              entities: [],
              bakedMaterialCount: 17,
              motionFrameCount: 270,
            },
          }),
          { status: 200 }
        )
      );

    const pick = await pickUnifiedSceneEntity({
      sceneId: "uscene_1",
      timeS: 0.5,
      u: 0.5,
      v: 0.45,
      cameraOrbitDeg: 20,
      cameraPitchDeg: 10,
      cameraDistance: 3.0,
      cameraPan: [0, 0],
    });
    expect(pick.entityId).toBe("torso");

    const edited = await editUnifiedScene({
      sceneId: "uscene_1",
      entityId: "torso",
      translate: [0, 0.05, 0],
      material: { baseColor: [0.2, 0.5, 0.8], roughness: 0.4, metallic: 0.1 },
      ragdollEnabled: true,
      boneKeyframes: [{ bone: "head", timeS: 1.0, rotationDeg: [0, 0, 30] }],
    });
    expect(edited.durationSec).toBe(4.5);
    expect(apiFetchMock).toHaveBeenCalledTimes(2);
  });

  it("fetches evaluated 3D mesh snapshot and cloth pin targets for 60fps WebGL2 viewport", async () => {
    apiFetchMock.mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          success: true,
          data: {
            sceneId: "uscene_1",
            timeS: 0.8,
            parts: [
              {
                id: "cloak",
                positions: [0, 1.4, -0.2, 0.2, 1.4, -0.2, 0, 0.8, -0.22],
                normals: [0, 0, -1, 0, 0, -1, 0, 0, -1],
                indices: [0, 1, 2],
                baseColor: [0.6, 0.2, 0.2, 1],
                metallic: 0.02,
                roughness: 0.76,
                isCloth: true,
                centroid: [0.06, 1.2, -0.2],
              },
            ],
            bodyCapsules: [{ a: [0, 0.9, 0], b: [0, 1.4, 0], radius: 0.16 }],
            clothPinTargets: { cloak: [[0, 1.4, -0.2]] },
          },
        }),
        { status: 200 }
      )
    );
    const mesh = await fetchUnifiedSceneMesh({ sceneId: "uscene_1", timeS: 0.8 });
    expect(mesh.parts.length).toBe(1);
    expect(mesh.parts[0].isCloth).toBe(true);
    expect(mesh.clothPinTargets.cloak.length).toBe(1);
  });
});
