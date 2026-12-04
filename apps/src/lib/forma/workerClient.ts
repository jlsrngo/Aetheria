import {
  evalPipe,
  exportMesh,
  loadForma,
  type FormaDialect,
  type FormaExportFormat,
  type FormaFeaturesResult,
  type FormaObservation,
  type WasmSource,
} from "./edge.mjs";

export const DEFAULT_FORMA_WASM_URL = "/wasm/forma.wasm";

/** Evaluates Forma-Pipe or Compact script directly via the bundled browser WebAssembly core. */
export async function evalFormaInBrowser(
  code: string,
  options: { wasm?: WasmSource; dialect?: FormaDialect; strict?: boolean } = {},
): Promise<FormaObservation> {
  return evalPipe(code, {
    wasm: options.wasm ?? DEFAULT_FORMA_WASM_URL,
    dialect: options.dialect,
    strict: options.strict,
  });
}

/** Exports `.glb`, `.step`, `.3mf`, `.stl`, `.obj`, `.svg`, or `.png` directly in browser WASM. */
export async function exportFormaInBrowser(
  code: string,
  format: FormaExportFormat,
  options: {
    wasm?: WasmSource;
    dialect?: FormaDialect;
    scene?: boolean;
    size?: number;
    view?: "quad" | "front" | "back" | "right" | "left" | "top" | "iso";
  } = {},
): Promise<Uint8Array> {
  return exportMesh(code, format, {
    wasm: options.wasm ?? DEFAULT_FORMA_WASM_URL,
    dialect: options.dialect,
    scene: options.scene,
    size: options.size,
    view: options.view,
  });
}

/** Extracts semantic planar/cylindrical/wall-thickness features from a Forma part in browser WASM. */
export async function extractFormaFeaturesInBrowser(
  code: string,
  options: { wasm?: WasmSource; part?: string; dialect?: FormaDialect } = {},
): Promise<FormaFeaturesResult> {
  const engine = await loadForma(options.wasm ?? DEFAULT_FORMA_WASM_URL);
  const session = engine.createSession();
  try {
    session.eval(code, { dialect: options.dialect });
    return session.features(options.part);
  } finally {
    session.free();
  }
}
