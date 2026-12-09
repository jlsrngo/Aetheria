/// <reference lib="webworker" />
import {
  evalPipe,
  exportMesh,
  loadForma,
  type FormaDialect,
  type FormaExportFormat,
  type FormaFeaturesResult,
  type FormaKernelProfile,
  type FormaObservation,
  type FormaSession,
  type FormaVerifyQualityReport,
  type WasmSource,
} from "./edge.mjs";

export type FormaWorkerRequest =
  | {
      id: number;
      op: "eval";
      code: string;
      dialect?: FormaDialect;
      strict?: boolean;
      profile?: FormaKernelProfile;
      wasmUrl?: WasmSource;
    }
  | {
      id: number;
      op: "export";
      code: string;
      format: FormaExportFormat;
      dialect?: FormaDialect;
      profile?: FormaKernelProfile;
      scene?: boolean;
      size?: number;
      view?: "quad" | "front" | "back" | "right" | "left" | "top" | "iso";
      wasmUrl?: WasmSource;
    }
  | {
      id: number;
      op: "features";
      code: string;
      part?: string;
      dialect?: FormaDialect;
      profile?: FormaKernelProfile;
      wasmUrl?: WasmSource;
    }
  | {
      id: number;
      op: "verifyQuality";
      code: string;
      part?: string;
      layers?: number;
      dialect?: FormaDialect;
      profile?: FormaKernelProfile;
      wasmUrl?: WasmSource;
    };

export type FormaWorkerResponse =
  | {
      id: number;
      ok: true;
      observation?: FormaObservation;
      bytes?: Uint8Array;
      features?: FormaFeaturesResult;
      quality?: FormaVerifyQualityReport;
    }
  | {
      id: number;
      ok: false;
      error: string;
    };

export async function handleFormaWorkerRequest(
  req: FormaWorkerRequest,
): Promise<FormaWorkerResponse> {
  try {
    const wasmSource: WasmSource = req.wasmUrl ?? "/wasm/geometry.wasm";
    const profile: FormaKernelProfile = req.profile ?? "enhanced";
    if (req.op === "eval") {
      const observation = await evalPipe(req.code, {
        wasm: wasmSource,
        dialect: req.dialect,
        strict: req.strict,
        profile,
      });
      return { id: req.id, ok: true, observation };
    }
    if (req.op === "export") {
      const bytes = await exportMesh(req.code, req.format, {
        wasm: wasmSource,
        dialect: req.dialect,
        profile,
        scene: req.scene,
        size: req.size,
        view: req.view,
      });
      return { id: req.id, ok: true, bytes };
    }
    const engine = await loadForma(wasmSource);
    const session: FormaSession = engine.createSession();
    try {
      session.setProfile(profile);
      session.eval(req.code, { dialect: req.dialect, strict: true });
      if (req.op === "verifyQuality") {
        const quality = session.verifyQuality(req.part ?? "", req.layers ?? 16);
        return { id: req.id, ok: true, quality };
      }
      const features = session.features(req.part);
      return { id: req.id, ok: true, features };
    } finally {
      session.free();
    }
  } catch (err: unknown) {
    const msg = err instanceof Error ? err.message : String(err);
    return { id: req.id, ok: false, error: msg };
  }
}

if (typeof self !== "undefined" && typeof self.addEventListener === "function") {
  self.addEventListener("message", (ev: MessageEvent<FormaWorkerRequest>) => {
    const req = ev.data;
    void handleFormaWorkerRequest(req).then((res) => {
      if (res.ok && res.bytes) {
        self.postMessage(res, [res.bytes.buffer]);
      } else {
        self.postMessage(res);
      }
    });
  });
}
