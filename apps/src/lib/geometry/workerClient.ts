import {
  evalPipe,
  exportMesh,
  loadForma,
  type FormaDialect,
  type FormaExportFormat,
  type FormaFeaturesResult,
  type FormaKernelProfile,
  type FormaObservation,
  type FormaUnit,
  type FormaVerifyQualityReport,
  type WasmSource,
} from "./edge.mjs";

export const DEFAULT_FORMA_WASM_URL = "/wasm/geometry.wasm";

/** Evaluates Forma-Pipe or Compact script directly via the bundled browser WebAssembly core. */
export async function evalFormaInBrowser(
  code: string,
  options: {
    wasm?: WasmSource;
    dialect?: FormaDialect;
    strict?: boolean;
    unit?: FormaUnit | string;
    profile?: FormaKernelProfile;
  } = {},
): Promise<FormaObservation> {
  return evalPipe(code, {
    wasm: options.wasm ?? DEFAULT_FORMA_WASM_URL,
    dialect: options.dialect,
    strict: options.strict,
    unit: options.unit,
    profile: options.profile ?? "enhanced",
  });
}

/** Exports `.glb`, `.step`, `.3mf`, `.stl`, `.obj`, `.svg`, or `.png` directly in browser WASM. */
export async function exportFormaInBrowser(
  code: string,
  format: FormaExportFormat,
  options: {
    wasm?: WasmSource;
    dialect?: FormaDialect;
    unit?: FormaUnit | string;
    profile?: FormaKernelProfile;
    scene?: boolean;
    size?: number;
    view?: "quad" | "front" | "back" | "right" | "left" | "top" | "iso";
  } = {},
): Promise<Uint8Array> {
  return exportMesh(code, format, {
    wasm: options.wasm ?? DEFAULT_FORMA_WASM_URL,
    dialect: options.dialect,
    unit: options.unit,
    profile: options.profile ?? "enhanced",
    scene: options.scene,
    size: options.size,
    view: options.view,
  });
}

/** Extracts semantic planar/cylindrical/wall-thickness features from a Forma part in browser WASM. */
export async function extractFormaFeaturesInBrowser(
  code: string,
  options: {
    wasm?: WasmSource;
    part?: string;
    dialect?: FormaDialect;
    unit?: FormaUnit | string;
    profile?: FormaKernelProfile;
  } = {},
): Promise<FormaFeaturesResult> {
  const engine = await loadForma(options.wasm ?? DEFAULT_FORMA_WASM_URL);
  const session = engine.createSession();
  try {
    session.eval(code, {
      dialect: options.dialect,
      unit: options.unit,
      profile: options.profile ?? "enhanced",
    });
    return session.features(options.part);
  } finally {
    session.free();
  }
}

/** Audits Z-sliceability and 128x128 UV layout for a Forma part directly in browser WASM. */
export async function verifyFormaQualityInBrowser(
  code: string,
  options: {
    wasm?: WasmSource;
    part?: string;
    layers?: number;
    dialect?: FormaDialect;
    unit?: FormaUnit | string;
    profile?: FormaKernelProfile;
  } = {},
): Promise<FormaVerifyQualityReport> {
  const engine = await loadForma(options.wasm ?? DEFAULT_FORMA_WASM_URL);
  const session = engine.createSession();
  try {
    session.eval(code, {
      dialect: options.dialect,
      unit: options.unit,
      profile: options.profile ?? "enhanced",
    });
    return session.verifyQuality(options.part ?? "", options.layers ?? 16);
  } finally {
    session.free();
  }
}
