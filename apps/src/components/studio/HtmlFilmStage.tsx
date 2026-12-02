import React, { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Film, FolderOpen } from "lucide-react";
import { useMotionConfig, useMotionFrameSubscription } from "./MotionContext";
import { SceneAudioSync } from "./SceneAudioSync";
import {
  type HtmlFilmDescriptor,
  prepareInjectedHtml,
  resolveWorkspaceAssetUrl,
} from "./htmlStageBundle";
import { apiFetch } from "../../lib/api";
import {
  STAGE_MSG_ASSET_REQUEST,
  STAGE_MSG_ASSET_RESPONSE,
  STAGE_MSG_AUDIO_EVENTS,
  STAGE_MSG_ERROR,
  STAGE_MSG_HOT_SWAP_SCRIPT,
  STAGE_MSG_READY,
  STAGE_MSG_RENDER_AT,
  STAGE_MSG_SYNC_PROPS,
  captureStageIframeFrame,
  isTrustedStageMessageSource,
  normalizeSandboxedAssetPath,
} from "./htmlStageBridge";
import { evaluateNexusMotionOverridesAt } from "./timeline/motionCurveMath";
import {
  normalizeRuntimeAudioEvents,
  type RuntimeAudioEvent,
} from "./runtimeSfxPlayer";

export {
  type HtmlFilmScene,
  type HtmlFilmScriptAsset,
  type HtmlFilmDescriptor,
  resolveWorkspaceAssetUrl,
  loadWorkspaceHtmlFilm,
  prepareInjectedHtml,
} from "./htmlStageBundle";

export interface HtmlFilmStageProps {
  film: HtmlFilmDescriptor;
  stageProps?: Record<string, unknown>;
  onRuntimeError?: (err: string | null) => void;
}

export interface HtmlFilmStageHandle {
  captureCurrentFrame: () => Promise<string | null>;
}

/**
 * Sandboxed HTML5+JS Motion Engine iframe stage synchronized via `window.renderAt(t)`.
 */
export const HtmlFilmStage = forwardRef<HtmlFilmStageHandle, HtmlFilmStageProps>(function HtmlFilmStage(
  { film, stageProps, onRuntimeError },
  ref,
) {
  const stageErrorRef = useRef<string | null>(null);
  const audioErrorRef = useRef<string | null>(null);

  const reportStageError = useCallback(
    (err: string | null) => {
      stageErrorRef.current = err;
      onRuntimeError?.(stageErrorRef.current ?? audioErrorRef.current);
    },
    [onRuntimeError]
  );

  const reportAudioError = useCallback(
    (err: string | null) => {
      audioErrorRef.current = err;
      onRuntimeError?.(stageErrorRef.current ?? audioErrorRef.current);
    },
    [onRuntimeError]
  );
  const { subscribeFrame, getCurrentFrame, subscribeTime, getCurrentTimeSec } =
    useMotionFrameSubscription();
  const { fps, width, height } = useMotionConfig();
  const stageBoxRef = useRef<HTMLDivElement>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const [iframeReady, setIframeReady] = useState(false);

  const captureCurrentFrame = useCallback(async () => {
    const safeFps = Math.max(1, fps);
    const timeSec =
      typeof getCurrentTimeSec === "function"
        ? getCurrentTimeSec()
        : getCurrentFrame() / safeFps;
    return captureStageIframeFrame(iframeRef.current, timeSec);
  }, [fps, getCurrentFrame, getCurrentTimeSec]);

  useImperativeHandle(
    ref,
    () => ({
      captureCurrentFrame,
    }),
    [captureCurrentFrame],
  );
  const [runtimeAudioEvents, setRuntimeAudioEvents] = useState<RuntimeAudioEvent[]>([]);
  const [boxSize, setBoxSize] = useState<{ w: number; h: number }>({
    w: width,
    h: height,
  });

  const srcDoc = useMemo(() => prepareInjectedHtml(film), [film]);

  useLayoutEffect(() => {
    const el = stageBoxRef.current;
    if (!el) return;
    const measure = () => {
      const w = el.clientWidth;
      const h = el.clientHeight;
      if (w > 0 && h > 0) {
        setBoxSize({ w, h });
      }
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (rect && rect.width > 0 && rect.height > 0) {
        setBoxSize({ w: rect.width, h: rect.height });
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    setIframeReady(false);
    setRuntimeAudioEvents([]);
  }, [srcDoc]);

  const fpsRef = useRef(fps);
  fpsRef.current = fps;

  useEffect(() => {
    const handleMessage = (event: MessageEvent<unknown>) => {
      const targetWin = iframeRef.current?.contentWindow;
      if (!isTrustedStageMessageSource(event.source, targetWin)) return;
      if (!event.data || typeof event.data !== "object") return;
      const msg = event.data as Record<string, unknown>;

      if (msg.type === STAGE_MSG_READY) {
        setIframeReady(true);
        reportStageError(null);
        targetWin?.postMessage(
          {
            type: STAGE_MSG_RENDER_AT,
            timeSec: getCurrentFrame() / Math.max(1, fpsRef.current),
          },
          "*",
        );
        return;
      }

      if (msg.type === STAGE_MSG_AUDIO_EVENTS) {
        setRuntimeAudioEvents(normalizeRuntimeAudioEvents(msg.events));
        return;
      }

      if (msg.type === STAGE_MSG_ERROR) {
        const message = typeof msg.message === "string" ? msg.message : "Stage script error";
        reportStageError(message);
        return;
      }

      if (msg.type === STAGE_MSG_ASSET_REQUEST) {
        const requestId = msg.id;
        const safeRel = normalizeSandboxedAssetPath(msg.path);
        const resolvedUrl = safeRel ? resolveWorkspaceAssetUrl(safeRel, film.activeDir) : null;
        if (!resolvedUrl) {
          targetWin?.postMessage(
            {
              type: STAGE_MSG_ASSET_RESPONSE,
              id: requestId,
              ok: false,
              status: 403,
              contentType: "text/plain",
              buffer: new ArrayBuffer(0),
            },
            "*",
          );
          return;
        }
        void apiFetch(resolvedUrl)
          .then(async (res) => {
            const buffer = await res.arrayBuffer();
            const contentType = res.headers.get("content-type") || "application/octet-stream";
            targetWin?.postMessage(
              {
                type: STAGE_MSG_ASSET_RESPONSE,
                id: requestId,
                ok: res.ok,
                status: res.status,
                contentType,
                buffer,
              },
              "*",
              [buffer],
            );
          })
          .catch(() => {
            targetWin?.postMessage(
              {
                type: STAGE_MSG_ASSET_RESPONSE,
                id: requestId,
                ok: false,
                status: 500,
                contentType: "text/plain",
                buffer: new ArrayBuffer(0),
              },
              "*",
            );
          });
      }
    };

    window.addEventListener("message", handleMessage);
    return () => window.removeEventListener("message", handleMessage);
  }, [film.activeDir, reportStageError]);

  useEffect(() => {
    if (!iframeReady) return;
    const safeFps = Math.max(1, fps);
    const frame = typeof getCurrentFrame === "function" ? getCurrentFrame() : 0;
    const evaluatedOverrides = evaluateNexusMotionOverridesAt(stageProps, frame, safeFps);
    iframeRef.current?.contentWindow?.postMessage(
      {
        type: STAGE_MSG_SYNC_PROPS,
        props: {
          ...(stageProps ?? {}),
          evaluatedOverrides,
        },
      },
      "*",
    );
  }, [iframeReady, stageProps, fps, getCurrentFrame]);

  useEffect(() => {
    if (!iframeReady) return;
    const safeFps = Math.max(1, fps);
    const dispatchTime = (timeSec: number) => {
      if (stageProps) {
        const frame = Math.round(timeSec * safeFps);
        const evaluatedOverrides = evaluateNexusMotionOverridesAt(stageProps, frame, safeFps);
        iframeRef.current?.contentWindow?.postMessage(
          {
            type: STAGE_MSG_SYNC_PROPS,
            props: {
              ...stageProps,
              evaluatedOverrides,
            },
          },
          "*",
        );
      }
      iframeRef.current?.contentWindow?.postMessage(
        {
          type: STAGE_MSG_RENDER_AT,
          timeSec,
        },
        "*",
      );
    };
    const initialSec =
      typeof getCurrentTimeSec === "function"
        ? getCurrentTimeSec()
        : getCurrentFrame() / safeFps;
    dispatchTime(initialSec);
    if (typeof subscribeTime === "function") {
      return subscribeTime(dispatchTime);
    }
    return subscribeFrame((nextFrame: number) => dispatchTime(nextFrame / safeFps));
  }, [fps, iframeReady, stageProps, subscribeFrame, subscribeTime, getCurrentFrame, getCurrentTimeSec]);

  useEffect(() => {
    const pushHotSwap = (rawFile: unknown, code: unknown) => {
      if (typeof rawFile !== "string" || typeof code !== "string") return;
      const clean = rawFile.replace(/\\/g, "/").toLowerCase();
      if (!clean.endsWith(".js") || clean.endsWith("aetheria-motion.js") || clean.endsWith("three.min.js")) {
        return;
      }
      reportStageError(null);
      iframeRef.current?.contentWindow?.postMessage(
        {
          type: STAGE_MSG_HOT_SWAP_SCRIPT,
          name: clean.split("/").pop() || clean,
          code,
          timeSec: getCurrentFrame() / Math.max(1, fpsRef.current),
        },
        "*",
      );
    };

    const onLiveCodeChange = (e: Event) => {
      const detail = (e as CustomEvent<{ file?: string; content?: string }>).detail;
      pushHotSwap(detail?.file, detail?.content);
    };

    const onSseFileEdited = (e: Event) => {
      const detail = (e as CustomEvent<{ file?: string; after?: string }>).detail;
      pushHotSwap(detail?.file, detail?.after);
    };

    window.addEventListener("aetheria:live-code-change", onLiveCodeChange);
    window.addEventListener("aetheria:sse-file-edited", onSseFileEdited);
    return () => {
      window.removeEventListener("aetheria:live-code-change", onLiveCodeChange);
      window.removeEventListener("aetheria:sse-file-edited", onSseFileEdited);
    };
  }, [reportStageError, getCurrentFrame]);

  const safeW = Math.max(1, width);
  const safeH = Math.max(1, height);
  const stageScale = Math.min(boxSize.w / safeW, boxSize.h / safeH);

  return (
    <div
      ref={stageBoxRef}
      className="relative w-full h-full bg-[var(--bg-editor)] overflow-hidden select-none flex items-center justify-center"
    >
      <SceneAudioSync
        scenes={film.scenes}
        activeDir={film.activeDir}
        runtimeAudioEvents={runtimeAudioEvents}
        onAudioError={reportAudioError}
      />
      <div
        style={{
          width: `${safeW}px`,
          height: `${safeH}px`,
          transform: `scale(${stageScale})`,
          transformOrigin: "center center",
          willChange: "transform",
          flexShrink: 0,
        }}
      >
        <iframe
          ref={iframeRef}
          title={film.title || "Aetheria HTML Film"}
          srcDoc={srcDoc}
          sandbox="allow-scripts"
          style={{
            width: `${safeW}px`,
            height: `${safeH}px`,
            border: "none",
            display: "block",
            pointerEvents: "none",
            background: "var(--bg-editor)",
          }}
        />
      </div>
    </div>
  );
});

export interface EmptyHtmlStageProps {
  activeFolder?: string | null;
}

/**
 * Empty IDE stage placeholder shown when no folder or HTML film is loaded.
 */
export const EmptyHtmlStage: React.FC<EmptyHtmlStageProps> = ({
  activeFolder,
}) => (
  <div className="w-full h-full flex flex-col items-center justify-center bg-[var(--bg-editor)] text-[var(--text-primary)] px-10 text-center select-none border border-[var(--border-color)]">
    <div className="w-16 h-16 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-color)] flex items-center justify-center mb-5">
      {activeFolder ? (
        <Film className="w-7 h-7 text-[var(--text-primary)]" />
      ) : (
        <FolderOpen className="w-7 h-7 text-[var(--text-muted)]" />
      )}
    </div>
    <p className="text-xl font-semibold tracking-tight text-[var(--text-primary)] mb-2">
      {activeFolder ? "No HTML Motion Film in Active Folder" : "No Project Folder Open"}
    </p>
    <p className="text-sm text-[var(--text-muted)] max-w-md leading-relaxed">
      {activeFolder
        ? `Create index.html + script/scene1.js inside "${activeFolder}", or ask the AI assistant in Chat to generate your HTML5 + JS video.`
        : "Open a project folder from the Explorer or File menu. Each project stays cleanly isolated from the Aetheria IDE."}
    </p>
  </div>
);

export function createHtmlFilmComponent(
  film: HtmlFilmDescriptor,
  onRuntimeError?: (err: string | null) => void
): React.FC<Record<string, unknown>> {
  const BoundHtmlFilmStage: React.FC<Record<string, unknown>> = (stageProps) => (
    <HtmlFilmStage film={film} stageProps={stageProps} onRuntimeError={onRuntimeError} />
  );
  BoundHtmlFilmStage.displayName = "BoundHtmlFilmStage";
  return BoundHtmlFilmStage;
}
