import type {
  ManualPoseKeyframe,
  RigAttachmentSpec,
  RigFilmSpec,
  RigPointerSpec,
} from "./rigStudioUtils";

export const MANNEQUIN_BONE_OPTIONS: ReadonlyArray<{ id: string; label: string }> = [
  { id: "Head", label: "Kepala (Head)" },
  { id: "SpineUpper", label: "Dada (SpineUpper)" },
  { id: "Pelvis", label: "Pinggul (Pelvis)" },
  { id: "UpperArmL", label: "Lengan Atas Kiri" },
  { id: "ForeArmL", label: "Lengan Bawah Kiri" },
  { id: "HandL", label: "Tangan Kiri (HandL)" },
  { id: "UpperArmR", label: "Lengan Atas Kanan" },
  { id: "ForeArmR", label: "Lengan Bawah Kanan" },
  { id: "HandR", label: "Tangan Kanan (HandR)" },
  { id: "ThighL", label: "Paha Kiri" },
  { id: "ShinL", label: "Betis Kiri" },
  { id: "FootL", label: "Kaki Kiri (FootL)" },
  { id: "ThighR", label: "Paha Kanan" },
  { id: "ShinR", label: "Betis Kanan" },
  { id: "FootR", label: "Kaki Kanan (FootR)" },
];

export function createDefaultMannequinSpec(): RigFilmSpec {
  return {
    version: 1,
    mode: "3d-stickman",
    width: 1280,
    height: 720,
    fps: 24,
    stage: {
      preset: "studio_putih",
      props: [],
    },
    actors: [
      {
        id: "mannequin_1",
        preset: "mannequin",
        start_pos: [0, 0, 0],
        start_yaw: 0,
        scale: 1.0,
        hide_mannequin_body: false,
        pointers: [],
        attachments: [],
        manual_poses: [],
      },
    ],
    timeline: [
      {
        t: [0, 6.0],
        actor: "mannequin_1",
        base: "idle",
        yaw: 0,
        yaw_to: 0,
        expr: "netral",
      },
    ],
    camera: [
      {
        t: [0, 6.0],
        mode: "static_track",
        target: "mannequin_1",
        dist: 3.1,
        height: 0.15,
        fov: 38,
      },
    ],
  };
}

export function sanitizePointerId(raw: string): string {
  const slug = raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return slug || `ptr_${Date.now() % 10000}`;
}

/** Converts normalized screen drag delta (du right, dv down) to actor-local meter delta (dx right, dy up). */
export function screenDeltaToLocalDelta(
  du: number,
  dv: number,
  cameraDist = 3.1
): [number, number] {
  const worldSpanY = Math.max(1.2, cameraDist * 0.68);
  const worldSpanX = worldSpanY * (16 / 9);
  return [Number((du * worldSpanX).toFixed(3)), Number((-dv * worldSpanY).toFixed(3))];
}

function roundVec3(v: [number, number, number]): [number, number, number] {
  return [
    Number(v[0].toFixed(3)),
    Number(v[1].toFixed(3)),
    Number(v[2].toFixed(3)),
  ];
}

export function upsertManualPoseDot(
  spec: RigFilmSpec,
  actorId: string,
  tSec: number,
  dotId: string,
  kind: "joint" | "pointer",
  nextLocalPos: [number, number, number],
  dragDeltaLocal?: [number, number]
): RigFilmSpec {
  const snapT = Number(Math.max(0, tSec).toFixed(2));
  const actors = spec.actors.map((actor) => {
    if (actor.id !== actorId) return actor;

    if (kind === "pointer") {
      const [dx, dy] = dragDeltaLocal ?? [0, 0];
      const pointers = (actor.pointers ?? []).map((p) =>
        p.id === dotId
          ? {
              ...p,
              offset: roundVec3([p.offset[0] + dx, p.offset[1] + dy, p.offset[2]]),
            }
          : p
      );
      return { ...actor, pointers };
    }

    const existing = [...(actor.manual_poses ?? [])];
    const idx = existing.findIndex((k) => Math.abs(k.t - snapT) < 0.04);
    const baseKf: ManualPoseKeyframe = idx >= 0 ? { ...existing[idx] } : { t: snapT };
    const pos = roundVec3(nextLocalPos);

    if (dotId === "HandL") {
      baseKf.hand_l = pos;
    } else if (dotId === "HandR") {
      baseKf.hand_r = pos;
    } else if (dotId === "FootL") {
      baseKf.foot_l = [pos[0], Math.max(0.055, pos[1]), pos[2]];
    } else if (dotId === "FootR") {
      baseKf.foot_r = [pos[0], Math.max(0.055, pos[1]), pos[2]];
    } else if (dotId === "Pelvis") {
      const [dx, dy] = dragDeltaLocal ?? [0, 0];
      const cur = baseKf.pelvis ?? [0, 0, 0];
      baseKf.pelvis = roundVec3([
        Math.max(-0.25, Math.min(0.25, cur[0] + dx)),
        Math.max(-0.32, Math.min(0.28, cur[1] + dy)),
        cur[2],
      ]);
    } else if (dotId === "Head") {
      const [dx, dy] = dragDeltaLocal ?? [0, 0];
      const cur = baseKf.head_euler_deg ?? [0, 0, 0];
      baseKf.head_euler_deg = roundVec3([
        Math.max(-35, Math.min(35, cur[0] - dy * 75)),
        Math.max(-55, Math.min(55, cur[1] + dx * 95)),
        cur[2],
      ]);
    }

    if (idx >= 0) {
      existing[idx] = baseKf;
    } else {
      existing.push(baseKf);
    }
    existing.sort((a, b) => a.t - b.t);
    return { ...actor, manual_poses: existing };
  });
  return { ...spec, actors };
}

export function deleteManualPoseAt(
  spec: RigFilmSpec,
  actorId: string,
  tSec: number
): RigFilmSpec {
  return {
    ...spec,
    actors: spec.actors.map((a) =>
      a.id === actorId
        ? {
            ...a,
            manual_poses: (a.manual_poses ?? []).filter((k) => Math.abs(k.t - tSec) >= 0.04),
          }
        : a
    ),
  };
}

export function addCustomPointer(
  spec: RigFilmSpec,
  actorId: string,
  input: { id: string; label?: string; bone: string; offset?: [number, number, number]; color?: string }
): RigFilmSpec {
  const cleanId = sanitizePointerId(input.id);
  const newPtr: RigPointerSpec = {
    id: cleanId,
    label: input.label?.trim() || cleanId,
    bone: input.bone || "Head",
    offset: roundVec3(input.offset ?? [0, 0.22, 0.05]),
    color: input.color || "#a855f7",
  };
  return {
    ...spec,
    actors: spec.actors.map((a) => {
      if (a.id !== actorId) return a;
      const filtered = (a.pointers ?? []).filter((p) => p.id !== cleanId);
      return { ...a, pointers: [...filtered, newPtr] };
    }),
  };
}

export function removeCustomPointer(
  spec: RigFilmSpec,
  actorId: string,
  pointerId: string
): RigFilmSpec {
  return {
    ...spec,
    actors: spec.actors.map((a) =>
      a.id === actorId
        ? {
            ...a,
            pointers: (a.pointers ?? []).filter((p) => p.id !== pointerId),
            attachments: (a.attachments ?? []).filter((att) => att.target !== pointerId),
          }
        : a
    ),
  };
}

export function upsertAttachment(
  spec: RigFilmSpec,
  actorId: string,
  att: RigAttachmentSpec
): RigFilmSpec {
  const cleanId = sanitizePointerId(att.id);
  const item: RigAttachmentSpec = { ...att, id: cleanId };
  return {
    ...spec,
    actors: spec.actors.map((a) => {
      if (a.id !== actorId) return a;
      const filtered = (a.attachments ?? []).filter((x) => x.id !== cleanId);
      return { ...a, attachments: [...filtered, item] };
    }),
  };
}

export function removeAttachment(
  spec: RigFilmSpec,
  actorId: string,
  attachmentId: string
): RigFilmSpec {
  return {
    ...spec,
    actors: spec.actors.map((a) =>
      a.id === actorId
        ? { ...a, attachments: (a.attachments ?? []).filter((x) => x.id !== attachmentId) }
        : a
    ),
  };
}

export function toggleHideMannequinBody(
  spec: RigFilmSpec,
  actorId: string,
  hidden: boolean
): RigFilmSpec {
  return {
    ...spec,
    actors: spec.actors.map((a) =>
      a.id === actorId ? { ...a, hide_mannequin_body: hidden } : a
    ),
  };
}

/** Suggests a natural 2-3 bone LBS skinning chain so attached 2.5D PNG parts flex across joints. */
export function defaultSkinChainForBone(target: string): string[] | undefined {
  switch (target) {
    case "SpineUpper":
    case "Pelvis":
      return ["Pelvis", "SpineLower", "SpineUpper"];
    case "UpperArmL":
    case "ForeArmL":
    case "HandL":
      return ["UpperArmL", "ForeArmL"];
    case "UpperArmR":
    case "ForeArmR":
    case "HandR":
      return ["UpperArmR", "ForeArmR"];
    case "ThighL":
    case "ShinL":
    case "FootL":
      return ["ThighL", "ShinL"];
    case "ThighR":
    case "ShinR":
    case "FootR":
      return ["ThighR", "ShinR"];
    default:
      return undefined;
  }
}
