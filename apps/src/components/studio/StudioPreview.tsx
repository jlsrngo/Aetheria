import React, { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { useStudioStore } from "../../hooks/useStudioStore";
import { ErrorBoundary } from "../common/ErrorBoundary";
import { StudioPreviewHeader } from "./preview/StudioPreviewHeader";
import { Timeline } from "./Timeline";

const RigStudioPanel = lazy(() =>
  import("./RigStudioPanel").then((m) => ({ default: m.RigStudioPanel }))
);
const RigMannequinModal = lazy(() =>
  import("./RigMannequinModal").then((m) => ({ default: m.RigMannequinModal }))
);

export const StudioPreview: React.FC<{
  importedSketchImage?: { name: string; url: string } | null;
}> = ({ importedSketchImage }) => {
  const stageContainerRef = useRef<HTMLDivElement>(null);
  const [markupMode, setMarkupMode] = useState(false);
  const [mannequinOpen, setMannequinOpen] = useState(false);
  const [reloadNonce, setReloadNonce] = useState(0);

  useEffect(() => {
    if (importedSketchImage) setMarkupMode(true);
  }, [importedSketchImage]);

  const {
    activeComposition,
    durationInFrames,
    isPlaying,
    canvas,
    actions,
  } = useStudioStore();

  useEffect(() => {
    void actions.syncFromBackend();
  }, [actions]);

  const effectiveFps = activeComposition.fps || 30;
  const numericZoom = typeof canvas.zoom === "number" ? canvas.zoom : 1;

  const handleSeek = useCallback(
    (frame: number) => {
      actions.setCurrentFrame(frame);
    },
    [actions]
  );

  const handleTogglePlay = useCallback(() => {
    if (markupMode) return;
    actions.setIsPlaying(!isPlaying);
  }, [markupMode, isPlaying, actions]);

  const handleToggleMarkupMode = useCallback(() => {
    const next = !markupMode;
    if (next) {
      actions.setIsPlaying(false);
    }
    setMarkupMode(next);
  }, [markupMode, actions]);

  const handleRequestFullscreen = useCallback(() => {
    const el = stageContainerRef.current;
    if (el && typeof el.requestFullscreen === "function") {
      void el.requestFullscreen();
    }
  }, []);

  return (
    <div className="flex-1 flex flex-col min-h-0 p-2 gap-2 bg-[var(--bg-app)]">
      <div
        ref={stageContainerRef}
        className="flex-1 flex flex-col min-h-0 rounded-[var(--radius-panel)] border border-[var(--border-color)] bg-[var(--bg-panel)] overflow-hidden"
      >
        <StudioPreviewHeader
          activeComposition={activeComposition}
          canvas={canvas}
          numericZoom={numericZoom}
          onUpdateCanvas={actions.updateCanvas}
          onRequestFullscreen={handleRequestFullscreen}
          onProjectChanged={() => {
            void actions.syncFromBackend();
            setReloadNonce((n) => n + 1);
          }}
          markupMode={markupMode}
          onToggleMarkupMode={handleToggleMarkupMode}
          onOpenMannequinPopup={() => setMannequinOpen(true)}
        />

        <ErrorBoundary
          fullScreen={false}
          fallbackTitle="3D Studio viewport failed"
          onReset={() => setReloadNonce((n) => n + 1)}
        >
          <Suspense
            fallback={
              <div className="flex-1 flex items-center justify-center text-xs text-[var(--text-secondary)]">
                Loading 3D Unified Studio...
              </div>
            }
          >
            <RigStudioPanel
              key={reloadNonce}
              markupMode={markupMode}
              onCloseMarkup={() => setMarkupMode(false)}
            />
          </Suspense>
        </ErrorBoundary>
      </div>

      {canvas.showTimeline && (
        <Timeline
          compositionId={activeComposition.id}
          durationInFrames={durationInFrames}
          fps={effectiveFps}
          isPlaying={isPlaying}
          onSeek={handleSeek}
          onTogglePlay={handleTogglePlay}
        />
      )}

      {mannequinOpen && (
        <Suspense fallback={null}>
          <RigMannequinModal
            isOpen={mannequinOpen}
            onClose={() => setMannequinOpen(false)}
          />
        </Suspense>
      )}
    </div>
  );
};
