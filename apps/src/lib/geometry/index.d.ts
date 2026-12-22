export type WasmSource =
  | WebAssembly.Module
  | WebAssembly.Instance
  | FormaEngine
  | ArrayBuffer
  | ArrayBufferView
  | Response
  | URL
  | string
  | Promise<
      | WebAssembly.Module
      | WebAssembly.Instance
      | FormaEngine
      | ArrayBuffer
      | ArrayBufferView
      | Response
      | URL
      | string
    >;

export type FormaDialect =
  | "pipe"
  | "forma-pipe"
  | "sculta-pipe"
  | "a"
  | "default"
  | "compact"
  | "dsl"
  | "forma-dsl"
  | "sculta-dsl"
  | "b";
export type FormaUnit = "m" | "cm" | "mm" | "um" | "in" | "ft";
export type FormaExportFormat = "glb" | "step" | "stp" | "3mf" | "stl" | "obj" | "svg" | "png";
export type FormaView = "quad" | "front" | "back" | "right" | "left" | "top" | "iso";
export type FormaRenderView = FormaView;

export interface FormaSyncStatus {
  rev: number;
  stale_render: boolean;
  stale_export: boolean;
  parts: number;
  last_part: string | null;
  consumed_helpers?: string[];
  text: string;
}

export interface FormaLintFinding {
  severity: "warn" | "info";
  code: string;
  part: string;
  message: string;
}

export interface FormaPartContact {
  a: string;
  b: string;
  kind: "Intersecting" | "FlushContact" | "NearGap" | "Disjoint";
  min_distance: number;
}

export interface FormaLintReport {
  clean: boolean;
  findings: FormaLintFinding[];
  contacts: FormaPartContact[];
  text: string;
  critique: string | null;
}

export interface FormaInvariants {
  verts: number;
  edges: number;
  faces: number;
  tris: number;
  watertight: boolean;
  non_manifold_edges: number;
  boundary_edges: number;
  euler: number;
  genus: number;
  consistent_winding: boolean;
  degenerate_faces: number;
  nan_verts: number;
  components: number;
  signed_volume: number;
  volume: number;
  surface_area: number;
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  size: [number, number, number];
  tags: Record<string, number>;
}

export interface FormaPlanarRegion {
  orientation: string;
  normal: [number, number, number];
  offset: number;
  area: number;
  centroid: [number, number, number];
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  span: [number, number, number];
  face_count: number;
}

export interface FormaCylindricalFeature {
  kind: "bore" | "boss" | string;
  axis_label: string;
  axis: [number, number, number];
  center: [number, number, number];
  radius: number;
  diameter: number;
  height: number;
  arc_deg: number;
  face_count: number;
}

export interface FormaWallThickness {
  min: number;
  median: number;
  samples: number;
}

export interface FormaMeshFeatures {
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  size: [number, number, number];
  center: [number, number, number];
  surface_area: number;
  symmetry: [boolean, boolean, boolean];
  wall_thickness: FormaWallThickness | null;
  planes: FormaPlanarRegion[];
  cylinders: FormaCylindricalFeature[];
}

export interface FormaFeaturesResult {
  part: string;
  unit: FormaUnit | string;
  text: string;
  features: FormaMeshFeatures;
}

export interface FormaObservation {
  ok: boolean;
  elapsed_ms: number;
  parts: Record<string, FormaInvariants>;
  diff: string;
  warnings: string[];
  text: string;
}

export interface LoadFormaOptions {
  fresh?: boolean;
}

export interface SessionEvalOptions {
  dialect?: FormaDialect;
  strict?: boolean;
  unit?: FormaUnit | string;
}

export interface EvalOptions extends SessionEvalOptions {
  wasm?: WasmSource;
}

export interface ExportOptions extends EvalOptions {
  part?: string;
  scene?: boolean;
  size?: number;
  view?: FormaRenderView | string;
}

export interface EngineSpecOptions {
  dialect?: FormaDialect;
  gbnf?: boolean;
}

export interface SpecOptions extends EngineSpecOptions {
  wasm?: WasmSource;
}

export interface TopicOptions {
  wasm?: WasmSource;
}

export interface FormaSliceabilityReport {
  layersTested: number;
  closedLayers: number;
  passed: boolean;
  minLayerArea: number;
  maxLayerArea: number;
}

export interface FormaUvLayoutAudit {
  hasUvs: boolean;
  uvVertCount: number;
  nonFiniteUvs: number;
  oobUvs: number;
  uvAreaSum: number;
  rasterCoverage: number;
  overlapRatio: number;
  clean: boolean;
}

export interface FormaVerifyQualityReport {
  invariants: FormaInvariants;
  sliceability: FormaSliceabilityReport;
  uvAudit: FormaUvLayoutAudit;
}

export interface FormaVerifyResult {
  validLoad: boolean;
  watertight: boolean;
  isVolume: boolean;
  nonManifoldEdges: number;
  degenerateFaces: number;
  nanVerts: number;
  vertices: number;
  faces: number;
  eulerNumber: number;
  components: number;
  volume: number;
  bboxMin: [number, number, number];
  bboxMax: [number, number, number];
  bboxErr: number;
  chamfer: number;
  hausdorff99: number;
  hausdorffMax: number;
  volumetricIou: number;
  normalConsistency: number;
  passed: boolean;
  failReasons: string[];
}

export class FormaSession {
  setUnit(unit: FormaUnit | string): string;
  insertAsset(name: string, bytes: Uint8Array): string;
  eval(code: string, opts?: SessionEvalOptions): FormaObservation;
  inspect(): FormaObservation;
  inspectPart(part: string): string;
  syncStatus(): FormaSyncStatus;
  lint(opts?: { includeRawBox?: boolean }): FormaLintReport;
  tx(action: "checkpoint" | "rollback" | "undo" | "reset", tag?: string): string;
  exportBytes(format: FormaExportFormat, opts?: { part?: string; size?: number; view?: FormaRenderView | string }): Uint8Array;
  exportSceneBytes(format?: FormaExportFormat): Uint8Array;
  exportScenePngBytes(size?: number, view?: FormaView | string): Uint8Array;
  exportViewPngBytes(opts?: {
    part?: string;
    size?: number;
    view?: FormaView | string;
    scene?: boolean;
    markRendered?: boolean;
  }): Uint8Array;
  canMarkRendered(): boolean;
  markRendered(): void;
  exportSceneSvg(): string;
  invariants(part?: string): FormaInvariants;
  features(part?: string): FormaFeaturesResult;
  verifyQuality(part?: string, layers?: number): FormaVerifyQualityReport;
  verifyAgainstRef(refBytes: Uint8Array, ext?: string, part?: string): FormaVerifyResult;
  free(): void;
}

export class FormaEngine {
  constructor(instance: WebAssembly.Instance);
  spec(opts?: EngineSpecOptions): string;
  specTopic(topic: string): string;
  createSession(): FormaSession;
}

export function loadForma(wasmSource?: WasmSource, opts?: LoadFormaOptions): Promise<FormaEngine>;
export function evalPipe(code: string, opts?: EvalOptions): Promise<FormaObservation>;
export function exportMesh(
  code: string,
  format?: FormaExportFormat,
  opts?: ExportOptions
): Promise<Uint8Array>;
export function renderPng(code: string, size?: number, opts?: ExportOptions): Promise<Uint8Array>;
export function drawSvg(code: string, opts?: ExportOptions): Promise<string>;
export function getSpec(opts?: SpecOptions): Promise<string>;
export function getSpecTopic(topic: string, opts?: TopicOptions): Promise<string>;
