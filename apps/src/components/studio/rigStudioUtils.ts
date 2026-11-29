export interface RigCharacterPreset {
  id: string;
  label: string;
  description: string;
  hairStyle: string;
  defaultGlasses: boolean;
  shirtHex: string;
  pantsHex: string;
  hairHex: string;
}

export interface RigStagePreset {
  id: string;
  label: string;
}

export interface RigTimelineBeat {
  t: [number, number];
  actor: string;
  base: string;
  upper?: string | null;
  upper_weight?: number | null;
  yaw?: number | null;
  yaw_to?: number | null;
  move_to?: [number, number, number] | null;
  path_points?: Array<[number, number, number]> | null;
  orient_to_path?: boolean | null;
  target_prop?: string | null;
  expr?: string | null;
  speaking?: boolean | null;
}

export interface RigPointerSpec {
  id: string;
  label?: string | null;
  bone: string;
  offset: [number, number, number];
  color?: string | null;
}

export interface RigAttachmentSpec {
  id: string;
  target: string;
  image: string;
  size: [number, number];
  offset: [number, number, number];
  billboard: boolean;
  rotation_deg?: number;
  skin_bones?: string[];
}

export interface ManualPoseKeyframe {
  t: number;
  pelvis?: [number, number, number] | null;
  head_euler_deg?: [number, number, number] | null;
  hand_l?: [number, number, number] | null;
  hand_r?: [number, number, number] | null;
  foot_l?: [number, number, number] | null;
  foot_r?: [number, number, number] | null;
  spine_euler_deg?: [number, number, number] | null;
  ease?: string | null;
  bezier?: [number, number, number, number] | null;
}

export interface ProjectedJointDot {
  id: string;
  label: string;
  kind: "joint" | "pointer";
  bone: string;
  screen: [number, number];
  localPos: [number, number, number];
  worldPos: [number, number, number];
  draggable: boolean;
  color: string;
}

export interface ProjectedActorRig {
  actorId: string;
  preset: string;
  dots: ProjectedJointDot[];
  edges: Array<[string, string]>;
}

export interface RigActorSpec {
  id: string;
  preset: string;
  start_pos?: [number, number, number];
  start_yaw?: number;
  scale?: number;
  style_override?: Record<string, unknown> | null;
  hide_mannequin_body?: boolean;
  pointers?: RigPointerSpec[];
  attachments?: RigAttachmentSpec[];
  manual_poses?: ManualPoseKeyframe[];
  sprite_clips?: Record<string, string>;
  model_path?: string | null;
  model_animation?: string | null;
}

export interface RigFilmSpec {
  version: number;
  mode: string;
  width: number;
  height: number;
  fps: number;
  anime_stepped_fps?: number | null;
  stage: {
    preset?: string | null;
    backdrop_25d?: string | null;
    props?: Array<{
      id: string;
      kind: string;
      pos?: [number, number, number];
      yaw?: number;
      scale?: number;
      seat_height?: number | null;
    }>;
  };
  actors: RigActorSpec[];
  timeline: RigTimelineBeat[];
  camera: Array<Record<string, unknown>>;
}

export interface RigPresetsPayload {
  characters: RigCharacterPreset[];
  expressions: string[];
  stages: RigStagePreset[];
  actionsBase: string[];
  actionsUpper: string[];
  demoSpec: RigFilmSpec;
}

export interface RigRenderResult {
  outputPath: string;
  width: number;
  height: number;
  fps: number;
  totalFrames: number;
  durationSec: number;
  renderMs: number;
  msPerFrame: number;
  adapter: string;
  encoder: string;
}

export function computeRigDuration(spec: RigFilmSpec): number {
  let maxT = 0;
  for (const beat of spec.timeline) {
    if (beat.t[1] > maxT) maxT = beat.t[1];
  }
  return Math.max(0.5, maxT);
}

export function clampRigTime(t: number, duration: number): number {
  if (!Number.isFinite(t)) return 0;
  return Math.max(0, Math.min(Math.max(0.5, duration), Number(t.toFixed(2))));
}

export function formatRigTimecode(tSec: number, fps: number): string {
  const safeT = Math.max(0, Number.isFinite(tSec) ? tSec : 0);
  const safeFps = Math.max(1, Math.round(fps || 24));
  const whole = Math.floor(safeT);
  const frame = Math.floor((safeT - whole) * safeFps);
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}:${String(frame).padStart(2, "0")}`;
}

export type RigAspectPreset = "9:16" | "16:9";

export interface SpriteIngestManifest {
  schema: string;
  name: string;
  mode: string;
  fps: number;
  width: number;
  height: number;
  loopSeamScore: number;
  keyColorHex: string;
  frames: string[];
}

export interface SpriteIngestResponse {
  manifest: SpriteIngestManifest;
  manifestPath: string;
  reviewSheetPath: string;
}

export function resolveRigCanvasDimensions(aspect: RigAspectPreset): {
  renderWidth: number;
  renderHeight: number;
  previewWidth: number;
  previewHeight: number;
} {
  if (aspect === "9:16") {
    return { renderWidth: 1080, renderHeight: 1920, previewWidth: 360, previewHeight: 640 };
  }
  return { renderWidth: 1280, renderHeight: 720, previewWidth: 640, previewHeight: 360 };
}

export function applyQuickRigOverrides(
  baseSpec: RigFilmSpec,
  overrides: {
    characterPreset: string;
    stagePreset: string;
    expression: string;
    mode: "3d-stickman" | "2.5d-ghibli";
    aspect?: RigAspectPreset;
    animeOnTwos?: boolean;
    modelPath?: string;
    modelAnimation?: string;
    spriteClipDir?: string;
  }
): RigFilmSpec {
  const dims = overrides.aspect ? resolveRigCanvasDimensions(overrides.aspect) : null;
  const trimmedModel = overrides.modelPath?.trim() || "";
  const trimmedAnim = overrides.modelAnimation?.trim() || "";
  const trimmedSprite = overrides.spriteClipDir?.trim() || "";

  const actors = baseSpec.actors.map((actor, idx) => {
    if (idx !== 0) return { ...actor };
    const changedPreset = overrides.characterPreset !== actor.preset;
    return {
      ...actor,
      preset: overrides.characterPreset,
      style_override: changedPreset ? undefined : actor.style_override,
      model_path: trimmedModel ? trimmedModel : undefined,
      model_animation: trimmedModel && trimmedAnim ? trimmedAnim : undefined,
      sprite_clips: trimmedSprite
        ? { idle: trimmedSprite, walk: trimmedSprite, run: trimmedSprite }
        : undefined,
    };
  });
  const timeline = baseSpec.timeline.map((beat) => ({
    ...beat,
    expr: overrides.expression || beat.expr,
  }));
  const camera =
    overrides.aspect === "9:16"
      ? baseSpec.camera.map((c) => ({
          ...c,
          dist: typeof c.dist === "number" ? Number((c.dist * 0.92).toFixed(2)) : c.dist,
          fov: typeof c.fov === "number" ? Math.max(42, c.fov) : 44,
        }))
      : baseSpec.camera;

  return {
    ...baseSpec,
    mode: overrides.mode,
    width: dims ? dims.renderWidth : baseSpec.width,
    height: dims ? dims.renderHeight : baseSpec.height,
    anime_stepped_fps: overrides.animeOnTwos ? 12 : undefined,
    stage: {
      ...baseSpec.stage,
      preset: overrides.stagePreset,
    },
    actors,
    timeline,
    camera,
  };
}
