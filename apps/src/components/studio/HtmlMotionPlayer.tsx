import React, {
  Component,
  forwardRef,
  useImperativeHandle,
  useMemo,
  useRef,
  type ErrorInfo,
} from "react";
import { AlertTriangle, RotateCcw } from "lucide-react";
import { MotionProvider } from "./MotionContext";
import { clampAudioVolume } from "./sceneAudioUtils";
import {
  type MotionPlayerHandle,
  useMotionPlayback,
} from "../../hooks/useMotionPlayback";
import { captureStageIframeFrame } from "./htmlStageBridge";

export type { MotionPlayerHandle };

interface StageBoundaryProps {
  children: React.ReactNode;
}

interface StageBoundaryState {
  error: Error | null;
}

class StageErrorBoundary extends Component<
  StageBoundaryProps,
  StageBoundaryState
> {
  state: StageBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): StageBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.warn("[HtmlMotionPlayer] Stage render error isolated:", error, info);
  }

  render() {
    if (this.state.error) {
      return (
        <div className="w-full h-full flex flex-col items-center justify-center p-8 bg-[var(--bg-panel)] text-[var(--text-primary)] text-center gap-3">
          <AlertTriangle className="w-8 h-8 text-amber-400" />
          <p className="text-sm font-semibold">Preview stage error isolated</p>
          <p className="text-xs text-[var(--text-muted)] max-w-md break-words">
            {this.state.error.message}
          </p>
          <button
            type="button"
            onClick={() => this.setState({ error: null })}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-color)] text-xs font-medium hover:bg-[var(--bg-hover)]"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            Remount Player
          </button>
        </div>
      );
    }
    return this.props.children;
  }
}

export interface HtmlMotionPlayerProps<
  TProps extends Record<string, unknown> = Record<string, unknown>
> {
  component: React.ComponentType<TProps>;
  inputProps?: TProps;
  durationInFrames: number;
  fps: number;
  compositionWidth: number;
  compositionHeight: number;
  playbackRate?: number;
  volume?: number;
  isMuted?: boolean;
  inFrame?: number | null;
  outFrame?: number | null;
  loop?: boolean;
  style?: React.CSSProperties;
  className?: string;
  onFrameUpdate?: (frame: number) => void;
  onPlayChange?: (playing: boolean) => void;
  onSeeked?: (frame: number) => void;
  onEnded?: () => void;
}

export const HtmlMotionPlayer = forwardRef<
  MotionPlayerHandle,
  HtmlMotionPlayerProps
>(function HtmlMotionPlayer(
  {
    component: StageComponent,
    inputProps,
    durationInFrames,
    fps,
    compositionWidth,
    compositionHeight,
    playbackRate = 1,
    volume: volumeProp,
    isMuted: isMutedProp,
    inFrame = null,
    outFrame = null,
    loop = true,
    style,
    className,
    onFrameUpdate,
    onPlayChange,
    onSeeked,
    onEnded,
  },
  ref
) {
  const containerRef = useRef<HTMLDivElement>(null);

  const playback = useMotionPlayback({
    durationInFrames,
    fps,
    playbackRate,
    inFrame,
    outFrame,
    loop,
    onFrameUpdate,
    onPlayChange,
    onSeeked,
    onEnded,
  });

  useImperativeHandle(
    ref,
    () => ({
      seekTo: playback.seekTo,
      play: playback.play,
      pause: playback.pause,
      toggle: playback.toggle,
      getCurrentFrame: playback.getCurrentFrame,
      isPlaying: playback.getIsPlaying,
      isMuted: () => playback.isMuted,
      mute: () => playback.setIsMuted(true),
      unmute: () => playback.setIsMuted(false),
      requestFullscreen: () => {
        const el = containerRef.current;
        if (el && el.requestFullscreen) {
          void el.requestFullscreen();
        }
      },
      captureCurrentFrame: async () => {
        const container = containerRef.current;
        if (!container) return null;

        const iframe = container.querySelector("iframe");
        if (iframe?.contentWindow) {
          return await captureStageIframeFrame(iframe, playback.getCurrentTimeSec());
        }

        const video = container.querySelector("video");
        if (video && video.videoWidth > 0 && video.videoHeight > 0) {
          try {
            const maxSide = Math.max(video.videoWidth, video.videoHeight);
            const scale = maxSide > 1280 ? 1280 / maxSide : 1;
            const c = document.createElement("canvas");
            c.width = Math.max(1, Math.round(video.videoWidth * scale));
            c.height = Math.max(1, Math.round(video.videoHeight * scale));
            const ctx = c.getContext("2d");
            if (!ctx) return null;
            ctx.drawImage(video, 0, 0, c.width, c.height);
            return c.toDataURL("image/png");
          } catch {
            return null;
          }
        }

        const directCanvas = container.querySelector("canvas");
        if (directCanvas && directCanvas.width > 0 && directCanvas.height > 0) {
          try {
            const maxSide = Math.max(directCanvas.width, directCanvas.height);
            const scale = maxSide > 1280 ? 1280 / maxSide : 1;
            const c = document.createElement("canvas");
            c.width = Math.max(1, Math.round(directCanvas.width * scale));
            c.height = Math.max(1, Math.round(directCanvas.height * scale));
            const ctx = c.getContext("2d");
            if (!ctx) return null;
            ctx.drawImage(directCanvas, 0, 0, c.width, c.height);
            return c.toDataURL("image/png");
          } catch {
            return null;
          }
        }

        return null;
      },
    }),
    [playback]
  );

  const effectiveVolume = clampAudioVolume(volumeProp ?? playback.volume);
  const effectiveMuted = isMutedProp ?? playback.isMuted;
  const safeFps = Math.max(1, fps);
  const safeDurationInFrames = Math.max(1, durationInFrames);

  const motionContextValue = useMemo(
    () => ({
      getCurrentFrame: playback.getCurrentFrame,
      subscribeFrame: playback.subscribeFrame,
      getCurrentTimeSec: playback.getCurrentTimeSec,
      subscribeTime: playback.subscribeTime,
      fps: safeFps,
      durationInFrames: safeDurationInFrames,
      width: compositionWidth,
      height: compositionHeight,
      isPlaying: playback.isPlaying,
      playbackRate,
      volume: effectiveVolume,
      isMuted: effectiveMuted,
    }),
    [
      playback.getCurrentFrame,
      playback.subscribeFrame,
      playback.getCurrentTimeSec,
      playback.subscribeTime,
      safeFps,
      safeDurationInFrames,
      compositionWidth,
      compositionHeight,
      playback.isPlaying,
      playbackRate,
      effectiveVolume,
      effectiveMuted,
    ]
  );

  return (
    <div
      ref={containerRef}
      data-html-motion-player="true"
      className={className}
      style={{
        position: "relative",
        overflow: "hidden",
        backgroundColor: "var(--bg-editor)",
        borderRadius: "var(--radius-card)",
        ...style,
      }}
    >
      <StageErrorBoundary>
        <MotionProvider value={motionContextValue}>
          <div className="w-full h-full relative">
            <StageComponent {...(inputProps ?? {})} />
          </div>
        </MotionProvider>
      </StageErrorBoundary>
    </div>
  );
});

