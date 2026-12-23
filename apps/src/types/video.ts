import type { FcurveModifierSpec } from "../components/studio/timeline/motionCurveMath";

export type VideoLayerKind =
  | "background"
  | "pattern"
  | "icon"
  | "text"
  | "badge"
  | "media"
  | "audio"
  | "video";

export interface VideoLayerSpec {
  id: string;
  trackCode: string;
  label: string;
  kind: VideoLayerKind;
  content?: string;
  color?: string;
  from: number;
  durationInFrames: number;
  visible: boolean;
  isCustom?: boolean;
}

export interface CustomVideoLayerInput {
  id: string;
  label: string;
  kind?: VideoLayerKind;
  content?: string;
  color?: string;
  from?: number;
  durationInFrames?: number;
  visible?: boolean;
}

export interface LayerOffset {
  x: number;
  y: number;
}

export interface SerializedFcurveChannel {
  id: string;
  layerId: string;
  label: string;
  property: string;
  extrapolation: "constant" | "linear" | "cyclic" | "cycleWithOffset" | "bounce";
  modifiers?: FcurveModifierSpec[];
  keyframes: Array<{
    id: string;
    frame: number;
    value: number;
    interpolation: "bezier" | "linear" | "constant";
    handleType: "auto" | "aligned" | "free";
    handleLeft: [number, number];
    handleRight: [number, number];
  }>;
}

export interface SerializedNlaStrip {
  id: string;
  trackName: string;
  layerId: string;
  actionName: string;
  startFrame: number;
  endFrame: number;
  repeat: number;
  scale: number;
  blendMode: "replace" | "add";
  weight: number;
}

export interface SerializedPropertyDriver {
  id: string;
  targetLayerId: string;
  targetProp: string;
  sourceKind: "frame" | "time" | "sin" | "cos";
  frequency: number;
  multiplier: number;
  offset: number;
  clampMin?: number;
  clampMax?: number;
}

export const COLOR_HEX_MAP: Record<string, string> = {
  amber: "#F59E0B",
  orange: "#F97316",
  rose: "#F43F5E",
  pink: "#EC4899",
  fuchsia: "#D946EF",
  purple: "#A855F7",
  violet: "#7C3AED",
  indigo: "#6366F1",
  blue: "#3B82F6",
  sky: "#0EA5E9",
  cyan: "#06B6D4",
  blueprint: "#00E5FF",
  slate: "#64748B",
};

export function resolveColorToHex(input?: string, fallback = "#F97316"): string {
  if (!input) return fallback;
  const str = input.trim();
  if (str.startsWith("#")) {
    if (str.length === 4) {
      return `#${str[1]}${str[1]}${str[2]}${str[2]}${str[3]}${str[3]}`.toUpperCase();
    }
    return str.toUpperCase();
  }
  const lower = str.toLowerCase();
  if (COLOR_HEX_MAP[lower]) return COLOR_HEX_MAP[lower];
  return fallback;
}

export interface NexusVideoProps extends Record<string, unknown> {
  hookText: string;
  bodyText: string;
  authorHandle: string;
  themeColor: string;
  category: string;
  subCategory?: string;
  editorialTag?: string;
  showText?: boolean;
  showBackground?: boolean;
  isMuted?: boolean;
  customLayers?: CustomVideoLayerInput[];
  layerVisibility?: Record<string, boolean>;
  layerStartFrame?: Record<string, number>;
  layerDuration?: Record<string, number>;
  layerLabels?: Record<string, string>;
  layerColors?: Record<string, string>;
  layerTextColors?: Record<string, string>;
  layerBgColors?: Record<string, string>;
  bgStyle?: "radial" | "linear" | "vignette" | "solid" | "cyberpunk" | "blueprint";
  layerOffsets?: Record<string, LayerOffset>;
  fcurveChannels?: SerializedFcurveChannel[];
  nlaStrips?: SerializedNlaStrip[];
  propertyDrivers?: SerializedPropertyDriver[];
  orbSize?: number;
  orbBlur?: number;
  gridSize?: number;
  gridOpacity?: number;
  footerIconChar?: string;
}

export type TikTokVideoProps = NexusVideoProps;

export const defaultNexusVideoProps: NexusVideoProps = {
  hookText: "3 Morning Habits of High Performers You Never Knew",
  bodyText:
    "1. Drink 500ml of mineral water before checking your phone\n2. 10 minutes of light stretching to boost mental focus\n3. Write down your single most critical priority for today",
  authorHandle: "@nexus.creative",
  themeColor: "orange",
  category: "PRODUCTIVITY",
  subCategory: "EXECUTIVE HABITS",
  editorialTag: "NEXUS // EDITORIAL SHORT",
  showText: true,
  showBackground: true,
  layerVisibility: {},
  layerStartFrame: {},
  layerDuration: {},
  layerOffsets: {},
  layerColors: {},
};

export const defaultTikTokProps: NexusVideoProps = defaultNexusVideoProps;

export const nexusVideoSpec = {
  id: "NexusEditorialVideo",
  durationInFrames: 150,
  fps: 30,
  width: 1080,
  height: 1920,
} as const;

export function buildCompositionLayers(
  props: NexusVideoProps,
  totalFrames: number
): VideoLayerSpec[] {
  const vis = props.layerVisibility || {};
  const starts = props.layerStartFrame || {};
  const durations = props.layerDuration || {};
  const customLabels = props.layerLabels || {};
  const layerColors = props.layerColors || {};
  const showBg = props.showBackground !== false;
  const showTxt = props.showText !== false;

  const isLayerVisible = (id: string, groupEnabled: boolean, defaultVis = true) =>
    groupEnabled && (vis[id] ?? defaultVis) !== false;

  const resolveTiming = (
    id: string,
    defaultFrom: number,
    defaultDur?: number
  ) => {
    const from = Math.max(
      0,
      Math.min(totalFrames - 5, Math.round(starts[id] ?? defaultFrom))
    );
    const maxDur = Math.max(5, totalFrames - from);
    const dur = Math.max(
      5,
      Math.min(maxDur, Math.round(durations[id] ?? defaultDur ?? maxDur))
    );
    return { from, durationInFrames: dur };
  };

  const bodyLines = (props.bodyText || "")
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

  const customLayers = Array.isArray(props.customLayers)
    ? props.customLayers
    : [];

  const rawLayers: Array<Omit<VideoLayerSpec, "trackCode">> = [];

  customLayers.forEach((custom, idx) => {
    const id = custom.id || `custom-layer-${idx}`;
    const defaultStart = Math.min(totalFrames - 15, custom.from ?? 12 + idx * 10);
    rawLayers.push({
      id,
      label: custom.label || `Custom Layer #${idx + 1}`,
      kind: custom.kind || "text",
      content: custom.content ?? custom.label,
      color: layerColors[id] ?? custom.color ?? "violet",
      ...resolveTiming(id, defaultStart, custom.durationInFrames),
      visible: isLayerVisible(id, showTxt, custom.visible ?? true),
      isCustom: true,
    });
  });

  if ((props.category ?? "").trim().length > 0) {
    rawLayers.push({
      id: "hud-category",
      label: `Left Badge: // ${props.category}`,
      content: props.category,
      kind: "icon",
      color: layerColors["hud-category"] ?? "violet",
      ...resolveTiming("hud-category", 0),
      visible: isLayerVisible("hud-category", showTxt),
    });
  }

  if ((props.subCategory ?? "").trim().length > 0) {
    rawLayers.push({
      id: "hud-subcategory",
      label: `Right Label: [ ${props.subCategory} ]`,
      content: props.subCategory,
      kind: "text",
      color: layerColors["hud-subcategory"] ?? "cyan",
      ...resolveTiming("hud-subcategory", 4),
      visible: isLayerVisible("hud-subcategory", showTxt),
    });
  }

  if ((props.hookText ?? "").trim().length > 0) {
    rawLayers.push({
      id: "text-hook",
      label: `Hook Title: "${props.hookText.slice(0, 24)}..."`,
      content: props.hookText,
      kind: "text",
      color: layerColors["text-hook"] ?? "rose",
      ...resolveTiming("text-hook", 8),
      visible: isLayerVisible("text-hook", showTxt),
    });
  }

  bodyLines.forEach((line, idx) => {
    const id = `text-bullet-${idx}`;
    const defaultStart = Math.min(totalFrames - 15, 20 + idx * 14);
    const bulletDefault = idx === 0 ? "amber" : idx === 1 ? "sky" : "fuchsia";
    rawLayers.push({
      id,
      label: `Point #${idx + 1}: ${line.slice(0, 26)}`,
      kind: "text",
      content: line,
      color: layerColors[id] ?? bulletDefault,
      ...resolveTiming(id, defaultStart),
      visible: isLayerVisible(id, showTxt),
    });
  });

  if ((props.authorHandle ?? "").trim().length > 0) {
    rawLayers.push({
      id: "footer-icon",
      label: customLabels["footer-icon"] || "Avatar Icon: [⚡] Box",
      content: customLabels["footer-icon"] || "Avatar Icon: [⚡] Box",
      kind: "icon",
      color: layerColors["footer-icon"] ?? "orange",
      ...resolveTiming("footer-icon", 32),
      visible: isLayerVisible("footer-icon", showTxt),
    });
    rawLayers.push({
      id: "footer-author",
      label: `Author: ${props.authorHandle}`,
      content: props.authorHandle,
      kind: "text",
      color: layerColors["footer-author"] ?? "indigo",
      ...resolveTiming("footer-author", 36),
      visible: isLayerVisible("footer-author", showTxt),
    });
  }

  if ((props.editorialTag ?? "").trim().length > 0) {
    rawLayers.push({
      id: "footer-tag",
      label: `Footer Badge: ${props.editorialTag}`,
      content: props.editorialTag,
      kind: "icon",
      color: layerColors["footer-tag"] ?? "pink",
      ...resolveTiming("footer-tag", 40),
      visible: isLayerVisible("footer-tag", showTxt),
    });
  }

  rawLayers.push(
    {
      id: "bg-grid-pattern",
      label: customLabels["bg-grid-pattern"] || "Pattern: Blueprint Grid",
      content: customLabels["bg-grid-pattern"] || "Pattern: Blueprint Grid",
      kind: "pattern",
      color: layerColors["bg-grid-pattern"] ?? "blue",
      ...resolveTiming("bg-grid-pattern", 0),
      visible: isLayerVisible("bg-grid-pattern", showBg),
    },
    {
      id: "bg-orb-pattern",
      label: customLabels["bg-orb-pattern"] || "Pattern: Ambient Glow Orb",
      content: customLabels["bg-orb-pattern"] || "Pattern: Ambient Glow Orb",
      kind: "pattern",
      color: layerColors["bg-orb-pattern"] ?? "purple",
      ...resolveTiming("bg-orb-pattern", 0),
      visible: isLayerVisible("bg-orb-pattern", showBg),
    },
    {
      id: "bg-base",
      label: customLabels["bg-base"] || "Background: Radial Gradient",
      content: customLabels["bg-base"] || "Background: Radial Gradient",
      kind: "background",
      color: layerColors["bg-base"] ?? "slate",
      ...resolveTiming("bg-base", 0),
      visible: isLayerVisible("bg-base", showBg),
    }
  );

  const totalCount = rawLayers.length;
  return rawLayers.map((layer, index) => ({
    ...layer,
    trackCode: `V${totalCount - index}`,
  }));
}
