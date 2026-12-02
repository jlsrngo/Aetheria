/// <reference types="vite/client" />
import type { AetheriaDesktopBridge, TauriInternals } from "./types/desktop";

declare global {
  interface Window {
    aetheriaDesktop?: AetheriaDesktopBridge;
    __TAURI_INTERNALS__?: TauriInternals;
    __TAURI__?: TauriInternals;
  }

  // eslint-disable-next-line no-var
  var aetheriaDesktop: AetheriaDesktopBridge | undefined;
}

export {};
