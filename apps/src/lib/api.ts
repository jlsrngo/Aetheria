// Centralized engine access.
//
// Electron (production): all requests are relayed through IPC. The main process
// handles auth headers and proxies to the engine's localhost port.
//
// Tauri v2 (production/desktop): requests are dispatched inside the Rust process through the
// engine's own Axum router (tauri_engine_fetch) — no browser socket, no local HTTP port.
//
// Dev browser (no desktop shell): the Vite proxy forwards /api to the engine on :4096,
// so a relative path is correct and requests go over HTTP as before.

import type { AetheriaDesktopBridge, IpcHttpResponse } from "../types/desktop";
import { getDesktopBridge, getErrorMessage, getTauriInternals } from "./utils";

const ENGINE_URL = "http://127.0.0.1:4196";

/** The bridge is a separate process on its own port with its own auth; it is not the engine. */
export const BRIDGE_URL = "http://127.0.0.1:20288";

function desktop(): AetheriaDesktopBridge | undefined {
  return getDesktopBridge();
}

function desktopCredentials() {
  return desktop()?.credentials?.();
}

/** True when the renderer is running inside the Electron desktop shell. */
export function isDesktop(): boolean {
  return !!desktop()?.engineFetch;
}

/** True when the UI is running inside Tauri v2 desktop shell or loaded off disk. */
export function isDesktopBundle(): boolean {
  if (typeof location === "undefined") return false;
  return (
    location.protocol === "file:" ||
    location.protocol === "tauri:" ||
    location.hostname === "tauri.localhost" ||
    (typeof window !== "undefined" && (
      "__TAURI_INTERNALS__" in window ||
      "__TAURI__" in window
    ))
  );
}

export function engineUrl(): string {
  return desktopCredentials()?.engineUrl ?? ENGINE_URL;
}

// In Tauri desktop, requests target the local engine directly on :4096.
// In browser dev mode, requests go through Vite proxy (/api -> :4096).
export const API_BASE = isDesktopBundle() ? `${engineUrl()}/api` : "/api";

/** Normalize Windows backslashes to forward slashes so SQLite directory queries always match. */
export function normalizeDirectoryPath(dir?: string | null): string | undefined {
  if (!dir) return undefined;
  const trimmed = dir.trim();
  if (!trimmed) return undefined;
  return trimmed.replace(/\\/g, "/").replace(/\/+$/, "");
}

/** The active project folder, used to route the request to the right instance. */
export function activeDirectory(): string | undefined {
  if (typeof localStorage === "undefined") return undefined;
  return normalizeDirectoryPath(localStorage.getItem("aetheria_active_folder"));
}

/**
 * The engine authenticates with HTTP Basic (engine/src/server/auth.ts), not with x-api-key - that
 * header was sent for a long time and read by nothing.
 *
 * When running inside Electron or Tauri IPC, auth is handled by the main process IPC relay
 * and this function returns empty headers. Only used as fallback for dev browser mode.
 */
let runtimeAuthToken: string | null = null;
let runtimeAuthTokenPromise: Promise<string | null> | null = null;
let runtimeAuthSettled = false;
const mediaAuthListeners = new Set<() => void>();

function notifyMediaAuthListeners(): void {
  for (const listener of mediaAuthListeners) {
    listener();
  }
}

export function isTauriEnvironment(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

function resolveAuthTokenB64(): string | null {
  const creds = desktopCredentials();
  const password = creds?.password ?? import.meta.env.VITE_AETHERIA_SERVER_PASSWORD;
  if (password) {
    const user = creds?.user ?? import.meta.env.VITE_AETHERIA_SERVER_USER ?? "aetheria";
    return btoa(`${user}:${password}`);
  }
  return runtimeAuthToken;
}

export function getEngineMediaAuthToken(): string | null {
  return resolveAuthTokenB64();
}

export function isEngineMediaAuthSettled(): boolean {
  return !isTauriEnvironment() || Boolean(resolveAuthTokenB64()) || runtimeAuthSettled;
}

export function subscribeEngineMediaAuth(listener: () => void): () => void {
  mediaAuthListeners.add(listener);
  return () => {
    mediaAuthListeners.delete(listener);
  };
}

export async function refreshEngineMediaAuth(): Promise<string | null> {
  runtimeAuthToken = null;
  runtimeAuthTokenPromise = null;
  runtimeAuthSettled = false;
  return initEngineMediaAuth();
}

export async function initEngineMediaAuth(): Promise<string | null> {
  if (runtimeAuthToken) {
    runtimeAuthSettled = true;
    return runtimeAuthToken;
  }
  if (!isTauriEnvironment()) {
    runtimeAuthSettled = true;
    return resolveAuthTokenB64();
  }
  if (!runtimeAuthTokenPromise) {
    runtimeAuthTokenPromise = (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const token = await invoke<string | null>("get_engine_auth_token");
        if (token) {
          runtimeAuthToken = token;
          return token;
        }
      } catch {
        // Fallback: engine may run unsecured or auth comes via desktopCredentials()
      } finally {
        runtimeAuthSettled = true;
        notifyMediaAuthListeners();
      }
      return null;
    })();
  }
  return runtimeAuthTokenPromise;
}

if (isTauriEnvironment()) {
  void initEngineMediaAuth();
}

function toQuerySafeAuthToken(token: string): string {
  if (/^[A-Za-z0-9+/=]+$/.test(token)) {
    return token.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }
  return encodeURIComponent(token);
}

export function appendEngineAuthToken(url: string): string {
  const token = resolveAuthTokenB64();
  if (!token || url.includes("auth_token=") || url.includes("token=")) {
    return url;
  }
  const sep = url.includes("?") ? "&" : "?";
  return `${url}${sep}auth_token=${toQuerySafeAuthToken(token)}`;
}

export function authHeader(): Record<string, string> {
  const token = resolveAuthTokenB64();
  if (!token) return {};
  return { Authorization: `Basic ${token}` };
}

/**
 * Path for an engine route that is mounted at the root.
 */
export function enginePath(path: string): string {
  if (isDesktop()) return path;
  if (isDesktopBundle()) {
    if (path.startsWith("http://") || path.startsWith("https://")) return path;
    return `${engineUrl()}${path.startsWith("/") ? "" : "/"}${path}`;
  }
  return path;
}

function withDirectory(url: string): string {
  if (!url.startsWith(`${API_BASE}/`) && !url.startsWith("/api/") && !url.includes(":4196/api/")) return url;
  const folder = activeDirectory();
  if (!folder || url.includes("directory=")) return url;
  const separator = url.includes("?") ? "&" : "?";
  return `${url}${separator}directory=${encodeURIComponent(folder)}`;
}

/**
 * Wraps an IPC relay response into a fetch-Response-compatible object.
 * All existing call sites use .ok, .status, .json(), .text() — this provides those.
 */
function wrapIpcResponse(ipcRes: { status: number; statusText: string; headers: Record<string, string>; body: string; ok: boolean }): Response {
  const headers = new Headers(ipcRes.headers);
  return {
    ok: ipcRes.ok,
    status: ipcRes.status,
    statusText: ipcRes.statusText,
    headers,
    redirected: false,
    type: "basic" as ResponseType,
    url: "",
    body: null,
    bodyUsed: false,
    clone: () => wrapIpcResponse(ipcRes),
    json: () => Promise.resolve(JSON.parse(ipcRes.body)),
    text: () => Promise.resolve(ipcRes.body),
    arrayBuffer: () => Promise.resolve(new TextEncoder().encode(ipcRes.body).buffer),
    blob: () => Promise.resolve(new Blob([ipcRes.body])),
    formData: () => Promise.reject(new Error("formData not supported on IPC response")),
    bytes: () => Promise.resolve(new TextEncoder().encode(ipcRes.body)),
  } as Response;
}

/**
 * Resolve the URL for an engine API path. In IPC mode this extracts just the
 * path portion; in browser mode it produces a full URL.
 */
function resolveApiPath(input: RequestInfo | URL): string {
  if (typeof input !== "string") {
    return input instanceof URL ? input.pathname + input.search : String(input);
  }
  if (input.startsWith("http://127.0.0.1:") || input.startsWith("http://localhost:")) {
    try {
      const u = new URL(input);
      return u.pathname + u.search;
    } catch {
      return input;
    }
  }
  return input;
}

export async function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const d = desktop();

  // ── IPC path (Electron desktop) ──────────────────────────────────────
  if (d?.engineFetch) {
    if (init?.signal?.aborted) {
      throw new DOMException("The user aborted a request.", "AbortError");
    }

    const rawPath = resolveApiPath(input);
    const resolved = withDirectory(rawPath);
    const serializableInit: Record<string, unknown> = {};
    if (init?.method) serializableInit.method = init.method;
    if (init?.body && typeof init.body === "string") serializableInit.body = init.body;
    const h: Record<string, string> = {};
    if (init?.headers) {
      if (init.headers instanceof Headers) {
        init.headers.forEach((v, k) => { h[k] = v; });
      } else if (Array.isArray(init.headers)) {
        for (const [k, v] of init.headers) h[k] = v;
      } else {
        Object.assign(h, init.headers);
      }
    }
    if (init?.body && typeof init.body === "string" && !h["Content-Type"] && !h["content-type"]) {
      h["Content-Type"] = "application/json";
    }
    const folder = activeDirectory();
    if (folder && !h["x-aetheria-directory"]) {
      h["x-aetheria-directory"] = folder;
    }
    if (Object.keys(h).length > 0) serializableInit.headers = h;

    let abortPromise: Promise<never> | undefined;
    if (init?.signal) {
      abortPromise = new Promise<never>((_, reject) => {
        init.signal?.addEventListener("abort", () => {
          reject(new DOMException("The user aborted a request.", "AbortError"));
        }, { once: true });
      });
    }

    const ipcFetchPromise = d.engineFetch(resolved, Object.keys(serializableInit).length ? serializableInit : undefined);
    const ipcRes = abortPromise ? await Promise.race([ipcFetchPromise, abortPromise]) : await ipcFetchPromise;
    return wrapIpcResponse(ipcRes);
  }

  // ── Native Tauri v2 IPC path (Zero Network / Direct Memory IPC) ──────
  const tauri = getTauriInternals();
  if (tauri?.invoke) {
    if (init?.signal?.aborted) {
      throw new DOMException("The user aborted a request.", "AbortError");
    }

    try {
      const rawPath = resolveApiPath(input);
      const resolved = withDirectory(rawPath);
      const h: Record<string, string> = {};
      if (init?.headers) {
        if (init.headers instanceof Headers) {
          init.headers.forEach((v, k) => { h[k] = v; });
        } else if (Array.isArray(init.headers)) {
          for (const [k, v] of init.headers) h[k] = v;
        } else {
          Object.assign(h, init.headers);
        }
      }
      for (const [k, v] of Object.entries(authHeader())) {
        if (!h[k]) h[k] = v;
      }
      if (init?.body && typeof init.body === "string" && !h["Content-Type"] && !h["content-type"]) {
        h["Content-Type"] = "application/json";
      }
      const folder = activeDirectory();
      if (folder && !h["x-aetheria-directory"]) {
        h["x-aetheria-directory"] = folder;
      }

      const ipcRes = await tauri.invoke<IpcHttpResponse>("tauri_engine_fetch", {
        req: {
          path: resolved,
          method: init?.method || "GET",
          headers: Object.keys(h).length > 0 ? h : undefined,
          body: typeof init?.body === "string" ? init.body : undefined,
        },
      });

      if (ipcRes && typeof ipcRes.status === "number") {
        const wrapped = wrapIpcResponse(ipcRes);
        if (wrapped.status === 401 && isTauriEnvironment()) {
          const freshToken = await refreshEngineMediaAuth();
          if (freshToken) {
            h["Authorization"] = `Basic ${freshToken}`;
            const retryIpc = await tauri.invoke<IpcHttpResponse>("tauri_engine_fetch", {
              req: {
                path: resolved,
                method: init?.method || "GET",
                headers: Object.keys(h).length > 0 ? h : undefined,
                body: typeof init?.body === "string" ? init.body : undefined,
              },
            });
            if (retryIpc && typeof retryIpc.status === "number") {
              return wrapIpcResponse(retryIpc);
            }
          }
        }
        return wrapped;
      }
    } catch (ipcErr) {
      console.warn("[tauri-ipc] Fallback to direct HTTP:", ipcErr);
    }
  }

  // ── HTTP path (dev browser or fallback) ──────────────────────────────
  const headers = new Headers(init?.headers);
  for (const [k, v] of Object.entries(authHeader())) headers.set(k, v);
  if (init?.body && typeof init.body === "string" && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  const folder = activeDirectory();
  if (folder && !headers.has("x-aetheria-directory")) {
    headers.set("x-aetheria-directory", folder);
  }
  const rawUrl = typeof input === "string" ? input : input instanceof URL ? input.toString() : String(input);
  const targetUrl = (isDesktopBundle() && rawUrl.startsWith("/"))
    ? `${engineUrl()}${rawUrl}`
    : typeof input === "string" ? enginePath(input) : input;
  const resolved = withDirectory(typeof targetUrl === "string" ? targetUrl : targetUrl.toString());
  const res = await fetch(resolved, { ...init, headers });
  if (res.status === 401 && isTauriEnvironment()) {
    const freshToken = await refreshEngineMediaAuth();
    if (freshToken) {
      const retryHeaders = new Headers(headers);
      retryHeaders.set("Authorization", `Basic ${freshToken}`);
      return fetch(resolved, { ...init, headers: retryHeaders });
    }
  }
  return res;
}

/**
 * Direct Tauri native command for Local-CLI operations.
 */
interface CliLoginResult {
  success: boolean;
  message: string;
}

export async function tauriCliLogin(target: string): Promise<CliLoginResult> {
  const tauri = getTauriInternals();
  if (tauri?.invoke) {
    try {
      const res = await tauri.invoke<{ data?: CliLoginResult } & CliLoginResult>("tauri_cli_login", { target });
      return res?.data || res;
    } catch (e: unknown) {
      return { success: false, message: getErrorMessage(e, String(e)) };
    }
  }
  const res = await apiFetch(`${API_BASE}/providers/local-cli/login${directoryQuery()}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ target }),
  });
  const json = await res.json().catch(() => ({}));
  return json?.data || { success: false, message: "No response" };
}

/**
 * Direct Tauri native command for Local-CLI status.
 */
export async function tauriCliStatus(): Promise<Record<string, unknown>> {
  const tauri = getTauriInternals();
  if (tauri?.invoke) {
    try {
      const res = await tauri.invoke<{ data?: Record<string, unknown> } & Record<string, unknown>>("tauri_cli_status");
      return res?.data || res;
    } catch {}
  }
  const res = await apiFetch(`${API_BASE}/providers/local-cli/status${directoryQuery()}`);
  const json = await res.json().catch(() => ({}));
  return json?.data || json;
}

/**
 * Native Tauri folder picker dialog.
 */
export async function tauriPickFolder(): Promise<string | null> {
  if (typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<string | null>("pick_folder", {});
      return res || null;
    } catch (e) {
      console.warn("[tauriPickFolder] @tauri-apps/api/core invoke failed, trying fallback:", e);
    }
  }
  const tauri = getTauriInternals();
  if (tauri?.invoke) {
    try {
      const res = await tauri.invoke<string | null>("pick_folder", {});
      return res || null;
    } catch (e) {
      console.error("[tauriPickFolder] Error:", e);
    }
  }
  const d = desktop();
  if (d?.pickFolder) {
    const res = await d.pickFolder();
    return res?.path || null;
  }
  return null;
}

/**
 * Native Tauri file picker dialog.
 */
export async function tauriPickFile(filter?: string): Promise<string | null> {
  if (typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<string | null>("pick_file", { filter });
      return res || null;
    } catch (e) {
      console.warn("[tauriPickFile] @tauri-apps/api/core invoke failed, trying fallback:", e);
    }
  }
  const tauri = getTauriInternals();
  if (tauri?.invoke) {
    try {
      const res = await tauri.invoke<string | null>("pick_file", { filter });
      return res || null;
    } catch (e) {
      console.error("[tauriPickFile] Error:", e);
    }
  }
  return null;
}

/**
 * Reveal path in Windows Explorer.
 */
export async function tauriShowInExplorer(path: string): Promise<void> {
  if (typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_in_explorer", { path });
      return;
    } catch (e) {
      console.warn("[tauriShowInExplorer] @tauri-apps/api/core invoke failed, trying fallback:", e);
    }
  }
  const tauri = getTauriInternals();
  if (tauri?.invoke) {
    try {
      await tauri.invoke("show_in_explorer", { path });
    } catch (e) {
      console.error("[tauriShowInExplorer] Error:", e);
    }
  }
}

/**
 * Fetch from the bridge server. In Electron, uses IPC relay.
 * In dev browser / Tauri, uses direct HTTP.
 */
export async function bridgeFetch(input: string, init?: RequestInit): Promise<Response> {
  const d = desktop();
  if (d?.bridgeFetch) {
    if (init?.signal?.aborted) {
      throw new DOMException("The user aborted a request.", "AbortError");
    }

    let path = input;
    if (input.startsWith("http://")) {
      try { path = new URL(input).pathname + new URL(input).search; } catch {}
    }
    const serializableInit: Record<string, unknown> = {};
    if (init?.method) serializableInit.method = init.method;
    if (init?.body && typeof init.body === "string") serializableInit.body = init.body;
    if (init?.headers) {
      const h: Record<string, string> = {};
      if (init.headers instanceof Headers) {
        init.headers.forEach((v, k) => { h[k] = v; });
      } else {
        Object.assign(h, init.headers);
      }
      serializableInit.headers = h;
    }

    let abortPromise: Promise<never> | undefined;
    if (init?.signal) {
      abortPromise = new Promise<never>((_, reject) => {
        init.signal?.addEventListener("abort", () => {
          reject(new DOMException("The user aborted a request.", "AbortError"));
        }, { once: true });
      });
    }

    const ipcFetchPromise = d.bridgeFetch(path, Object.keys(serializableInit).length ? serializableInit : undefined);
    const ipcRes = abortPromise ? await Promise.race([ipcFetchPromise, abortPromise]) : await ipcFetchPromise;
    return wrapIpcResponse(ipcRes);
  }
  // Fallback: direct HTTP
  return fetch(input, init);
}

export function directoryQuery(): string {
  const folder = activeDirectory();
  return folder ? `?directory=${encodeURIComponent(folder)}` : "";
}


export async function renderNexusVideo(propsJson: string, outputPath?: string) {
  if (isDesktopBundle()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<{ success: boolean; stdout: string; outputPath?: string }>("render_nexus_video", {
      propsJson,
      outputPath: outputPath || null,
    });
  } else {
    throw new Error("Local MP4 rendering requires Aetheria Desktop Shell");
  }
}
