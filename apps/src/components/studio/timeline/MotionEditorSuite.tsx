import React, { useEffect, useMemo, useRef, useState } from "react";
import { Plus, Trash2, Activity, Layers, Sliders, Cpu } from "lucide-react";
import { cn } from "../../../lib/utils";
import type { VideoLayerSpec } from "../../../types/video";
import {
  recomputeKeyframeHandles,
  type AnimationKeyframe,
  type FcurveChannel,
  type FcurveExtrapolation,
  type KeyframeHandleType,
  type NlaStrip,
  type PropertyDriver,
  type StudioTimelineEditorMode,
} from "./motionCurveMath";
import {
  channelValueKey,
  sampleMotion,
  type MotionSampleResponse,
} from "./motionSampleClient";

interface MotionEditorSuiteProps {
  mode: Exclude<StudioTimelineEditorMode, "tracks">;
  onModeChange: (next: StudioTimelineEditorMode) => void;
  layers: VideoLayerSpec[];
  durationInFrames: number;
  fps: number;
  currentFrame: number;
  channels: FcurveChannel[];
  nlaStrips: NlaStrip[];
  drivers: PropertyDriver[];
  onSeek: (frame: number) => void;
  onChangeChannels: (next: FcurveChannel[]) => void;
  onChangeNlaStrips: (next: NlaStrip[]) => void;
  onChangeDrivers: (next: PropertyDriver[]) => void;
}

const SVG_W = 680;
const SVG_H = 148;
const PAD_X = 24;
const PAD_Y = 16;

export const MotionEditorSuite: React.FC<MotionEditorSuiteProps> = ({
  mode,
  onModeChange,
  layers,
  durationInFrames,
  fps,
  currentFrame,
  channels,
  nlaStrips,
  drivers,
  onSeek,
  onChangeChannels,
  onChangeNlaStrips,
  onChangeDrivers,
}) => {
  const [selectedChannelId, setSelectedChannelId] = useState<string>(channels[0]?.id ?? "");
  const [selectedKfId, setSelectedKfId] = useState<string>(channels[0]?.keyframes[0]?.id ?? "");
  const svgRef = useRef<SVGSVGElement | null>(null);

  const activeChannel = useMemo(
    () => channels.find((c) => c.id === selectedChannelId) ?? channels[0],
    [channels, selectedChannelId],
  );

  const selectedKf = useMemo(
    () => activeChannel?.keyframes.find((k) => k.id === selectedKfId) ?? activeChannel?.keyframes[0],
    [activeChannel, selectedKfId],
  );

  const lastFrame = Math.max(1, durationInFrames - 1);

  // K-MOT14: all curve/driver values come from Rust `core/motion`
  // (`POST /api/studio/motion/sample`); TS never evaluates curves locally.
  // If the engine is unreachable, we fall back to the raw keyframe points.
  const [sampled, setSampled] = useState<MotionSampleResponse | null>(null);
  useEffect(() => {
    let cancelled = false;
    const safeFps = Math.max(1, fps);
    sampleMotion({
      t: currentFrame / safeFps,
      fps: safeFps,
      samples: 65,
      range: [0, lastFrame / safeFps],
      channels,
      drivers,
    }).then((res) => {
      if (!cancelled) setSampled(res);
    });
    return () => {
      cancelled = true;
    };
  }, [channels, drivers, currentFrame, fps, lastFrame]);

  const fallbackLinearValue = (ch: FcurveChannel, frame: number): number => {
    const kfs = [...ch.keyframes].sort((a, b) => a.frame - b.frame);
    if (kfs.length === 0) return 0;
    if (frame <= kfs[0].frame) return kfs[0].value;
    if (frame >= kfs[kfs.length - 1].frame) return kfs[kfs.length - 1].value;
    for (let i = 0; i < kfs.length - 1; i += 1) {
      const a = kfs[i];
      const b = kfs[i + 1];
      if (frame >= a.frame && frame <= b.frame) {
        const u = (frame - a.frame) / Math.max(1e-4, b.frame - a.frame);
        return a.value + (b.value - a.value) * u;
      }
    }
    return 0;
  };

  const valueBounds = useMemo(() => {
    if (!activeChannel || activeChannel.keyframes.length === 0) {
      return { minV: 0, maxV: 1 };
    }
    let minV = Infinity;
    let maxV = -Infinity;
    for (const k of activeChannel.keyframes) {
      minV = Math.min(minV, k.value, k.value + k.handleLeft[1], k.value + k.handleRight[1]);
      maxV = Math.max(maxV, k.value, k.value + k.handleLeft[1], k.value + k.handleRight[1]);
    }
    if (Math.abs(maxV - minV) < 0.1) {
      minV -= 0.5;
      maxV += 0.5;
    }
    const pad = (maxV - minV) * 0.15;
    return { minV: minV - pad, maxV: maxV + pad };
  }, [activeChannel]);

  const toSvgX = (frame: number) =>
    PAD_X + (Math.max(0, Math.min(lastFrame, frame)) / lastFrame) * (SVG_W - PAD_X * 2);
  const toSvgY = (val: number) => {
    const norm = (val - valueBounds.minV) / Math.max(1e-4, valueBounds.maxV - valueBounds.minV);
    return SVG_H - PAD_Y - norm * (SVG_H - PAD_Y * 2);
  };

  const curvePath = useMemo(() => {
    if (!activeChannel) return "";
    const parts: string[] = [];
    const series = sampled?.series[channelValueKey(activeChannel)];
    if (series && series.length > 1) {
      const safeFps = Math.max(1, fps);
      series.forEach(([tSec, v], i) => {
        parts.push(`${i === 0 ? "M" : "L"}${toSvgX(tSec * safeFps).toFixed(1)},${toSvgY(v).toFixed(1)}`);
      });
      return parts.join(" ");
    }
    // Engine unreachable: draw the raw keyframe points only.
    const kfs = [...activeChannel.keyframes].sort((a, b) => a.frame - b.frame);
    kfs.forEach((k, i) => {
      parts.push(`${i === 0 ? "M" : "L"}${toSvgX(k.frame).toFixed(1)},${toSvgY(k.value).toFixed(1)}`);
    });
    return parts.join(" ");
  }, [activeChannel, sampled, fps, lastFrame, valueBounds]);

  const updateChannel = (channelId: string, updater: (ch: FcurveChannel) => FcurveChannel) => {
    onChangeChannels(channels.map((c) => (c.id === channelId ? updater(c) : c)));
  };

  const startDragKeyframe = (e: React.PointerEvent, channel: FcurveChannel, kf: AnimationKeyframe) => {
    e.preventDefault();
    e.stopPropagation();
    setSelectedKfId(kf.id);
    const svgEl = svgRef.current;
    if (!svgEl) return;

    const moveHandler = (ev: PointerEvent) => {
      const rect = svgEl.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const rx = ((ev.clientX - rect.left) / rect.width) * SVG_W;
      const ry = ((ev.clientY - rect.top) / rect.height) * SVG_H;
      const nextFrame = Math.round(
        Math.max(0, Math.min(lastFrame, ((rx - PAD_X) / (SVG_W - PAD_X * 2)) * lastFrame)),
      );
      const normY = 1 - (ry - PAD_Y) / (SVG_H - PAD_Y * 2);
      const nextValue = Number(
        (valueBounds.minV + normY * (valueBounds.maxV - valueBounds.minV)).toFixed(2),
      );
      updateChannel(channel.id, (ch) => ({
        ...ch,
        keyframes: recomputeKeyframeHandles(
          ch.keyframes.map((item) =>
            item.id === kf.id ? { ...item, frame: nextFrame, value: nextValue } : item,
          ),
        ),
      }));
      onSeek(nextFrame);
    };

    const upHandler = () => {
      window.removeEventListener("pointermove", moveHandler);
      window.removeEventListener("pointerup", upHandler);
    };
    window.addEventListener("pointermove", moveHandler);
    window.addEventListener("pointerup", upHandler);
  };

  const insertKeyframeAtCurrent = () => {
    if (!activeChannel) return;
    const sampledVal = sampled?.values[channelValueKey(activeChannel)];
    const val = Number((sampledVal ?? fallbackLinearValue(activeChannel, currentFrame)).toFixed(2));
    const existing = activeChannel.keyframes.find((k) => Math.abs(k.frame - currentFrame) < 1);
    const id = existing?.id || `kf-${Date.now()}`;
    updateChannel(activeChannel.id, (ch) => {
      const filtered = ch.keyframes.filter((k) => k.id !== id);
      return {
        ...ch,
        keyframes: recomputeKeyframeHandles([
          ...filtered,
          {
            id,
            frame: currentFrame,
            value: val,
            interpolation: "bezier",
            handleType: "auto",
            handleLeft: [-4, 0],
            handleRight: [4, 0],
          },
        ]),
      };
    });
    setSelectedKfId(id);
  };

  const deleteSelectedKeyframe = () => {
    if (!activeChannel || !selectedKf || activeChannel.keyframes.length <= 1) return;
    updateChannel(activeChannel.id, (ch) => ({
      ...ch,
      keyframes: recomputeKeyframeHandles(ch.keyframes.filter((k) => k.id !== selectedKf.id)),
    }));
  };

  const activeValueNow = activeChannel
    ? (
        sampled?.values[channelValueKey(activeChannel)] ??
        fallbackLinearValue(activeChannel, currentFrame)
      ).toFixed(2)
    : "0.00";

  return (
    <div
      data-testid="motion-editor-suite"
      className="flex-1 min-h-0 flex flex-col bg-[var(--bg-editor)] border-t border-[var(--border-color)] overflow-hidden"
    >
      {/* Mode Sub-Navigation */}
      <div className="h-8 px-2.5 flex items-center justify-between gap-2 border-b border-[var(--border-color)] bg-[var(--bg-card)] shrink-0">
        <div className="flex items-center gap-1">
          {(
            [
              { id: "graph", label: "Graph Editor", Icon: Activity },
              { id: "dope", label: "Dope Sheet", Icon: Layers },
              { id: "nla", label: "NLA Strips", Icon: Sliders },
              { id: "drivers", label: "Drivers", Icon: Cpu },
            ] as const
          ).map(({ id, label, Icon }) => (
            <button
              key={id}
              type="button"
              data-testid={`motion-tab-${id}`}
              onClick={() => onModeChange(id)}
              className={cn(
                "h-6 px-2.5 rounded-md text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer",
                mode === id
                  ? "bg-[#cf6613] text-white"
                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]",
              )}
            >
              <Icon className="w-3 h-3" />
              <span>{label}</span>
            </button>
          ))}
        </div>

        <div className="flex items-center gap-2 text-[11px] font-mono text-[var(--text-muted)]">
          <span>
            F{currentFrame} / {lastFrame}
          </span>
          {activeChannel && (
            <span data-testid="graph-live-value" className="text-[var(--text-primary)] font-semibold">
              {activeChannel.property}: {activeValueNow}
            </span>
          )}
          <button
            type="button"
            data-testid="motion-back-to-tracks"
            onClick={() => onModeChange("tracks")}
            className="h-6 px-2 rounded border border-[var(--border-color)] bg-[var(--bg-panel)] hover:bg-[var(--bg-hover)] text-[10px] text-[var(--text-primary)] cursor-pointer"
          >
            Track View
          </button>
        </div>
      </div>

      {/* Mode 1: Graph Editor */}
      {mode === "graph" && activeChannel && (
        <div data-testid="graph-editor-panel" className="flex-1 min-h-0 flex gap-2 p-2 overflow-hidden">
          <div className="w-52 shrink-0 flex flex-col gap-1.5 pr-2 border-r border-[var(--border-color)] overflow-y-auto text-[11px]">
            <label className="text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
              Channel
            </label>
            <select
              aria-label="F-Curve Channel"
              value={activeChannel.id}
              onChange={(e) => setSelectedChannelId(e.target.value)}
              className="px-2 py-1 rounded bg-[var(--bg-card)] border border-[var(--border-color)] text-[var(--text-primary)]"
            >
              {channels.map((ch) => (
                <option key={ch.id} value={ch.id}>
                  {ch.label}
                </option>
              ))}
            </select>

            <label className="text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)] mt-1">
              Extrapolation
            </label>
            <select
              aria-label="F-Curve Extrapolation"
              value={activeChannel.extrapolation}
              onChange={(e) =>
                updateChannel(activeChannel.id, (ch) => ({
                  ...ch,
                  extrapolation: e.target.value as FcurveExtrapolation,
                }))
              }
              className="px-2 py-1 rounded bg-[var(--bg-card)] border border-[var(--border-color)] text-[var(--text-primary)]"
            >
              <option value="constant">Constant</option>
              <option value="linear">Linear</option>
              <option value="cyclic">Cyclic</option>
            </select>

            {selectedKf && (
              <>
                <label className="text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)] mt-1">
                  Handle Mode
                </label>
                <div className="grid grid-cols-3 gap-1">
                  {(["auto", "aligned", "free"] as KeyframeHandleType[]).map((ht) => (
                    <button
                      key={ht}
                      type="button"
                      onClick={() =>
                        updateChannel(activeChannel.id, (ch) => ({
                          ...ch,
                          keyframes: recomputeKeyframeHandles(
                            ch.keyframes.map((k) =>
                              k.id === selectedKf.id ? { ...k, handleType: ht } : k,
                            ),
                          ),
                        }))
                      }
                      className={cn(
                        "py-1 rounded text-[10px] border cursor-pointer capitalize",
                        selectedKf.handleType === ht
                          ? "bg-[#cf6613] text-white border-[#e07b27]"
                          : "bg-[var(--bg-card)] text-[var(--text-secondary)] border-[var(--border-color)]",
                      )}
                    >
                      {ht}
                    </button>
                  ))}
                </div>
              </>
            )}

            <div className="flex items-center gap-1 mt-auto pt-1">
              <button
                type="button"
                data-testid="graph-insert-kf"
                onClick={insertKeyframeAtCurrent}
                className="flex-1 py-1 px-2 rounded bg-[var(--bg-card)] hover:bg-[var(--bg-hover)] border border-[var(--border-color)] text-[10px] font-medium flex items-center justify-center gap-1 cursor-pointer"
              >
                <Plus className="w-3 h-3" /> Keyframe
              </button>
              <button
                type="button"
                onClick={deleteSelectedKeyframe}
                disabled={activeChannel.keyframes.length <= 1}
                aria-label="Delete Keyframe"
                className="p-1 rounded bg-[var(--bg-card)] hover:bg-[var(--bg-hover)] border border-[var(--border-color)] text-[var(--text-secondary)] disabled:opacity-40 cursor-pointer"
              >
                <Trash2 className="w-3 h-3" />
              </button>
            </div>
          </div>

          <div className="flex-1 min-w-0 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded overflow-hidden relative">
            <svg
              ref={svgRef}
              data-testid="graph-editor-svg"
              viewBox={`0 0 ${SVG_W} ${SVG_H}`}
              className="w-full h-full select-none"
            >
              {/* Grid lines */}
              {[0.25, 0.5, 0.75].map((u) => (
                <line
                  key={u}
                  x1={PAD_X}
                  x2={SVG_W - PAD_X}
                  y1={PAD_Y + u * (SVG_H - PAD_Y * 2)}
                  y2={PAD_Y + u * (SVG_H - PAD_Y * 2)}
                  stroke="currentColor"
                  strokeOpacity={0.12}
                  strokeDasharray="3 3"
                />
              ))}

              {/* Playhead */}
              <line
                x1={toSvgX(currentFrame)}
                x2={toSvgX(currentFrame)}
                y1={0}
                y2={SVG_H}
                stroke="#cf6613"
                strokeWidth={1.5}
              />

              {/* F-Curve Path */}
              <path d={curvePath} fill="none" stroke="#3B82F6" strokeWidth={2.2} />

              {/* Bézier Handles + Draggable Keyframes */}
              {activeChannel.keyframes.map((kf, idx) => {
                const kx = toSvgX(kf.frame);
                const ky = toSvgY(kf.value);
                const isSel = kf.id === selectedKf?.id;
                const lx = toSvgX(kf.frame + kf.handleLeft[0]);
                const ly = toSvgY(kf.value + kf.handleLeft[1]);
                const rx = toSvgX(kf.frame + kf.handleRight[0]);
                const ry = toSvgY(kf.value + kf.handleRight[1]);
                return (
                  <g key={kf.id}>
                    {isSel && kf.interpolation === "bezier" && (
                      <>
                        <line x1={kx} y1={ky} x2={lx} y2={ly} stroke="#94A3B8" strokeWidth={1} />
                        <line x1={kx} y1={ky} x2={rx} y2={ry} stroke="#94A3B8" strokeWidth={1} />
                        <circle cx={lx} cy={ly} r={3.5} fill="#94A3B8" />
                        <circle cx={rx} cy={ry} r={3.5} fill="#94A3B8" />
                      </>
                    )}
                    <rect
                      data-testid={`graph-kf-${idx}`}
                      x={kx - 5}
                      y={ky - 5}
                      width={10}
                      height={10}
                      transform={`rotate(45 ${kx} ${ky})`}
                      fill={isSel ? "#cf6613" : "#FAFAFA"}
                      stroke="#1E293B"
                      strokeWidth={1.5}
                      className="cursor-grab active:cursor-grabbing"
                      onPointerDown={(e) => startDragKeyframe(e, activeChannel, kf)}
                    />
                  </g>
                );
              })}
            </svg>
          </div>
        </div>
      )}

      {/* Mode 2: Dope Sheet */}
      {mode === "dope" && (
        <div data-testid="dope-sheet-panel" className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1.5">
          {channels.map((ch) => (
            <div
              key={ch.id}
              className="h-8 flex items-center gap-2 px-2 rounded bg-[var(--bg-card)] border border-[var(--border-color)]"
            >
              <span className="w-44 truncate text-[11px] font-medium text-[var(--text-primary)]">
                {ch.label}
              </span>
              <div className="flex-1 relative h-5 bg-[var(--bg-panel)] rounded border border-[var(--border-color)]">
                <div
                  className="absolute top-0 bottom-0 w-0.5 bg-[#cf6613]"
                  style={{ left: `${(currentFrame / lastFrame) * 100}%` }}
                />
                {ch.keyframes.map((kf, idx) => (
                  <button
                    key={kf.id}
                    type="button"
                    data-testid={`dope-kf-${ch.id}-${idx}`}
                    title={`F${kf.frame} = ${kf.value}`}
                    onClick={() => {
                      setSelectedChannelId(ch.id);
                      setSelectedKfId(kf.id);
                      onSeek(kf.frame);
                    }}
                    className="absolute top-1/2 -translate-y-1/2 -translate-x-1/2 w-2.5 h-2.5 rotate-45 bg-[#3B82F6] border border-[#1E293B] hover:bg-[#cf6613] cursor-pointer"
                    style={{ left: `${(kf.frame / lastFrame) * 100}%` }}
                  />
                ))}
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Mode 3: NLA Strips */}
      {mode === "nla" && (
        <div data-testid="nla-editor-panel" className="flex-1 min-h-0 overflow-y-auto p-2 space-y-2">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-semibold text-[var(--text-muted)]">
              Non-Linear Animation (NLA) Action Strips
            </span>
            <button
              type="button"
              data-testid="nla-add-strip"
              onClick={() =>
                onChangeNlaStrips([
                  ...nlaStrips,
                  {
                    id: `nla-${Date.now()}`,
                    trackName: `Track ${nlaStrips.length + 1}`,
                    layerId: layers[0]?.id || "comp-root",
                    actionName: "walk",
                    startFrame: Math.min(currentFrame, Math.max(0, lastFrame - 30)),
                    endFrame: Math.min(lastFrame, currentFrame + 30),
                    repeat: 1,
                    scale: 1,
                    blendMode: "replace",
                    weight: 1,
                  },
                ])
              }
              className="h-6 px-2.5 rounded bg-[#cf6613] text-white text-[11px] font-medium flex items-center gap-1 cursor-pointer"
            >
              <Plus className="w-3 h-3" /> Add Strip
            </button>
          </div>
          {nlaStrips.map((strip, idx) => {
            // Display state only (strip span incl. repeat/scale); pose
            // evaluation itself is Rust-side (K-MOT14).
            const totalLen =
              Math.max(1, (strip.endFrame - strip.startFrame) * Math.max(0.1, strip.scale)) *
              Math.max(1, strip.repeat);
            const active = currentFrame >= strip.startFrame && currentFrame <= strip.startFrame + totalLen;
            return (
              <div
                key={strip.id}
                data-testid={`nla-strip-${idx}`}
                className="flex flex-wrap items-center gap-2 p-2 rounded bg-[var(--bg-card)] border border-[var(--border-color)] text-[11px]"
              >
                <span className="font-semibold text-[var(--text-primary)] w-24 truncate">
                  {strip.actionName}
                </span>
                <label className="flex items-center gap-1 text-[var(--text-muted)]">
                  Start
                  <input
                    type="number"
                    value={strip.startFrame}
                    onChange={(e) =>
                      onChangeNlaStrips(
                        nlaStrips.map((s) =>
                          s.id === strip.id ? { ...s, startFrame: Number(e.target.value) || 0 } : s,
                        ),
                      )
                    }
                    className="w-14 px-1.5 py-0.5 rounded bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-primary)]"
                  />
                </label>
                <label className="flex items-center gap-1 text-[var(--text-muted)]">
                  Repeat
                  <input
                    type="number"
                    min={1}
                    max={20}
                    value={strip.repeat}
                    onChange={(e) =>
                      onChangeNlaStrips(
                        nlaStrips.map((s) =>
                          s.id === strip.id ? { ...s, repeat: Math.max(1, Number(e.target.value) || 1) } : s,
                        ),
                      )
                    }
                    className="w-12 px-1.5 py-0.5 rounded bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-primary)]"
                  />
                </label>
                <label className="flex items-center gap-1 text-[var(--text-muted)]">
                  Scale
                  <input
                    type="number"
                    step={0.1}
                    min={0.2}
                    max={5}
                    value={strip.scale}
                    onChange={(e) =>
                      onChangeNlaStrips(
                        nlaStrips.map((s) =>
                          s.id === strip.id ? { ...s, scale: Math.max(0.2, Number(e.target.value) || 1) } : s,
                        ),
                      )
                    }
                    className="w-14 px-1.5 py-0.5 rounded bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-primary)]"
                  />
                </label>
                <span
                  className={cn(
                    "ml-auto px-2 py-0.5 rounded text-[10px] font-mono",
                    active ? "bg-[#cf6613] text-white" : "bg-[var(--bg-panel)] text-[var(--text-muted)]",
                  )}
                >
                  {active ? "ACTIVE" : "IDLE"}
                </span>
              </div>
            );
          })}
        </div>
      )}

      {/* Mode 4: Drivers (Safe Declarative Expressions, Zero eval) */}
      {mode === "drivers" && (
        <div data-testid="drivers-editor-panel" className="flex-1 min-h-0 overflow-y-auto p-2 space-y-2">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-semibold text-[var(--text-muted)]">
              Declarative Property Drivers (Safe Sine/Cos/Time Expressions)
            </span>
            <button
              type="button"
              data-testid="driver-add-btn"
              onClick={() =>
                onChangeDrivers([
                  ...drivers,
                  {
                    id: `drv-${Date.now()}`,
                    targetLayerId: layers[0]?.id || "comp-root",
                    targetProp: "offsetY",
                    sourceKind: "sin",
                    frequency: 1,
                    multiplier: 18,
                    offset: 0,
                  },
                ])
              }
              className="h-6 px-2.5 rounded bg-[#cf6613] text-white text-[11px] font-medium flex items-center gap-1 cursor-pointer"
            >
              <Plus className="w-3 h-3" /> Add Driver
            </button>
          </div>
          {drivers.map((drv, idx) => {
            const evaluated = sampled?.drivers[drv.id] ?? 0;
            return (
              <div
                key={drv.id}
                data-testid={`driver-row-${idx}`}
                className="flex flex-wrap items-center gap-2 p-2 rounded bg-[var(--bg-card)] border border-[var(--border-color)] text-[11px]"
              >
                <select
                  aria-label="Driver Source"
                  value={drv.sourceKind}
                  onChange={(e) =>
                    onChangeDrivers(
                      drivers.map((d) =>
                        d.id === drv.id
                          ? { ...d, sourceKind: e.target.value as PropertyDriver["sourceKind"] }
                          : d,
                      ),
                    )
                  }
                  className="px-1.5 py-0.5 rounded bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-primary)]"
                >
                  <option value="sin">sin(t)</option>
                  <option value="cos">cos(t)</option>
                  <option value="time">time (s)</option>
                  <option value="frame">frame</option>
                </select>
                <label className="flex items-center gap-1 text-[var(--text-muted)]">
                  Amp
                  <input
                    type="number"
                    value={drv.multiplier}
                    onChange={(e) =>
                      onChangeDrivers(
                        drivers.map((d) =>
                          d.id === drv.id ? { ...d, multiplier: Number(e.target.value) || 0 } : d,
                        ),
                      )
                    }
                    className="w-14 px-1.5 py-0.5 rounded bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-primary)]"
                  />
                </label>
                <label className="flex items-center gap-1 text-[var(--text-muted)]">
                  Offset
                  <input
                    type="number"
                    value={drv.offset}
                    onChange={(e) =>
                      onChangeDrivers(
                        drivers.map((d) =>
                          d.id === drv.id ? { ...d, offset: Number(e.target.value) || 0 } : d,
                        ),
                      )
                    }
                    className="w-14 px-1.5 py-0.5 rounded bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-primary)]"
                  />
                </label>
                <span
                  data-testid={`driver-live-value-${idx}`}
                  className="ml-auto font-mono text-[var(--text-primary)] font-semibold"
                >
                  {drv.targetProp} = {evaluated.toFixed(2)}
                </span>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
