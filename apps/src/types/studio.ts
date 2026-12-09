import type { NexusVideoProps } from "./video";

export type StudioThemeColor = "orange" | "indigo" | "violet" | "rose" | "amber" | "cyan";

export interface StudioComposition {
  id: string;
  name: string;
  folder: string;
  ratio: "9:16" | "1:1" | "16:9";
  duration: number; // in seconds
  fps: number;
  width: number;
  height: number;
  props: NexusVideoProps;
}

export interface StudioStaticAsset {
  id: string;
  name: string;
  type: "video" | "audio" | "image" | "data";
  size: string;
  bytes: number;
  path: string;
  relativePath: string;
}

export interface StudioRenderJob {
  renderId: string;
  compositionId: string;
  status: "pending" | "rendering" | "done" | "error";
  percent: number;
  renderedFrames: number;
  totalFrames: number;
  outputPath?: string;
  error?: string;
  createdAt: number;
}

export interface StudioSubtitleCue {
  id: string;
  startFrame: number;
  endFrame: number;
  startSec: number;
  endSec: number;
  text: string;
  words: string[];
  highlightKeyword?: string | null;
  color: string;
  scale: number;
}

export interface StudioGpuTelemetry {
  encoder: string;
  gpuVendor: string;
  gpuName: string;
  hardwareAccelerated: boolean;
  supportedCodecs: string[];
  memoryMb: number;
}

export interface StudioCanvasSettings {
  zoom: "fit" | number;
  panX?: number;
  panY?: number;
  showMinimap?: boolean;
  showGuides: boolean;
  showRulers: boolean;
  showGrid: boolean;
  gridCols: number;
  gridRows: number;
  showCheckerboard: boolean;
  showTimeline: boolean;
  loop: boolean;
  playbackRate: 0.5 | 1 | 1.5 | 2;
  volume?: number;
  isMuted?: boolean;
  inFrame: number | null;
  outFrame: number | null;
}

export interface StudioProjectInfo {
  id: string;
  title: string;
  relativePath: string;
  hasManifest: boolean;
  sceneCount: number;
  duration: number;
  updatedAtMs: number;
}

export interface StudioProjectsState {
  activeProject: string | null;
  projects: StudioProjectInfo[];
}

