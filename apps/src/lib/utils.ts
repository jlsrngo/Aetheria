import { type ClassValue, clsx } from "clsx";
import { twMerge } from "tailwind-merge";
import type { AetheriaDesktopBridge, TauriInternals } from "../types/desktop";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function getErrorMessage(err: unknown, fallback = "Unknown error"): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === "string" && err.trim()) return err;
  if (err && typeof err === "object" && "message" in err && typeof err.message === "string") {
    return err.message;
  }
  return fallback;
}

export function getDesktopBridge(): AetheriaDesktopBridge | undefined {
  if (typeof globalThis === "undefined") return undefined;
  return globalThis.aetheriaDesktop ?? (typeof window !== "undefined" ? window.aetheriaDesktop : undefined);
}

export function getTauriInternals(): TauriInternals | undefined {
  if (typeof window === "undefined") return undefined;
  return window.__TAURI_INTERNALS__ ?? window.__TAURI__;
}
