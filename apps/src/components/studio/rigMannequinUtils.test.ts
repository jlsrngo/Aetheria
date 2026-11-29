import { describe, expect, it } from "vitest";
import {
  addCustomPointer,
  createDefaultMannequinSpec,
  defaultSkinChainForBone,
  deleteManualPoseAt,
  removeAttachment,
  removeCustomPointer,
  sanitizePointerId,
  screenDeltaToLocalDelta,
  toggleHideMannequinBody,
  upsertAttachment,
  upsertManualPoseDot,
} from "./rigMannequinUtils";

describe("rigMannequinUtils", () => {
  it("adds/removes custom pointers and cascades attachment cleanup", () => {
    let spec = createDefaultMannequinSpec();
    spec = addCustomPointer(spec, "mannequin_1", {
      id: "Topi Karakter!",
      label: "Topi Karakter",
      bone: "Head",
      offset: [0, 0.25, 0],
    });
    expect(spec.actors[0].pointers?.length).toBe(1);
    expect(spec.actors[0].pointers?.[0].id).toBe("topi_karakter");

    spec = upsertAttachment(spec, "mannequin_1", {
      id: "hat_img",
      target: "topi_karakter",
      image: "img/hat.png",
      size: [0.45, 0.35],
      offset: [0, 0, 0],
      billboard: true,
    });
    expect(spec.actors[0].attachments?.length).toBe(1);

    spec = removeCustomPointer(spec, "mannequin_1", "topi_karakter");
    expect(spec.actors[0].pointers?.length).toBe(0);
    expect(spec.actors[0].attachments?.length).toBe(0);
  });

  it("upserts sorted manual pose IK keyframes, updates custom pointer offsets, and toggles mannequin visibility", () => {
    let spec = createDefaultMannequinSpec();
    spec = upsertManualPoseDot(spec, "mannequin_1", 1.5, "HandR", "joint", [0.35, 1.22, 0.12]);
    spec = upsertManualPoseDot(spec, "mannequin_1", 0.5, "HandL", "joint", [-0.32, 0.95, 0.1]);
    expect(spec.actors[0].manual_poses?.map((k) => k.t)).toEqual([0.5, 1.5]);
    expect(spec.actors[0].manual_poses?.[1].hand_r).toEqual([0.35, 1.22, 0.12]);

    spec = deleteManualPoseAt(spec, "mannequin_1", 0.5);
    expect(spec.actors[0].manual_poses?.length).toBe(1);

    spec = toggleHideMannequinBody(spec, "mannequin_1", true);
    expect(spec.actors[0].hide_mannequin_body).toBe(true);

    spec = upsertAttachment(spec, "mannequin_1", {
      id: "head_sprite",
      target: "Head",
      image: "img/head.png",
      size: [0.5, 0.5],
      offset: [0, 0, 0],
      billboard: true,
    });
    spec = removeAttachment(spec, "mannequin_1", "head_sprite");
    expect(spec.actors[0].attachments?.length).toBe(0);

    const [dx, dy] = screenDeltaToLocalDelta(0.1, -0.1, 3.0);
    expect(dx).toBeGreaterThan(0);
    expect(dy).toBeGreaterThan(0);
    expect(sanitizePointerId("  Slot Pedang #1 ")).toBe("slot_pedang_1");
    expect(defaultSkinChainForBone("UpperArmR")).toEqual(["UpperArmR", "ForeArmR"]);
    expect(defaultSkinChainForBone("SpineUpper")).toEqual(["Pelvis", "SpineLower", "SpineUpper"]);
    expect(defaultSkinChainForBone("Head")).toBeUndefined();
  });
});
