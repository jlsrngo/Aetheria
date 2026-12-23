import { useSyncExternalStore } from "react";


export type PanelName = "explorer" | "chat";

export interface PanelState {
  explorerOpen: boolean;
  chatOpen: boolean;
}

let state: PanelState = { explorerOpen: true, chatOpen: true };
const listeners = new Set<() => void>();

export function getPanels(): PanelState {
  return state;
}

export function setPanel(which: PanelName, open: boolean): void {
  const key = which === "explorer" ? "explorerOpen" : "chatOpen";
  if (state[key] === open) return;
  state = { ...state, [key]: open };
  for (const listener of listeners) listener();
}

export function togglePanel(which: PanelName): void {
  setPanel(which, which === "explorer" ? !state.explorerOpen : !state.chatOpen);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function usePanels(): PanelState {
  return useSyncExternalStore(subscribe, getPanels, getPanels);
}