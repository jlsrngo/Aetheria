
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8");

let defaultEnginePromise = null;
let defaultFileLoader = null;
let defaultWasmModule = null;
const moduleEngineCache = new WeakMap();

export function _setDefaultFileLoader(fn) {
  defaultFileLoader = fn;
}

export function _setDefaultWasmModule(mod) {
  defaultWasmModule = mod;
}

function evictEngine(engine) {
  if (engine._evict) {
    engine._evict();
  }
}

function parseDialectCode(dialect) {
  const norm = String(dialect ?? "pipe").trim().toLowerCase();
  if (
    norm === "pipe" ||
    norm === "forma-pipe" ||
    norm === "sculta-pipe" ||
    norm === "a" ||
    norm === "default"
  ) {
    return 0;
  }
  if (
    norm === "compact" ||
    norm === "dsl" ||
    norm === "forma-dsl" ||
    norm === "sculta-dsl" ||
    norm === "b"
  ) {
    return 1;
  }
  throw new Error(`unknown dialect '${dialect}' (use 'pipe' or 'compact')`);
}

function nowMs() {
  return typeof performance !== "undefined" && typeof performance.now === "function"
    ? performance.now()
    : Date.now();
}

export class FormaEngine {
  constructor(instance, onTrap = null) {
    this.exports = instance.exports;
    this.memory = instance.exports.memory;
    this._evict = onTrap;
    this._trapped = false;
  }

  _run(fn) {
    try {
      return fn();
    } catch (err) {
      if (typeof WebAssembly !== "undefined" && err instanceof WebAssembly.RuntimeError) {
        this._trapped = true;
        evictEngine(this);
      }
      throw err;
    }
  }

  _withUtf8(str, fn) {
    return this._withBytes(encoder.encode(str ?? ""), fn);
  }

  _withBytes(bytes, fn) {
    return this._run(() => {
      const buf = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes ?? 0);
      const ptr = this.exports.forma_alloc(buf.length);
      try {
        if (buf.length > 0) {
          new Uint8Array(this.memory.buffer, ptr, buf.length).set(buf);
        }
        return fn(ptr, buf.length);
      } catch (err) {
        if (typeof WebAssembly !== "undefined" && err instanceof WebAssembly.RuntimeError) {
          this._trapped = true;
        }
        throw err;
      } finally {
        if (!this._trapped) {
          this.exports.forma_dealloc(ptr, buf.length);
        }
      }
    });
  }

  _readResultBytes() {
    return this._run(() => {
      const ptr = this.exports.forma_result_ptr();
      const len = this.exports.forma_result_len();
      const isErr = this.exports.forma_result_is_err() !== 0;
      const copy = new Uint8Array(this.memory.buffer, ptr, len).slice();
      if (isErr) {
        throw new Error(decoder.decode(copy));
      }
      return copy;
    });
  }

  _readResultString() {
    return decoder.decode(this._readResultBytes());
  }

  spec({ dialect = "pipe", gbnf = false } = {}) {
    return this._run(() => {
      const d = parseDialectCode(dialect);
      this.exports.forma_spec(d, gbnf ? 1 : 0);
      return this._readResultString();
    });
  }

  specTopic(topic) {
    return this._withUtf8(topic, (ptr, len) => {
      this.exports.forma_spec_topic(ptr, len);
      return this._readResultString();
    });
  }

  createSession() {
    const id = this._run(() => this.exports.forma_session_new());
    return new FormaSession(this, id);
  }
}

export class FormaSession {
  constructor(engine, id) {
    this._engine = engine;
    this._id = id;
    this._freed = false;
  }

  _checkOpen() {
    if (this._freed) {
      throw new Error("FormaSession has been freed");
    }
  }

  setUnit(unit) {
    this._checkOpen();
    return this._engine._withUtf8(String(unit), (up, ul) => {
      this._engine.exports.forma_session_set_unit(this._id, up, ul);
      return this._engine._readResultString();
    });
  }

  insertAsset(name, bytes) {
    this._checkOpen();
    return this._engine._withUtf8(String(name), (np, nl) =>
      this._engine._withBytes(bytes, (dp, dl) => {
        this._engine.exports.forma_session_insert_asset(this._id, np, nl, dp, dl);
        return this._engine._readResultString();
      })
    );
  }

  eval(code, { dialect = "pipe", strict = true, unit } = {}) {
    this._checkOpen();
    const d = parseDialectCode(dialect);
    const t0 = nowMs();
    this._engine._withUtf8(code, (ptr, len) => {
      if (unit == null) {
        this._engine.exports.forma_session_eval(this._id, ptr, len, d, strict ? 1 : 0);
      } else if (typeof this._engine.exports.forma_session_eval_with_unit === "function") {
        this._engine._withUtf8(String(unit), (up, ul) =>
          this._engine.exports.forma_session_eval_with_unit(
            this._id,
            ptr,
            len,
            d,
            strict ? 1 : 0,
            up,
            ul
          )
        );
      } else {
        throw new Error(
          "Forma WASM binary does not export forma_session_eval_with_unit; rebuild apps/public/wasm/geometry.wasm with npm run build:wasm"
        );
      }
    });
    const obs = JSON.parse(this._engine._readResultString());
    const ms = nowMs() - t0;
    obs.elapsed_ms = Number(ms.toFixed(2));
    if (typeof obs.text === "string") {
      obs.text = obs.text.replace("[0.00ms]", `[${ms.toFixed(2)}ms]`);
    }
    return obs;
  }

  inspect() {
    this._checkOpen();
    this._engine._run(() => this._engine.exports.forma_session_inspect(this._id));
    return JSON.parse(this._engine._readResultString());
  }

  inspectPart(part) {
    this._checkOpen();
    return this._engine._withUtf8(String(part || ""), (pp, pl) => {
      this._engine.exports.forma_session_inspect_part(this._id, pp, pl);
      return this._engine._readResultString();
    });
  }

  syncStatus() {
    this._checkOpen();
    this._engine._run(() => this._engine.exports.forma_session_sync_status(this._id));
    return JSON.parse(this._engine._readResultString());
  }

  lint({ includeRawBox = false } = {}) {
    this._checkOpen();
    this._engine._run(() =>
      this._engine.exports.forma_session_lint(this._id, includeRawBox ? 1 : 0)
    );
    return JSON.parse(this._engine._readResultString());
  }

  tx(action, tag = "") {
    this._checkOpen();
    return this._engine._withUtf8(action, (ap, al) =>
      this._engine._withUtf8(tag ?? "", (tp, tl) => {
        this._engine.exports.forma_session_tx(this._id, ap, al, tp, tl);
        return this._engine._readResultString();
      })
    );
  }

  exportBytes(format, { part = "", size = 512, view = "quad" } = {}) {
    this._checkOpen();
    const normFmt = String(format ?? "").replace(/^\./, "").toLowerCase();
    const normView = String(view ?? "quad").trim();
    if (
      normFmt === "png" &&
      normView.toLowerCase() !== "quad" &&
      typeof this._engine.exports.forma_session_export_png_view === "function"
    ) {
      return this._engine._withUtf8(part || "", (pp, pl) =>
        this._engine._withUtf8(normView, (vp, vl) => {
          this._engine.exports.forma_session_export_png_view(this._id, pp, pl, vp, vl, size >>> 0);
          return this._engine._readResultBytes();
        })
      );
    }
    return this._engine._withUtf8(format, (ep, el) =>
      this._engine._withUtf8(part || "", (pp, pl) => {
        this._engine.exports.forma_session_export(this._id, ep, el, pp, pl, size >>> 0);
        return this._engine._readResultBytes();
      })
    );
  }

  exportSceneBytes(format = "glb") {
    this._checkOpen();
    const ext = String(format ?? "glb").replace(/^\./, "").toLowerCase();
    if (ext === "glb" || !this._engine.exports.forma_session_export_scene_format) {
      if (ext !== "glb") {
        throw new Error(`multi-part scene export for '.${ext}' requires updated WASM binary`);
      }
      this._engine._run(() => this._engine.exports.forma_session_export_scene(this._id));
      return this._engine._readResultBytes();
    }
    return this._engine._withUtf8(ext, (ep, el) => {
      this._engine.exports.forma_session_export_scene_format(this._id, ep, el);
      return this._engine._readResultBytes();
    });
  }

  exportScenePngBytes(size = 512, view = "quad") {
    this._checkOpen();
    const normView = String(view ?? "quad").trim();
    if (
      normView.toLowerCase() !== "quad" &&
      typeof this._engine.exports.forma_session_export_scene_png_view === "function"
    ) {
      return this._engine._withUtf8(normView, (vp, vl) => {
        this._engine.exports.forma_session_export_scene_png_view(this._id, vp, vl, size >>> 0);
        return this._engine._readResultBytes();
      });
    }
    this._engine._run(() =>
      this._engine.exports.forma_session_export_scene_png(this._id, size >>> 0)
    );
    return this._engine._readResultBytes();
  }

  exportViewPngBytes({ part = "", size = 512, view = "quad", scene = false, markRendered = true } = {}) {
    this._checkOpen();
    if (!markRendered) {
      if (scene && typeof this._engine.exports.forma_session_export_scene_png_view === "function") {
        return this._engine._withUtf8(view || "quad", (vp, vl) => {
          this._engine.exports.forma_session_export_scene_png_view(this._id, vp, vl, size >>> 0);
          return this._engine._readResultBytes();
        });
      }
      if (!scene && typeof this._engine.exports.forma_session_export_png_view === "function") {
        return this._engine._withUtf8(part || "", (pp, pl) =>
          this._engine._withUtf8(view || "quad", (vp, vl) => {
            this._engine.exports.forma_session_export_png_view(this._id, pp, pl, vp, vl, size >>> 0);
            return this._engine._readResultBytes();
          })
        );
      }
    }
    return this._engine._withUtf8(part || "", (pp, pl) =>
      this._engine._withUtf8(view || "quad", (vp, vl) => {
        this._engine.exports.forma_session_export_view_png(
          this._id,
          pp,
          pl,
          size >>> 0,
          vp,
          vl,
          scene ? 1 : 0
        );
        return this._engine._readResultBytes();
      })
    );
  }

  canMarkRendered() {
    return typeof this._engine.exports.forma_session_mark_rendered === "function";
  }

  markRendered() {
    this._checkOpen();
    if (typeof this._engine.exports.forma_session_mark_rendered === "function") {
      this._engine._run(() => this._engine.exports.forma_session_mark_rendered(this._id));
      this._engine._readResultString();
    }
  }

  exportSceneSvg() {
    this._checkOpen();
    this._engine._run(() => this._engine.exports.forma_session_export_scene_svg(this._id));
    return this._engine._readResultString();
  }

  invariants(part = "") {
    this._checkOpen();
    this._engine._withUtf8(part || "", (pp, pl) => {
      this._engine.exports.forma_session_invariants(this._id, pp, pl);
    });
    return JSON.parse(this._engine._readResultString());
  }

  features(part = "") {
    this._checkOpen();
    this._engine._withUtf8(part || "", (pp, pl) => {
      this._engine.exports.forma_session_features(this._id, pp, pl);
    });
    return JSON.parse(this._engine._readResultString());
  }

  verifyQuality(part = "", layers = 16) {
    this._checkOpen();
    this._engine._withUtf8(part || "", (pp, pl) => {
      this._engine.exports.forma_session_verify_quality(this._id, pp, pl, layers >>> 0);
    });
    return JSON.parse(this._engine._readResultString());
  }

  verifyAgainstRef(refBytes, ext = "glb", part = "") {
    this._checkOpen();
    return this._engine._withUtf8(part || "", (pp, pl) =>
      this._engine._withBytes(refBytes, (rp, rl) =>
        this._engine._withUtf8(ext || "glb", (ep, el) => {
          this._engine.exports.forma_session_verify_against(this._id, pp, pl, rp, rl, ep, el);
          return JSON.parse(this._engine._readResultString());
        })
      )
    );
  }

  free() {
    if (!this._freed) {
      this._freed = true;
      if (!this._engine._trapped) {
        this._engine._run(() => this._engine.exports.forma_session_free(this._id));
      }
    }
  }
}

function isWebUrl(source) {
  if (source instanceof URL) {
    return source.protocol !== "file:";
  }
  if (typeof source === "string") {
    return /^(?:https?|blob|data):/i.test(source);
  }
  return false;
}

async function instantiateFromResponse(res) {
  if (!res.ok) {
    throw new Error(`Failed to fetch Forma WASM (${res.status} ${res.statusText})`);
  }
  const contentType = res.headers?.get("content-type");
  if (
    typeof WebAssembly.instantiateStreaming === "function" &&
    contentType === "application/wasm"
  ) {
    const { instance } = await WebAssembly.instantiateStreaming(res, {});
    return new FormaEngine(instance);
  }
  const bytes = await res.arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, {});
  return new FormaEngine(instance);
}

async function instantiateSource(rawSource) {
  const source = await rawSource;

  if (source instanceof FormaEngine) {
    return source;
  }
  if (source instanceof WebAssembly.Instance) {
    return new FormaEngine(source);
  }
  if (source instanceof WebAssembly.Module) {
    const instance = await WebAssembly.instantiate(source, {});
    return new FormaEngine(instance);
  }
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) {
    const { instance } = await WebAssembly.instantiate(source, {});
    return new FormaEngine(instance);
  }
  if (typeof Response !== "undefined" && source instanceof Response) {
    return instantiateFromResponse(source);
  }

  if (source != null) {
    if (!isWebUrl(source) && defaultFileLoader) {
      const bytes = await defaultFileLoader(source);
      if (bytes) {
        const { instance } = await WebAssembly.instantiate(bytes, {});
        return new FormaEngine(instance);
      }
    }
    if (typeof fetch === "function") {
      return instantiateFromResponse(await fetch(source));
    }
    throw new Error(
      `Cannot load Forma WASM from "${source}" in this runtime. Pass a WebAssembly.Module, Uint8Array, ArrayBuffer, or Response.`
    );
  }

  if (defaultFileLoader) {
    const bytes = await defaultFileLoader(undefined);
    if (bytes) {
      const { instance } = await WebAssembly.instantiate(bytes, {});
      return new FormaEngine(instance);
    }
  }
  if (typeof fetch === "function") {
    try {
      const defaultUrl = new URL("../wasm/geometry.wasm", import.meta.url);
      return await instantiateFromResponse(await fetch(defaultUrl));
    } catch (err) {
      throw new Error(
        `Forma WASM could not be auto-loaded in this runtime (${err instanceof Error ? err.message : String(err)}). ` +
          `Pass a pre-compiled WebAssembly.Module (e.g. \`import wasm from "forma-3d/wasm"; await loadForma(wasm)\`), Uint8Array, Response, or URL.`
      );
    }
  }
  throw new Error(
    `Forma WASM could not be auto-loaded in this runtime. ` +
      `Pass a WebAssembly.Module (e.g. \`import wasm from "forma-3d/wasm"; await loadForma(wasm)\`), Uint8Array, ArrayBuffer, or Response.`
  );
}

export async function loadForma(wasmSource, { fresh = false } = {}) {
  if (!fresh && wasmSource == null && defaultEnginePromise) {
    return defaultEnginePromise;
  }

  let effectiveSource = wasmSource ?? defaultWasmModule;
  if (effectiveSource != null && typeof effectiveSource.then === "function") {
    effectiveSource = await effectiveSource;
  }

  if (!fresh) {
    if (wasmSource == null && defaultEnginePromise) {
      return defaultEnginePromise;
    }
    if (effectiveSource instanceof WebAssembly.Module) {
      const cached = moduleEngineCache.get(effectiveSource);
      if (cached) return cached;
    }
  }

  let loader;
  const evict = () => {
    if (defaultEnginePromise === loader) defaultEnginePromise = null;
    if (
      effectiveSource instanceof WebAssembly.Module &&
      moduleEngineCache.get(effectiveSource) === loader
    ) {
      moduleEngineCache.delete(effectiveSource);
    }
  };

  loader = instantiateSource(effectiveSource).then((engine) => {
    if (!fresh && !(effectiveSource instanceof FormaEngine)) {
      engine._evict = evict;
    }
    return engine;
  });

  if (!fresh) {
    if (effectiveSource instanceof WebAssembly.Module) {
      moduleEngineCache.set(effectiveSource, loader);
      if (wasmSource == null && !defaultEnginePromise) {
        defaultEnginePromise = loader;
      }
    } else if (wasmSource == null) {
      defaultEnginePromise = loader;
    }
    loader.catch(evict);
  }

  return loader;
}

async function acquireHealthyEngine(wasmSource) {
  let engine = await loadForma(wasmSource);
  if (engine._trapped) {
    engine = await loadForma(wasmSource, { fresh: true });
  }
  return engine;
}

export async function evalPipe(code, opts = {}) {
  const engine = await acquireHealthyEngine(opts.wasm);
  const s = engine.createSession();
  try {
    return s.eval(code, opts);
  } finally {
    s.free();
  }
}

export async function exportMesh(code, format = "glb", opts = {}) {
  const engine = await acquireHealthyEngine(opts.wasm);
  const s = engine.createSession();
  try {
    s.eval(code, opts);
    if (opts.scene) {
      const ext = String(format ?? "glb").replace(/^\./, "").toLowerCase();
      if (ext === "png") return s.exportScenePngBytes(opts.size ?? 512, opts.view ?? "quad");
      if (ext === "svg") return encoder.encode(s.exportSceneSvg());
      return s.exportSceneBytes(ext);
    }
    return s.exportBytes(format, opts);
  } finally {
    s.free();
  }
}

export async function renderPng(code, size = 512, opts = {}) {
  return exportMesh(code, "png", { ...opts, size });
}

export async function drawSvg(code, opts = {}) {
  const bytes = await exportMesh(code, "svg", opts);
  return decoder.decode(bytes);
}

export async function getSpec(opts = {}) {
  const engine = await loadForma(opts.wasm);
  return engine.spec(opts);
}

export async function getSpecTopic(topic, opts = {}) {
  const engine = await loadForma(opts.wasm);
  return engine.specTopic(topic);
}
