import { apiFetch } from "./api";
import { getTauriInternals } from "./utils";
import type {
  DesktopEngineInfo,
  DesktopFileReadResult,
  DesktopFolderTreeResult,
  DesktopMutationResult,
} from "../types/desktop";

async function postDesktopJson<T = DesktopMutationResult>(
  endpoint: string,
  body?: Record<string, unknown>,
): Promise<T | null> {
  try {
    const res = await apiFetch(endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body || {}),
    });
    if (!res.ok) return null;
    return (await res.json()) as T;
  } catch (err) {
    console.warn(`[desktopBridge] Call to ${endpoint} failed:`, err);
    return null;
  }
}

let syncedWorkspacePath = "";
let syncedWorkspacePromise: Promise<void> | null = null;

/**
 * Ensures standard HTML5/JS project subfolders (`script`, `img`, `audio`, `ref`, `output`)
 * exist inside an opened project workspace and refreshes Explorer if any were created.
 */
export async function syncWorkspaceScaffold(folderPath: string): Promise<void> {
  const clean = (folderPath || "").trim();
  if (!clean) return;
  if (clean === syncedWorkspacePath && syncedWorkspacePromise) {
    return syncedWorkspacePromise;
  }
  syncedWorkspacePath = clean;
  const run = (async () => {
    const res = await postDesktopJson<{ ok?: boolean; created?: string[] }>(
      "/api/desktop/init-workspace",
      { folderPath: clean },
    );
    if (res?.ok && typeof window !== "undefined") {
      if (Array.isArray(res.created) && res.created.length > 0) {
        window.dispatchEvent(new Event("aetheria-refresh-explorer"));
      }
      return;
    }
    if (syncedWorkspacePath === clean) {
      syncedWorkspacePath = "";
      syncedWorkspacePromise = null;
    }
  })();
  syncedWorkspacePromise = run;
  return run;
}

export function initDesktopBridge(): void {
  if (typeof window === "undefined") return;

  const existing = window.aetheriaDesktop;
  if (typeof existing?.getFolderTree === "function" && typeof existing?.pickFolder === "function") {
    return; // Already initialized by Electron or prior script
  }

  const tauri = getTauriInternals();

  window.aetheriaDesktop = {
    isDesktop: true,
    platform: "win32",
    runtime: "rust-tauri-axum",

    minimize: async () => {
      if (tauri?.invoke) {
        try { await tauri.invoke("window_minimize"); return; } catch {}
      }
    },

    maximize: async () => {
      if (tauri?.invoke) {
        try { await tauri.invoke("window_toggle_maximize"); return; } catch {}
      }
    },

    close: async () => {
      if (tauri?.invoke) {
        try { await tauri.invoke("window_close"); return; } catch {}
      }
      postDesktopJson("/api/desktop/quit").catch(() => {});
    },

    startDrag: () => {
      if (tauri?.invoke) {
        try { tauri.invoke("window_start_dragging"); } catch {}
      }
    },

    isMaximized: async () => {
      if (tauri?.invoke) {
        try {
          return Boolean(await tauri.invoke("plugin:window|is_maximized"));
        } catch {}
      }
      return false;
    },
    onMaximizedChange: () => () => {},

    pickFolder: async () => {
      // 1. Try Tauri native command first
      if (tauri?.invoke) {
        try {
          const path = await tauri.invoke("pick_folder");
          if (path && typeof path === "string") {
            return { path };
          }
        } catch (e) {
          console.warn("[desktopBridge] tauri pick_folder failed, trying Axum engine:", e);
        }
      }
      // 2. Fallback to Axum engine endpoint
      const res = await postDesktopJson("/api/desktop/pick-folder", {});
      return { path: res?.path || null };
    },

    getFolderTree: async (folderPath: string) => {
      return postDesktopJson<DesktopFolderTreeResult>("/api/desktop/folder-tree", { folderPath });
    },

    initWorkspace: async (folderPath: string) => {
      return postDesktopJson("/api/desktop/init-workspace", { folderPath });
    },

    readFile: async (filePath: string) => {
      return postDesktopJson<DesktopFileReadResult>("/api/desktop/read-file", { filePath });
    },

    writeFile: async (filePath: string, content: string) => {
      return postDesktopJson("/api/desktop/write-file", { filePath, content });
    },

    createFolder: async (folderPath: string) => {
      return postDesktopJson("/api/desktop/create-folder", { folderPath });
    },

    backupFolder: async (sourcePath?: string) => {
      const src = sourcePath || localStorage.getItem("aetheria_active_folder") || "";
      return postDesktopJson("/api/desktop/backup-folder", { sourcePath: src });
    },

    deletePath: async (targetPath: string) => {
      return postDesktopJson("/api/desktop/delete-path", { targetPath });
    },

    renamePath: async (oldPath: string, newPath: string) => {
      return postDesktopJson("/api/desktop/rename-path", { oldPath, newPath });
    },

    openPath: async (filePath: string) => {
      if (tauri?.invoke) {
        try { await tauri.invoke("open_path", { path: filePath }); return; } catch {}
      }
      return postDesktopJson("/api/desktop/open-path", { filePath });
    },

    // Legacy compatibility aliases routed to open_path / /api/desktop/open-path
    openExcelNative: async (filePath: string) => {
      if (tauri?.invoke) {
        try { await tauri.invoke("open_path", { path: filePath }); return; } catch {}
      }
      return postDesktopJson("/api/desktop/open-path", { filePath });
    },

    openWordNative: async (filePath: string) => {
      if (tauri?.invoke) {
        try { await tauri.invoke("open_path", { path: filePath }); return; } catch {}
      }
      return postDesktopJson("/api/desktop/open-path", { filePath });
    },

    openPptNative: async (filePath: string) => {
      if (tauri?.invoke) {
        try { await tauri.invoke("open_path", { path: filePath }); return; } catch {}
      }
      return postDesktopJson("/api/desktop/open-path", { filePath });
    },

    readBinaryFile: async (filePath: string) => {
      return postDesktopJson<DesktopFileReadResult>("/api/desktop/read-binary", { filePath });
    },

    readClipboardImage: async () => {
      const res = await postDesktopJson<DesktopFileReadResult>("/api/desktop/read-clipboard-image", {});
      return res?.dataUrl || null;
    },

    getEngineInfo: async () => {
      try {
        const res = await apiFetch("/api/desktop/engine-info");
        return (await res.json()) as DesktopEngineInfo;
      } catch {
        return null;
      }
    },

    ping: () => Promise.resolve("desktop"),
  };
}
