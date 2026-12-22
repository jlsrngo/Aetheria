import {
  evalPipe,
  exportMesh,
  loadForma,
  type FormaDialect,
  type FormaExportFormat,
  type FormaFeaturesResult,
  type FormaObservation,
  type FormaUnit,
  type FormaVerifyQualityReport,
  type WasmSource,
} from "./edge.mjs";

export const DEFAULT_FORMA_WASM_URL = "/wasm/geometry.wasm";

export async function evalFormaInBrowser(
  code: string,
  options: {
    wasm?: WasmSource;
    dialect?: FormaDialect;
    strict?: boolean;
    unit?: FormaUnit | string;
  } = {},
): Promise<FormaObservation> {
  return evalPipe(code, {
    wasm: options.wasm ?? DEFAULT_FORMA_WASM_URL,
    dialect: options.dialect,
    strict: options.strict,
    unit: options.unit,
  });
}

export async function exportFormaInBrowser(
  code: string,
  format: FormaExportFormat,
  options: {
    wasm?: WasmSource;
    dialect?: FormaDialect;
    unit?: FormaUnit | string;
    scene?: boolean;
    size?: number;
    view?: "quad" | "front" | "back" | "right" | "left" | "top" | "iso";
  } = {},
): Promise<Uint8Array> {
  return exportMesh(code, format, {
    wasm: options.wasm ?? DEFAULT_FORMA_WASM_URL,
    dialect: options.dialect,
    unit: options.unit,
    scene: options.scene,
    size: options.size,
    view: options.view,
  });
}

export async function extractFormaFeaturesInBrowser(
  code: string,
  options: {
    wasm?: WasmSource;
    part?: string;
    dialect?: FormaDialect;
    unit?: FormaUnit | string;
  } = {},
): Promise<FormaFeaturesResult> {
  const engine = await loadForma(options.wasm ?? DEFAULT_FORMA_WASM_URL);
  const session = engine.createSession();
  try {
    session.eval(code, {
      dialect: options.dialect,
      unit: options.unit,
    });
    return session.features(options.part);
  } finally {
    session.free();
  }
}

export async function verifyFormaQualityInBrowser(
  code: string,
  options: {
    wasm?: WasmSource;
    part?: string;
    layers?: number;
    dialect?: FormaDialect;
    unit?: FormaUnit | string;
  } = {},
): Promise<FormaVerifyQualityReport> {
  const engine = await loadForma(options.wasm ?? DEFAULT_FORMA_WASM_URL);
  const session = engine.createSession();
  try {
    session.eval(code, {
      dialect: options.dialect,
      unit: options.unit,
    });
    return session.verifyQuality(options.part ?? "", options.layers ?? 16);
  } finally {
    session.free();
  }
}
