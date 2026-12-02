// Engine API adapter Ã¢â‚¬â€ all requests go through Vite proxy /api -> engine :4096

// Engine API adapter. Base URL, credentials and directory resolution all live in lib/api.ts -
// this file used to carry its own copy of the first two, and the copy without credentials is how 19
// call sites would have broken when the engine started requiring a password.
import { authHeader, engineUrl, isDesktopBundle, apiFetch, normalizeDirectoryPath } from "./api";
import { getDesktopBridge, getTauriInternals } from "./utils";
import type { EngineEventData, EngineStreamEvent } from "../types/desktop";
import type { SessionJobRecord } from "../components/workstation/chat/types";

function base(): string {
  // file:// means no Vite proxy in front, so paths have to be absolute.
  return isDesktopBundle() ? engineUrl() : "";
}

export async function engineFetch(path: string, init?: RequestInit): Promise<Response> {
  return apiFetch(path, init);
}

// --- Session (maps to old "chat") ---

export async function createSession(opts?: {
  agent?: string;
  model?: { providerID: string; id: string; variant?: string } | string;
  directory?: string;
}) {
  let modelPayload: { providerID: string; id: string; variant?: string } | undefined;
  if (opts?.model) {
    if (typeof opts.model === "object") {
      let id = opts.model.id;
      if (id && id.includes(",")) {
        id = id.split(",")[0].trim();
      }
      modelPayload = {
        providerID: opts.model.providerID,
        id,
        ...(opts.model.variant ? { variant: opts.model.variant } : {}),
      };
    } else if (typeof opts.model === "string") {
      let clean = opts.model.includes(",") ? opts.model.split(",")[0].trim() : opts.model.trim();
      if (clean.includes("/")) {
        const [providerID, id] = clean.split("/", 2);
        modelPayload = { providerID, id };
      } else {
        const activeProvider =
          (typeof localStorage !== "undefined" && localStorage.getItem("aetheria_active_provider")) || "default";
        modelPayload = { providerID: activeProvider, id: clean };
      }
    }
  }

  const cleanDir = normalizeDirectoryPath(opts?.directory);
  const params = new URLSearchParams();
  if (cleanDir) {
    params.set("directory", cleanDir);
    params.set("location[directory]", cleanDir);
  }
  const queryString = params.toString() ? `?${params.toString()}` : "";
  const requestHeaders = {
    ...(cleanDir && { "x-aetheria-directory": cleanDir }),
  };
  const requestBody = JSON.stringify({
    ...(opts?.agent && { agent: opts.agent }),
    ...(modelPayload && { model: modelPayload }),
    ...(cleanDir && { location: { directory: cleanDir } }),
  });

  let lastError: unknown = null;
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      const res = await engineFetch(`/api/session${queryString}`, {
        method: "POST",
        headers: requestHeaders,
        body: requestBody,
      });
      if (res.ok) {
        const json = await res.json();
        return json.data;
      }
      // Retry transient server reload/restart errors (500, 502, 503, 504)
      if (res.status >= 500 && attempt < 2) {
        await new Promise((r) => setTimeout(r, 600 * (attempt + 1)));
        continue;
      }
      throw new Error(`createSession failed: ${res.status}`);
    } catch (err) {
      lastError = err;
      if (attempt < 2) {
        await new Promise((r) => setTimeout(r, 600 * (attempt + 1)));
        continue;
      }
      throw err;
    }
  }
  throw lastError || new Error("createSession failed");
}

export async function listSessions(opts?: { project?: string; limit?: number; directory?: string }) {
  const cleanDir = normalizeDirectoryPath(opts?.directory);
  const params = new URLSearchParams();
  if (opts?.project) params.set("project", opts.project);
  if (opts?.limit) params.set("limit", String(opts.limit));
  if (cleanDir) params.set("directory", cleanDir);
  const res = await engineFetch(`/api/session?${params}`, {
    headers: {
      ...(cleanDir && { "x-aetheria-directory": cleanDir }),
    },
  });
  if (!res.ok) throw new Error(`listSessions failed: ${res.status}`);
  const json = await res.json();
  return json.data;
}

export async function getSession(sessionID: string) {
  const res = await engineFetch(`/api/session/${sessionID}`);
  if (!res.ok) throw new Error(`getSession failed: ${res.status}`);
  const json = await res.json();
  return json.data;
}

export async function getSessionCanvases(sessionID: string): Promise<{
  latestCanvasText?: string;
  recentCanvases: Array<{ id: string; title: string; content: string; createdAt: string; timeStr?: string }>;
}> {
  try {
    const res = await engineFetch(`/api/session/${sessionID}/canvases`);
    if (res.ok) {
      const json = await res.json();
      return {
        latestCanvasText: json.latestCanvasText || undefined,
        recentCanvases: Array.isArray(json.recentCanvases) ? json.recentCanvases : [],
      };
    }
  } catch {}
  return { recentCanvases: [] };
}

export async function deleteSession(sessionID: string): Promise<boolean> {
  let res = await engineFetch(`/session/${sessionID}`, { method: "DELETE" });
  if (!res.ok) {
    res = await engineFetch(`/api/session/${sessionID}`, { method: "DELETE" });
  }
  return res.ok;
}

export async function switchSessionModel(sessionID: string, model: { providerID: string; id: string; variant?: string }) {
  let id = model.id;
  if (id && id.includes(",")) {
    id = id.split(",")[0].trim();
  }
  const res = await engineFetch(`/api/session/${sessionID}/model`, {
    method: "POST",
    body: JSON.stringify({
      model: {
        providerID: model.providerID,
        id,
        ...(model.variant ? { variant: model.variant } : {}),
      },
    }),
  });
  return res.ok;
}

export async function summarizeSession(
  sessionID: string,
  model?: { providerID?: string; id?: string } | string,
  directory?: string
): Promise<boolean> {
  let providerID = "default";
  let modelID = "";

  if (typeof model === "object" && model) {
    if (model.providerID) providerID = model.providerID;
    if (model.id) modelID = model.id;
  } else if (typeof model === "string" && model) {
    if (model.includes("/")) {
      const [p, m] = model.split("/", 2);
      providerID = p;
      modelID = m;
    } else {
      providerID =
        (typeof localStorage !== "undefined" && localStorage.getItem("aetheria_active_provider")) || "default";
      modelID = model;
    }
  }

  if (!modelID) {
    modelID = (typeof localStorage !== "undefined" && localStorage.getItem("aetheria_active_model")) || "default";
  }
  if (!providerID || providerID === "default") {
    providerID =
      (typeof localStorage !== "undefined" && localStorage.getItem("aetheria_active_provider")) || "default";
  }

  const res = await engineFetch(`/session/${sessionID}/summarize`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      ...(directory && { "x-aetheria-directory": directory }),
    },
    body: JSON.stringify({
      providerID,
      modelID,
      auto: false,
    }),
  });
  return res.ok;
}

export async function getMessages(sessionID: string, opts?: { limit?: number; order?: "asc" | "desc"; format?: "ui" | "raw" }) {
  const allMessages: Array<Record<string, unknown>> = [];
  let nextCursor: string | undefined = undefined;
  const requestedLimit = opts?.limit;
  const pageLimit = Math.min(requestedLimit || 200, 200);

  do {
    const params = new URLSearchParams();
    if (nextCursor) {
      params.set("cursor", nextCursor);
      params.set("limit", String(pageLimit));
    } else {
      params.set("order", opts?.order ?? "asc");
      params.set("limit", String(pageLimit));
    }
    if (opts?.format !== "raw") {
      params.set("format", "ui");
    }
    const res = await engineFetch(`/api/session/${sessionID}/message?${params}`);
    if (!res.ok) throw new Error(`getMessages failed: ${res.status}`);
    const json = await res.json();
    const data = json.data || [];
    if (!Array.isArray(data) || data.length === 0) {
      break;
    }
    allMessages.push(...data);

    if (requestedLimit && allMessages.length >= requestedLimit) {
      break;
    }
    const incomingCursor = json.cursor?.next;
    if (incomingCursor === nextCursor) {
      break;
    }
    nextCursor = incomingCursor;
  } while (nextCursor && allMessages.length < 1000);

  return allMessages;
}

// --- Prompt (send message) ---

export async function sendPrompt(
  sessionID: string,
  content: string,
  opts?: {
    files?: Array<{ name?: string; uri: string; mime?: string; description?: string }>;
    variant?: string;
    delivery?: "steer" | "queue";
    signal?: AbortSignal;
    directory?: string;
  }
) {
  const promptPayload: {
    text: string;
    files?: Array<{ name?: string; uri: string; mime?: string; description?: string }>;
  } = {
    text: content,
  };
  if (opts?.files && opts.files.length > 0) {
    promptPayload.files = opts.files;
  }

  const query = opts?.directory ? `?directory=${encodeURIComponent(opts.directory)}` : "";
  const res = await engineFetch(`/api/session/${sessionID}/prompt${query}`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      ...(opts?.directory ? { "x-aetheria-directory": opts.directory } : {}),
    },
    body: JSON.stringify({
      prompt: promptPayload,
      ...(opts?.variant ? { variant: opts.variant } : {}),
      ...(opts?.delivery ? { delivery: opts.delivery } : {}),
    }),
    signal: opts?.signal,
  });
  if (!res.ok) {
    const errorBody = await res.text().catch(() => "");
    throw new Error(`sendPrompt failed: ${res.status} ${errorBody}`);
  }
  const json = await res.json();
  return json.data;
}

// --- SSE event stream with auto-reconnect ---

function broadcastFileEditedDomEvent(rawEvent: unknown): void {
  if (typeof window === "undefined" || !rawEvent || typeof rawEvent !== "object") return;
  const evt = rawEvent as {
    type?: string;
    file?: string;
    after?: string;
    files?: string[];
    data?: { file?: string; after?: string; files?: string[] };
    properties?: { file?: string; after?: string; files?: string[] };
    payload?: { type?: string; data?: { file?: string; after?: string; files?: string[] } };
  };
  const eventType = evt.type || evt.payload?.type;
  if (eventType === "session.idle") {
    window.dispatchEvent(new CustomEvent("aetheria:session-idle"));
    return;
  }
  if (eventType === "patch.applied") {
    const files =
      evt.files ??
      evt.data?.files ??
      evt.properties?.files ??
      evt.payload?.data?.files;
    if (Array.isArray(files)) {
      for (const f of files) {
        if (typeof f === "string" && f.length > 0) {
          window.dispatchEvent(
            new CustomEvent("aetheria:sse-file-edited", {
              detail: { file: f },
            })
          );
        }
      }
    }
    return;
  }
  if (eventType !== "file.edited") return;
  const file =
    evt.file || evt.data?.file || evt.properties?.file || evt.payload?.data?.file;
  const after =
    evt.after ?? evt.data?.after ?? evt.properties?.after ?? evt.payload?.data?.after;
  if (file) {
    window.dispatchEvent(
      new CustomEvent("aetheria:sse-file-edited", {
        detail: { file, after },
      })
    );
  }
}

export function subscribeEvents(
  onEvent: (event: EngineStreamEvent) => void,
  signal?: AbortSignal,
  directory?: string,
) {
  const notifySubscriber = (ev: EngineStreamEvent) => {
    broadcastFileEditedDomEvent(ev);
    onEvent(ev);
  };
  const controller = new AbortController();
  const finalSignal = signal
    ? (() => {
        const c = new AbortController();
        const onAbort = () => {
          c.abort();
          try {
            controller.abort();
          } catch {}
        };
        if (signal.aborted || controller.signal.aborted) {
          c.abort();
        } else {
          signal.addEventListener("abort", onAbort, { once: true });
          controller.signal.addEventListener("abort", onAbort, { once: true });
        }
        return c.signal;
      })()
    : controller.signal;

  const d = getDesktopBridge();

  // In Tauri the engine runs in-process, so events arrive as Tauri IPC events, not SSE.
  const tauriInternals = getTauriInternals();
  if (tauriInternals) {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<EngineStreamEvent>("aetheria-event", (event) => {
          if (!finalSignal.aborted) notifySubscriber(event.payload);
        }),
      )
      .then((un) => {
        unlisten = un;
        if (disposed || finalSignal.aborted) un();
      })
      .catch((err) => console.warn("[tauri-event] subscribe failed:", err));

    const cleanup = () => {
      disposed = true;
      try {
        unlisten?.();
      } catch {}
    };
    if (finalSignal.aborted) {
      cleanup();
    } else {
      finalSignal.addEventListener("abort", cleanup, { once: true });
    }

    return controller;
  }

  // In Electron desktop, route SSE events through the main process IPC relay
  if (d?.startEngineSSE && d?.onEngineSSE) {
    const channel = `sse_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
    const query = directory ? `?directory=${encodeURIComponent(directory)}` : "";
    const extraHeaders: Record<string, string> = directory ? { "x-aetheria-directory": directory } : {};

    const unsubscribe = d.onEngineSSE(channel, (parsed: EngineStreamEvent) => {
      if (finalSignal.aborted) return;
      const evData = parsed.data as Record<string, unknown> | undefined;
      if (parsed.type !== "text_delta" && parsed.type !== "reasoning_delta") {
        console.log("[SSE-IPC-RCVD]", parsed.type, evData?.sessionID || parsed.sessionID);
      }
      notifySubscriber(parsed);
    });

    d.startEngineSSE(channel, `/api/event${query}`, extraHeaders).catch((err: unknown) => {
      console.warn("[SSE-IPC] Failed to start SSE relay:", err);
    });

    const cleanup = () => {
      try { unsubscribe(); } catch {}
      try { d.stopEngineSSE?.(channel); } catch {}
    };

    if (finalSignal.aborted) {
      cleanup();
    } else {
      finalSignal.addEventListener("abort", cleanup, { once: true });
    }

    return controller;
  }

  (async () => {
    while (!finalSignal.aborted) {
      let activeReader: ReadableStreamDefaultReader<Uint8Array> | null = null;
      const onSignalAbort = () => {
        try {
          activeReader?.cancel().catch(() => {});
        } catch {}
      };
      finalSignal.addEventListener("abort", onSignalAbort, { once: true });

      try {
        const query = directory ? `?directory=${encodeURIComponent(directory)}` : "";
        const res = await fetch(`${base()}/api/event${query}`, {
          headers: {
            Accept: "text/event-stream",
            ...authHeader(),
            ...(directory && { "x-aetheria-directory": directory }),
          },
          signal: finalSignal,
        });
        const reader = res.body?.getReader();
        if (!reader) {
          finalSignal.removeEventListener("abort", onSignalAbort);
          if (!finalSignal.aborted) await new Promise((r) => setTimeout(r, 1500));
          continue;
        }
        activeReader = reader;
        const decoder = new TextDecoder();
        let buffer = "";

        while (!finalSignal.aborted) {
          const { done, value } = await reader.read();
          if (done) break;
          buffer += decoder.decode(value, { stream: true });

          // An SSE stream consists of events separated by double newlines (\n\n or \r\n\r\n)
          const messages = buffer.split(/\r?\n\r?\n/);
          // Keep incomplete trailing fragment in buffer
          buffer = messages.pop() || "";

          for (const msg of messages) {
            const lines = msg.split(/\r?\n/);
            let eventData = "";
            let eventType = "";

            for (const line of lines) {
              const trimmed = line.trim();
              if (trimmed.startsWith("data:")) {
                const dataSlice = trimmed.slice(5).trim();
                eventData += (eventData ? "\n" : "") + dataSlice;
              } else if (trimmed.startsWith("event:")) {
                eventType = trimmed.slice(6).trim();
              }
            }

            if (eventData) {
              try {
                const parsed = JSON.parse(eventData);
                if (eventType && !parsed.type) parsed.type = eventType;
                // Avoid flooding devtools console with hundreds of token deltas per second
                if (parsed.type !== "text_delta" && parsed.type !== "reasoning_delta") {
                  console.log("[SSE-EVENT-RCVD]", parsed.type, parsed.data?.sessionID || parsed.sessionID);
                }
                notifySubscriber(parsed);
              } catch {
                // Fallback for single data line parse
                for (const line of lines) {
                  const trimmed = line.trim();
                  if (trimmed.startsWith("data:")) {
                    try {
                      const single = JSON.parse(trimmed.slice(5).trim());
                      notifySubscriber(single);
                    } catch {}
                  }
                }
              }
            }
          }
        }
      } catch {
        // SSE connection dropped, canceled, or fetch failed
      } finally {
        finalSignal.removeEventListener("abort", onSignalAbort);
        try {
          activeReader?.cancel().catch(() => {});
        } catch {}
      }

      // If disconnected due to network drop and not explicitly aborted, wait and retry
      if (!finalSignal.aborted) {
        await new Promise((resolve) => setTimeout(resolve, 1500));
      }
    }
  })();

  return controller;
}

// --- Event mapping: engine events -> old frontend format ---

const toolCallNameMap = new Map<string, string>();

export function mapEngineEvent(
  event: Partial<EngineStreamEvent> & Record<string, unknown>,
  currentSessionID: string,
): { type: string; data?: EngineEventData | string } | null {
  const innerPayload = event.payload;

  // Fast-path: pre-normalized by Rust event_normalizer engine
  const preNormalized = event._ui || innerPayload?._ui;
  if (preNormalized) {
    const sid =
      preNormalized.data?.parentSessionId ||
      event.sessionID ||
      innerPayload?.sessionID ||
      preNormalized.data?.sessionID;
    if (sid && currentSessionID && sid !== currentSessionID) return null;
    return preNormalized;
  }

  const rawType = event.type || innerPayload?.type || "";
  const payload = (innerPayload?.properties || innerPayload?.data || event.data || event.properties || innerPayload || event) as EngineEventData;
  const sessionID =
    payload?.parentSessionId ||
    innerPayload?.parentSessionId ||
    payload?.sessionID ||
    event.sessionID ||
    innerPayload?.sessionID;
  if (sessionID && sessionID !== currentSessionID) return null;

  // Filter out internal compaction events from leaking into chat streams
  if (
    event.agent === "compaction" ||
    payload?.agent === "compaction" ||
    payload?.summary === true ||
    payload?.mode === "compaction" ||
    event.summary === true
  ) {
    return null;
  }

  const normalizedType = rawType ? rawType.replace(/\.\d+$/, "") : "";

  switch (normalizedType || rawType) {
    case "session.updated":
    case "session.title.updated":
      return { type: "session_updated", data: payload };
    case "session.next.prompt.admitted":
    case "session.next.prompted":
    case "session.prompted":
      return { type: "thinking", data: "Analyzing request & documents..." };
    case "session.next.text.delta":
      return { type: "text_delta", data: payload.delta || event.delta };
    case "session.next.text.ended":
      return { type: "text_end", data: payload.text };
    case "session.next.reasoning.started":
      return { type: "thinking", data: "Thinking..." };
    case "session.next.reasoning.delta":
      return { type: "reasoning_delta", data: payload.delta || event.delta };
    case "session.next.reasoning.ended":
      return { type: "reasoning_end", data: payload.text };
    case "session.next.step.started":
      return { type: "thinking", data: "Processing..." };
    case "session.next.step.ended": {
      const finish = payload.finish || event.finish;
      // If the model finished the step with tool-calls or a continuing output-limit split, keep streaming
      if (finish === "tool-calls" || payload.continuing === true) {
        return { type: "step_continuation", data: payload };
      }
      return { type: "done", data: payload };
    }
    case "session.next.tool.input.started": {
      const callID = payload.callID || event.callID || payload.id || event.id;
      const toolName = payload.name || event.name || "action";
      if (callID) toolCallNameMap.set(callID, toolName);
      return {
        type: "tool_preparing",
        data: {
          callID,
          toolName,
          preview: `Preparing ${toolName}...`,
        },
      };
    }
    case "question.asked": {
      return {
        type: "question_asked",
        data: {
          id: payload.id || event.id,
          sessionID: payload.sessionID || sessionID,
          questions: payload.questions || [],
          tool: payload.tool,
        },
      };
    }
    case "session.next.tool.called": {
      const callID = payload.callID || event.callID || payload.id || event.id;
      const toolName =
        payload.name ||
        event.name ||
        payload.tool ||
        event.tool ||
        (callID ? toolCallNameMap.get(callID) : undefined) ||
        "action";
      if (callID) toolCallNameMap.set(callID, toolName);
      const input = payload.input || event.input || {};

      if (toolName === "question" && Array.isArray(input.questions)) {
        return {
          type: "question_asked",
          data: {
            id: callID,
            sessionID,
            questions: input.questions,
          },
        };
      }

      const target =
        input.path ||
        input.TargetFile ||
        input.filePath ||
        input.targetFile ||
        input.outputPath ||
        input.output_path ||
        input.composition_id ||
        input.pattern ||
        (typeof input.command === "string" ? input.command.slice(0, 40) : undefined);
      const filePreview = target && typeof target === "string" ? target.split(/[/\\]/).pop() : undefined;
      return {
        type: "tool_start",
        data: {
          callID,
          toolName,
          args: input,
          preview: filePreview || (typeof target === "string" ? target : undefined),
        },
      };
    }
    case "question.v2.asked": {
      return {
        type: "question_asked",
        data: payload,
      };
    }
    case "question.v2.replied":
    case "question.v2.rejected": {
      return {
        type: "question_settled",
        data: payload,
      };
    }
    case "session.next.tool.progress": {
      const callID = payload.callID || event.callID || payload.id || event.id;
      const toolName =
        payload.tool ||
        event.tool ||
        payload.name ||
        event.name ||
        (callID ? toolCallNameMap.get(callID) : undefined) ||
        "action";
      return {
        type: "tool_progress",
        data: {
          callID,
          toolName,
          preview: payload.preview || event.preview || `Executing ${toolName}...`,
          percent: payload.percent ?? event.percent,
          renderedFrames: payload.renderedFrames ?? event.renderedFrames,
          totalFrames: payload.totalFrames ?? event.totalFrames,
        },
      };
    }
    case "session.next.tool.success": {
      const callID = payload.callID || event.callID || payload.id || event.id;
      const toolName =
        payload.tool ||
        event.tool ||
        payload.name ||
        event.name ||
        (callID ? toolCallNameMap.get(callID) : undefined) ||
        "action";
      if (callID) toolCallNameMap.delete(callID);
      return {
        type: "tool_live_status",
        data: {
          callID,
          toolName,
          status: "completed",
          preview: `Completed ${toolName}`,
        },
      };
    }
    case "session.next.tool.failed": {
      const callID = payload.callID || event.callID || payload.id || event.id;
      const toolName =
        payload.tool ||
        event.tool ||
        payload.name ||
        event.name ||
        (callID ? toolCallNameMap.get(callID) : undefined) ||
        "action";
      if (callID) toolCallNameMap.delete(callID);
      return {
        type: "tool_live_status",
        data: {
          callID,
          toolName,
          status: "failed",
          preview: `Failed ${toolName}`,
        },
      };
    }
    case "session.next.step.failed":
      return {
        type: "error",
        data: {
          message: payload.error?.message || event.error?.message || "An error occurred while processing your request.",
        },
      };
    case "session.error":
    case "error":
      return {
        type: "error",
        data: {
          category: payload.category || payload.error?.type || payload.type || "unknown",
          message:
            payload.error?.message ||
            payload.message ||
            event.error?.message ||
            "An error occurred while processing your request.",
          retryable: Boolean(payload.retryable),
          status: payload.status ?? undefined,
        },
      };
    case "session.execution.failed":
      return null;
    case "session.status": {
      const statusType =
        typeof payload.status === "object" && payload.status !== null
          ? payload.status.type
          : undefined;
      if (statusType === "busy") {
        return { type: "session_busy", data: payload };
      } else if (statusType === "idle") {
        return { type: "done", data: payload };
      }
      return null;
    }
    case "session.idle":
      return { type: "done", data: payload };
    case "open_document_app":
    case "open_app":
      return { type: "open_document_app", data: payload };
    case "subagent.started":
      return { type: "subagent_started", data: payload };
    case "subagent.tool.called":
      return { type: "subagent_tool_called", data: payload };
    case "subagent.tool.completed":
      return { type: "subagent_tool_completed", data: payload };
    case "subagent.completed":
      return { type: "subagent_completed", data: payload };
    default:
      return null;
  }
}

// --- Spreadsheet & Table Formula Engine ---

export async function parseTableAndStats(content: string) {
  try {
    const res = await engineFetch("/api/files/table/parse-and-stats", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ content }),
    });
    if (!res.ok) return null;
    const json = await res.json();
    return json;
  } catch {
    return null;
  }
}

// --- Provider (maps to old "providers") ---

export async function listProviders() {
  const res = await engineFetch("/api/provider");
  if (!res.ok) throw new Error(`listProviders failed: ${res.status}`);
  const json = await res.json();
  return json.data;
}

// --- Agent ---

export async function listAgents() {
  const res = await engineFetch("/api/agent");
  if (!res.ok) throw new Error(`listAgents failed: ${res.status}`);
  const json = await res.json();
  return json.data;
}

export async function getSessionJobs(
  sessionId: string,
  directory?: string,
): Promise<SessionJobRecord[]> {
  if (!sessionId) return [];
  const q = directory ? `?directory=${encodeURIComponent(directory)}` : "";
  const res = await engineFetch(`/api/session/${encodeURIComponent(sessionId)}/jobs${q}`);
  if (!res.ok) {
    if (res.status === 404) return [];
    throw new Error(`getSessionJobs failed: ${res.status}`);
  }
  const json: { data?: SessionJobRecord[] } = await res.json();
  return Array.isArray(json.data) ? json.data : [];
}

// --- Model ---

export async function listModels() {
  const res = await engineFetch("/api/model");
  if (!res.ok) throw new Error(`listModels failed: ${res.status}`);
  const json = await res.json();
  return json.data ?? [];
}

// --- Question API ---

interface PendingQuestionItem {
  id?: string;
  tool?: { callID?: string };
}

export async function fetchSessionQuestions(sessionId: string): Promise<PendingQuestionItem[]> {
  try {
    const res = await engineFetch(`/api/session/${sessionId}/question`);
    if (!res.ok) return [];
    const json = (await res.json()) as { data?: PendingQuestionItem[] };
    return json.data || [];
  } catch {
    return [];
  }
}

export async function replySessionQuestion(
  sessionId: string,
  requestId: string,
  answers: string[][]
): Promise<boolean> {
  try {
    let targetQueId = requestId.startsWith("que_") ? requestId : "";

    // If not a valid que_ ID, query active pending questions for the session
    if (!targetQueId) {
      const pending = await fetchSessionQuestions(sessionId);
      const match =
        pending.find((p) => p.id === requestId || p.tool?.callID === requestId) ||
        pending[0];
      if (match?.id) {
        targetQueId = match.id;
      }
    }

    if (!targetQueId) {
      console.warn("[replySessionQuestion] No matching question found for session:", sessionId, requestId);
      return false;
    }

    const res = await engineFetch(`/api/session/${sessionId}/question/${targetQueId}/reply`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ answers }),
    });

    if (res.ok) return true;

    // Fallback if targetQueId failed (e.g. stale): refetch pending and retry with first pending
    const retryPending = await fetchSessionQuestions(sessionId);
    const retryMatch = retryPending.find((p) => p.id !== targetQueId) || retryPending[0];
    if (retryMatch?.id) {
      const retryRes = await engineFetch(`/api/session/${sessionId}/question/${retryMatch.id}/reply`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ answers }),
      });
      return retryRes.ok;
    }

    return false;
  } catch (err) {
    console.error("[replySessionQuestion] Failed:", err);
    return false;
  }
}

export async function isSessionActive(sessionId: string): Promise<boolean> {
  try {
    const res = await engineFetch("/api/session/active");
    if (!res.ok) return false;
    const json = await res.json();
    const data = json.data || {};
    return Boolean(data[sessionId]);
  } catch {
    return false;
  }
}

export async function interruptSession(sessionId: string): Promise<boolean> {
  try {
    const res = await engineFetch(`/api/session/${sessionId}/interrupt`, {
      method: "POST",
    });
    return res.ok;
  } catch {
    return false;
  }
}

