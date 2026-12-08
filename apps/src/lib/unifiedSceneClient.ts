/**
 * Typed Studio client for Aetheria's Unified 3D Character Engine (`/api/studio/unified/*`).
 *
 * Connects Studio's Viewport, Timeline, Entity/Material/Provenance Inspector, Export UI,
 * and `TinyNedoClothAdapter` (`AT-11` & `AT-12`) to the authoritative Rust `UnifiedScene`.
 */

import { API_BASE, activeDirectory, apiFetch } from "./api";
import {
  TinyNedoClothAdapter,
  type ClothBindingSpec,
  type SoftBodyFrameState,
} from "./physics/tinyNedoAdapter";

export type CharacterActionKind =
  | "idle"
  | "walk"
  | "run"
  | "turn"
  | "look_at"
  | "look_around"
  | "raise_hand"
  | "bend"
  | "squat"
  | "stop";

export interface CharacterActionStep {
  action: CharacterActionKind;
  start: number;
  end: number;
  speed?: number;
  direction?: [number, number, number];
  targetDirection?: [number, number, number];
}

export interface CharacterActionSequence {
  actor: string;
  duration: number;
  sequence: CharacterActionStep[];
}

export interface BoneKeyframe {
  bone: string;
  timeS: number;
  rotationDeg: [number, number, number];
  positionOffset?: [number, number, number];
  ease?: string;
}

export interface ConditioningProvenance {
  entityId: string;
  sourceRevision: number;
  outputRevision: number;
  operation: string;
  inputVerts: number;
  outputVerts: number;
  inputFaces: number;
  outputFaces: number;
  preservedUvs: boolean;
  preservedMaterials: boolean;
  preservedTags: boolean;
  watertight: boolean;
}

export interface UnifiedEntitySummary {
  id: string;
  partType: string;
  parent: string | null;
  rigGroup: string | null;
  meshRevision: number;
  conditioningProvenance: ConditioningProvenance | null;
  boundsMin: [number, number, number];
  boundsMax: [number, number, number];
  hasBakedMaterial: boolean;
  baseColor?: [number, number, number, number];
  metallic?: number;
  roughness?: number;
}

export interface UnifiedPickResponse {
  entityId: string | null;
  hitPoint: [number, number, number] | null;
  distance: number | null;
}

export interface UnifiedMaterialEdit {
  baseColor?: [number, number, number];
  metallic?: number;
  roughness?: number;
  preset?: string;
}

export interface UnifiedEditResponse {
  sceneId: string;
  durationSec: number;
  entities: UnifiedEntitySummary[];
  clothBindings?: RawClothBindingSpec[];
  bakedMaterialCount: number;
  motionFrameCount: number;
  ragdollEnabled?: boolean;
  ragdollBodyCount?: number;
  boneKeyframes?: BoneKeyframe[];
  motionPhaseTags?: string[];
}

export interface RigHygieneReport {
  passed: boolean;
  boneCount: number;
  bindingCount: number;
  nonUnitWeightVertices: number;
  errorCount: number;
  warningCount: number;
  issues: string[];
}

export interface BodyCapsuleSummary {
  a: [number, number, number];
  b: [number, number, number];
  radius: number;
}

export interface RawClothBindingSpec {
  entityId: string;
  parentBone: string;
  pinnedVertices: number[];
  gravity: [number, number, number];
  damping: number;
  stiffness: number;
  restPositionsYup?: [number, number, number][];
  indices?: number[];
}

export interface UnifiedBuildResponse {
  sceneId: string;
  objectId: string;
  durationSec: number;
  sequence?: CharacterActionSequence;
  entities: UnifiedEntitySummary[];
  rigHygiene: RigHygieneReport;
  clothBindings: RawClothBindingSpec[];
  bakedMaterialCount: number;
  motionFrameCount: number;
  ragdollEnabled?: boolean;
  ragdollBodyCount?: number;
  boneKeyframes?: BoneKeyframe[];
  motionPhaseTags?: string[];
}

export interface BonePoseSummary {
  head: [number, number, number];
  tail: [number, number, number];
}

export interface UnifiedEvaluateResponse {
  sceneId: string;
  timeS: number;
  motionAppliedBones: string[];
  bonePoses: Record<string, BonePoseSummary>;
  partCount: number;
  groundState: string;
  footY: number;
  clothMaxDisplacement: number;
  clothBindings: RawClothBindingSpec[];
  bodyCapsules?: BodyCapsuleSummary[];
  ragdollEnabled?: boolean;
}

export type UnifiedRenderBackend = "webgl2" | "wgpu" | "jolteon";

export interface UnifiedMeshPartSnapshot {
  id: string;
  positions: number[];
  normals: number[];
  indices: number[];
  baseColor: [number, number, number, number];
  metallic: number;
  roughness: number;
  isCloth: boolean;
  centroid: [number, number, number];
}

export interface UnifiedMeshResponse {
  sceneId: string;
  timeS: number;
  parts: UnifiedMeshPartSnapshot[];
  bodyCapsules: BodyCapsuleSummary[];
  clothPinTargets: Record<string, [number, number, number][]>;
}

export interface UnifiedRenderResponse {
  sceneId: string;
  timeS: number;
  width: number;
  height: number;
  backend: string;
  pngBase64: string;
  backendSummary: string | null;
  renderMs: number;
}

export interface UnifiedExportResponse {
  sceneId: string;
  format: string;
  byteLength: number;
  meshCount: number;
  primitiveCount: number;
  validated: boolean;
  savedPath: string | null;
  glbBase64: string | null;
}

export const DEFAULT_CHARACTER_ACTIONS: CharacterActionSequence = {
  actor: "hero_character",
  duration: 4.0,
  sequence: [
    { action: "idle", start: 0.0, end: 0.6 },
    { action: "walk", start: 0.6, end: 2.0, speed: 1.15, direction: [0, 1, 0] },
    { action: "stop", start: 2.0, end: 2.5 },
    { action: "look_at", start: 2.5, end: 3.2, targetDirection: [1, 0, 0.25] },
    { action: "raise_hand", start: 3.2, end: 4.0 },
  ],
};

export function clampUnifiedTime(timeS: number, durationSec: number): number {
  const dur = Math.max(0.1, Number.isFinite(durationSec) ? durationSec : 4.0);
  if (!Number.isFinite(timeS)) return 0;
  return Math.max(0, Math.min(dur, timeS));
}

export function formatUnifiedTimecode(timeS: number, fps = 30): string {
  const safeT = Math.max(0, Number.isFinite(timeS) ? timeS : 0);
  const wholeSec = Math.floor(safeT);
  const mins = Math.floor(wholeSec / 60);
  const secs = wholeSec % 60;
  const frame = Math.floor((safeT - wholeSec) * Math.max(1, fps));
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}.${String(frame).padStart(2, "0")}`;
}

export function stepUnifiedFrame(
  timeS: number,
  deltaFrames: number,
  durationSec: number,
  fps = 30
): number {
  const safeFps = Math.max(1, fps);
  const curFrame = Math.round(clampUnifiedTime(timeS, durationSec) * safeFps);
  const maxFrame = Math.max(1, Math.round(Math.max(0.1, durationSec) * safeFps));
  const nextFrame = Math.max(0, Math.min(maxFrame, curFrame + deltaFrames));
  return Number((nextFrame / safeFps).toFixed(4));
}

export function toClothBindingSpec(raw: RawClothBindingSpec): ClothBindingSpec {
  return {
    entityId: raw.entityId,
    parentBone: raw.parentBone,
    pinnedVertices: raw.pinnedVertices,
    gravity: raw.gravity,
    damping: raw.damping,
    stiffness: raw.stiffness,
  };
}

/**
 * Builds a live `TinyNedoClothAdapter` preview solver from a Rust-emitted `ClothBindingSpec`
 * (using WebGPU when available or deterministic CPU XPBD fallback cleanly).
 */
export function createClothPreviewSolver(raw: RawClothBindingSpec): {
  adapter: TinyNedoClothAdapter;
  entityId: string;
  indices: Uint32Array;
  pinnedVertices: number[];
  stepPreview: (
    dt: number,
    windX?: number,
    capsules?: BodyCapsuleSummary[],
    pinTargetsList?: [number, number, number][]
  ) => SoftBodyFrameState;
} {
  const spec = toClothBindingSpec(raw);
  let positions: Float32Array;
  let indices: Uint32Array;
  let pinnedVertices = spec.pinnedVertices;

  if (
    raw.restPositionsYup &&
    raw.restPositionsYup.length >= 3 &&
    raw.indices &&
    raw.indices.length >= 3
  ) {
    // Use authoritative Forma cloth mesh exported directly from Rust UnifiedScene.
    positions = new Float32Array(raw.restPositionsYup.length * 3);
    for (let i = 0; i < raw.restPositionsYup.length; i++) {
      const p = raw.restPositionsYup[i];
      positions[i * 3] = p[0];
      positions[i * 3 + 1] = p[1];
      positions[i * 3 + 2] = p[2];
    }
    indices = new Uint32Array(raw.indices);
    if (pinnedVertices.length === 0) {
      pinnedVertices = [0];
    }
  } else {
    // Fallback procedural cloth grid only when caller omits Forma mesh geometry.
    const cols = 4;
    const rows = 5;
    positions = new Float32Array(cols * rows * 3);
    const idxList: number[] = [];
    const topPins: number[] = [];
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const idx = r * cols + c;
        positions[idx * 3] = (c / (cols - 1) - 0.5) * 0.44;
        positions[idx * 3 + 1] = 1.38 - (r / (rows - 1)) * 0.68;
        positions[idx * 3 + 2] = -0.22;
        if (r === 0) topPins.push(idx);
      }
    }
    for (let r = 0; r < rows - 1; r++) {
      for (let c = 0; c < cols - 1; c++) {
        const a = r * cols + c;
        const b = a + 1;
        const d = (r + 1) * cols + c;
        const e = d + 1;
        idxList.push(a, d, b, b, d, e);
      }
    }
    indices = new Uint32Array(idxList);
    pinnedVertices = topPins;
  }

  const adapter = new TinyNedoClothAdapter(
    { ...spec, pinnedVertices },
    positions,
    indices
  );
  return {
    adapter,
    entityId: spec.entityId,
    indices,
    pinnedVertices,
    stepPreview: (
      dt: number,
      windX = 0.0,
      capsules?: BodyCapsuleSummary[],
      pinTargetsList?: [number, number, number][]
    ) => {
      let pinMap: Map<number, [number, number, number]> | undefined;
      if (pinTargetsList && pinTargetsList.length > 0) {
        pinMap = new Map<number, [number, number, number]>();
        const count = Math.min(pinnedVertices.length, pinTargetsList.length);
        for (let i = 0; i < count; i++) {
          pinMap.set(pinnedVertices[i], pinTargetsList[i]);
        }
      }
      return adapter.step(
        dt,
        pinMap,
        capsules && capsules.length > 0
          ? capsules
          : [{ a: [0, 0.9, 0], b: [0, 1.4, 0], radius: 0.16 }],
        [windX, 0, -0.35]
      );
    },
  };
}

async function unwrapEnvelope<T>(res: Response): Promise<T> {
  const body = (await res.json()) as { success?: boolean; data?: T; error?: string };
  if (!res.ok || !body.success || !body.data) {
    throw new Error(body.error || `HTTP ${res.status}`);
  }
  return body.data;
}

export async function buildUnifiedScene(opts?: {
  objectId?: string;
  prompt?: string;
  constructionIr?: Record<string, unknown>;
  materialDoc?: string;
  conditionTorso?: boolean;
  bakeMaterials?: boolean;
  sequence?: CharacterActionSequence;
}): Promise<UnifiedBuildResponse> {
  const res = await apiFetch(`${API_BASE}/studio/unified/build`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      objectId: opts?.objectId ?? "hero_character",
      prompt: opts?.prompt,
      constructionIr: opts?.constructionIr,
      materialDoc: opts?.materialDoc,
      conditionTorso: opts?.conditionTorso ?? true,
      bakeMaterials: opts?.bakeMaterials ?? true,
      sequence: opts?.sequence ?? (opts?.prompt ? undefined : DEFAULT_CHARACTER_ACTIONS),
    }),
  });
  return unwrapEnvelope<UnifiedBuildResponse>(res);
}

export async function evaluateUnifiedScene(opts: {
  sceneId: string;
  timeS: number;
  stepPhysics?: boolean;
  stepCloth?: boolean;
  horizontalVel?: [number, number, number];
}): Promise<UnifiedEvaluateResponse> {
  const res = await apiFetch(`${API_BASE}/studio/unified/evaluate`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(opts),
  });
  return unwrapEnvelope<UnifiedEvaluateResponse>(res);
}

export async function renderUnifiedSceneFrame(opts: {
  sceneId: string;
  timeS: number;
  width?: number;
  height?: number;
  backend?: "wgpu" | "jolteon";
  pathTraced?: boolean;
  spp?: number;
  cameraOrbitDeg?: number;
  cameraPitchDeg?: number;
  cameraDistance?: number;
  cameraPan?: [number, number];
  transparentBackground?: boolean;
  signal?: AbortSignal;
}): Promise<UnifiedRenderResponse> {
  const { signal, ...payload } = opts;
  const res = await apiFetch(`${API_BASE}/studio/unified/render`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    signal,
    body: JSON.stringify(payload),
  });
  return unwrapEnvelope<UnifiedRenderResponse>(res);
}

export async function fetchUnifiedSceneMesh(opts: {
  sceneId: string;
  timeS: number;
  signal?: AbortSignal;
}): Promise<UnifiedMeshResponse> {
  const { signal, ...payload } = opts;
  const res = await apiFetch(`${API_BASE}/studio/unified/mesh`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    signal,
    body: JSON.stringify(payload),
  });
  return unwrapEnvelope<UnifiedMeshResponse>(res);
}

export async function pickUnifiedSceneEntity(opts: {
  sceneId: string;
  timeS: number;
  u: number;
  v: number;
  aspect?: number;
  cameraOrbitDeg?: number;
  cameraPitchDeg?: number;
  cameraDistance?: number;
  cameraPan?: [number, number];
}): Promise<UnifiedPickResponse> {
  const res = await apiFetch(`${API_BASE}/studio/unified/pick`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(opts),
  });
  return unwrapEnvelope<UnifiedPickResponse>(res);
}

export async function editUnifiedScene(opts: {
  sceneId: string;
  entityId?: string;
  translate?: [number, number, number];
  rotateDeg?: [number, number, number];
  scale?: [number, number, number];
  material?: UnifiedMaterialEdit;
  sequence?: CharacterActionSequence;
  boneKeyframes?: BoneKeyframe[];
  ragdollEnabled?: boolean;
  rebakeMaterial?: boolean;
}): Promise<UnifiedEditResponse> {
  const res = await apiFetch(`${API_BASE}/studio/unified/edit`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(opts),
  });
  return unwrapEnvelope<UnifiedEditResponse>(res);
}

export async function exportUnifiedSceneGlb(opts: {
  sceneId: string;
  format?: "glb" | "posed_glb";
  timeS?: number;
  outputPath?: string;
}): Promise<UnifiedExportResponse> {
  const ws = activeDirectory();
  const res = await apiFetch(`${API_BASE}/studio/unified/export`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      sceneId: opts.sceneId,
      format: opts.format ?? "glb",
      timeS: opts.timeS ?? 0,
      workspaceDir: ws || undefined,
      outputPath: opts.outputPath,
    }),
  });
  return unwrapEnvelope<UnifiedExportResponse>(res);
}
