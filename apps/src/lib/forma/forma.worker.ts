/// <reference lib="webworker" />
import {
  evalPipe,
  exportMesh,
  loadForma,
  type FormaDialect,
  type FormaExportFormat,
  type FormaFeaturesResult,
  type FormaObservation,
  type FormaSession,
} from "./edge.mjs";

export type FormaWorkerRequest =
  | {
      id: number;
      op: "eval";
      code: string;
      dialect?: FormaDialect;
      strict?: boolean;
      wasmUrl?: string;
    }
  | {
      id: number;
      op: "export";
      code: string;
      format: FormaExportFormat;
      dialect?: FormaDialect;
      scene?: boolean;
      size?: number;
      view?: "quad" | "front" | "back" | "right" | "left" | "top" | "iso";
      wasmUrl?: string;
    }
  | {
      id: number;
      op: "features";
      code: string;
      part?: string;
      dialect?: FormaDialect;
      wasmUrl?: string;
    };

export type FormaWorkerResponse =
  | {
      id: number;
      ok: true;
      observation?: FormaObservation;
      bytes?: Uint8Array;
      features?: FormaFeaturesResult;
    }
  | {
      id: number;
      ok: false;
      error: string;
    };

async function runRequest(req: FormaWorkerRequest): Promise<FormaWorkerResponse> {
  const wasmSource = req.wasmUrl ?? "/wasm/forma.wasm";
  if (req.op === "eval") {
    const observation = await evalPipe(req.code, {
      wasm: wasmSource,
      dialect: req.dialect,
      strict: req.strict,
    });
    return { id: req.id, ok: true, observation };
  }
  if (req.op === "export") {
    const bytes = await exportMesh(req.code, req.format, {
      wasm: wasmSource,
      dialect: req.dialect,
      scene: req.scene,
      size: req.size,
      view: req.view,
    });
    return { id: req.id, ok: true, bytes };
  }
  const engine = await loadForma(wasmSource);
  const session: FormaSession = engine.createSession();
  try {
    session.eval(req.code, { dialect: req.dialect });
    const features = session.features(req.part);
    return { id: req.id, ok: true, features };
  } finally {
    session.free();
  }
}

self.addEventListener("message", (ev: MessageEvent<FormaWorkerRequest>) => {
  const req = ev.data;
  void runRequest(req)
    .then((res) => {
      if (res.ok && res.bytes) {
        self.postMessage(res, [res.bytes.buffer]);
      } else {
        self.postMessage(res);
      }
    })
    .catch((err: unknown) => {
      const msg = err instanceof Error ? err.message : String(err);
      self.postMessage({ id: req.id, ok: false, error: msg } satisfies FormaWorkerResponse);
    });
});
