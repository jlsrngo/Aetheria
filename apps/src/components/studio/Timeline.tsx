import { useMemo, useState } from "react";
import { toast } from "sonner";
import { useStudioCurrentFrame, useStudioStore } from "../../hooks/useStudioStore";
import { useTimelineActions } from "../../hooks/useTimelineActions";
import { useTimelineInteractions } from "../../hooks/useTimelineInteractions";
import { type VideoLayerSpec } from "../../types/video";
import { ClipEditModal } from "./ClipEditModal";
import { TimelineHeaderToolbar } from "./timeline/TimelineHeaderToolbar";
import { TimelineTrackSidebar } from "./timeline/TimelineTrackSidebar";
import { TimelineClipLanes } from "./timeline/TimelineClipLanes";
import { MotionEditorSuite } from "./timeline/MotionEditorSuite";
import {
  buildDefaultFcurveChannels,
  type FcurveChannel,
  type NlaStrip,
  type PropertyDriver,
  type StudioTimelineEditorMode,
} from "./timeline/motionCurveMath";
import { channelValueKey, sampleMotion } from "./timeline/motionSampleClient";

interface TimelineProps {
  compositionId: string;
  durationInFrames: number;
  fps: number;
  currentFrame?: number;
  isPlaying: boolean;
  onSeek: (frame: number) => void;
  onTogglePlay: () => void;
}

export const Timeline: React.FC<TimelineProps> = ({
  durationInFrames,
  fps,
  currentFrame: currentFrameProp,
  isPlaying,
  onSeek,
  onTogglePlay,
}) => {
  const storeFrame = useStudioCurrentFrame();
  const currentFrame = currentFrameProp ?? storeFrame;
  const {
    activeComposition,
    canvas,
    subtitleCues,
    renderJobs,
    actions,
  } = useStudioStore();

  const [isTimelineCollapsed, setIsTimelineCollapsed] = useState<boolean>(false);
  const [timelineZoom, setTimelineZoom] = useState<number>(0);
  const [selectedLayerId, setSelectedLayerId] = useState<string | null>(null);
  const [modalLayer, setModalLayer] = useState<VideoLayerSpec | null>(null);
  const [editorMode, setEditorMode] = useState<StudioTimelineEditorMode>("tracks");

  const lastFrame = Math.max(0, durationInFrames - 1);
  const progress = lastFrame === 0 ? 0 : currentFrame / lastFrame;

  const baseLayers = useMemo<VideoLayerSpec[]>(() => [], []);

  const timelineActions = useTimelineActions({
    activeComposition,
    canvas,
    renderJobs,
    actions,
    layers: baseLayers,
    durationInFrames,
    lastFrame,
    currentFrame,
    selectedLayerId,
    setSelectedLayerId,
  });

  const interactions = useTimelineInteractions({
    durationInFrames,
    lastFrame,
    currentFrame,
    timelineZoom,
    isSnapping: true,
    canvas,
    layers: baseLayers,
    layerStartFrame: activeComposition.props.layerStartFrame,
    layerDuration: activeComposition.props.layerDuration,
    onSeek,
    setSelectedLayerId,
    updateActiveProps: actions.updateActiveProps,
    onUndo: actions.undoProps,
    onRedo: actions.redoProps,
    onDuplicateLayer: timelineActions.handleDuplicateLayer,
    onSplitClip: timelineActions.handleSplitClip,
    onDeleteSelectedLayer: timelineActions.handleDeleteSelectedLayer,
  });

  const activeChannels = useMemo<FcurveChannel[]>(() => {
    const saved = activeComposition.props.fcurveChannels as FcurveChannel[] | undefined;
    if (Array.isArray(saved) && saved.length > 0) return saved;
    return buildDefaultFcurveChannels(baseLayers, durationInFrames);
  }, [activeComposition.props.fcurveChannels, baseLayers, durationInFrames]);

  const activeNlaStrips = useMemo<NlaStrip[]>(() => {
    const saved = activeComposition.props.nlaStrips as NlaStrip[] | undefined;
    return Array.isArray(saved) ? saved : [];
  }, [activeComposition.props.nlaStrips]);

  const activeDrivers = useMemo<PropertyDriver[]>(() => {
    const saved = activeComposition.props.propertyDrivers as PropertyDriver[] | undefined;
    return Array.isArray(saved) ? saved : [];
  }, [activeComposition.props.propertyDrivers]);

  // Merge local 60fps drag override so dragging never re-renders the player on every pixel
  const layers = useMemo(() => {
    if (!interactions.dragOverride) return baseLayers;
    const override = interactions.dragOverride;
    return baseLayers.map((l) =>
      l.id === override.id
        ? { ...l, from: override.from, durationInFrames: override.durationInFrames }
        : l
    );
  }, [baseLayers, interactions.dragOverride]);

  const step = (delta: number) =>
    onSeek(Math.min(lastFrame, Math.max(0, currentFrame + delta)));

  const inPercent =
    canvas.inFrame !== null && lastFrame > 0
      ? (canvas.inFrame / lastFrame) * 100
      : null;
  const outPercent =
    canvas.outFrame !== null && lastFrame > 0
      ? (canvas.outFrame / lastFrame) * 100
      : null;

  return (
    <section
      className="shrink-0 rounded-[var(--radius-panel)] border border-[var(--border-color)] bg-[var(--bg-panel)] flex flex-col select-none relative overflow-visible transition-all duration-150"
      style={{ height: isTimelineCollapsed ? "auto" : interactions.timelineHeight }}
    >
      {!isTimelineCollapsed && (
        <div
          onMouseDown={interactions.startResizeHeight}
          className="h-1 w-full cursor-row-resize hover:bg-[var(--btn-primary-bg)] transition-colors shrink-0 rounded-t-[var(--radius-panel)]"
          title="Drag to resize Timeline height"
        />
      )}

      <TimelineHeaderToolbar
        currentFrame={currentFrame}
        durationInFrames={durationInFrames}
        fps={fps}
        isPlaying={isPlaying}
        playbackRate={canvas.playbackRate}
        volume={canvas.volume ?? 1}
        isMuted={Boolean(canvas.isMuted || activeComposition.props.isMuted)}
        timelineZoom={timelineZoom}
        activeRatio={activeComposition.ratio}
        isExporting={timelineActions.isExporting}
        isCollapsed={isTimelineCollapsed}
        onToggleCollapse={() => setIsTimelineCollapsed((c) => !c)}
        onTogglePlay={onTogglePlay}
        onStep={step}
        onRatioChange={timelineActions.handleRatioChange}
        onFpsChange={(newFps) => {
          actions.updateActiveMetadata({ fps: newFps });
          toast.success(`Frame rate: ${newFps} FPS`);
        }}
        onSpeedChange={(speed) => {
          actions.updateCanvas({ playbackRate: speed });
          toast.info(`Playback speed: ${speed}x`);
        }}
        onVolumeChange={(nextVolume) => {
          actions.updateCanvas({
            volume: nextVolume,
            ...(nextVolume > 0 && canvas.isMuted ? { isMuted: false } : {}),
          });
          if (nextVolume > 0 && activeComposition.props.isMuted) {
            actions.updateActiveProps({ isMuted: false }, { recordHistory: false });
          }
        }}
        onToggleMute={() => {
          const nextMuted = !Boolean(canvas.isMuted || activeComposition.props.isMuted);
          actions.updateCanvas({ isMuted: nextMuted });
          if (activeComposition.props.isMuted) {
            actions.updateActiveProps({ isMuted: false }, { recordHistory: false });
          }
        }}
        editorMode={editorMode}
        onEditorModeChange={setEditorMode}
        onExport={() => {
          void timelineActions.handleQuickExport();
        }}
        onZoomChange={setTimelineZoom}
      />

      {!isTimelineCollapsed && editorMode === "tracks" && (
        <div className="flex-1 flex min-h-0 overflow-hidden rounded-b-[var(--radius-panel)]">
          <TimelineTrackSidebar
            layers={layers}
            subtitles={subtitleCues}
            selectedLayerId={selectedLayerId}
            layerColors={activeComposition.props.layerColors}
            leftScrollRef={interactions.leftScrollRef}
            rightScrollRef={interactions.rightScrollRef}
            onSelectLayer={(layer) => {
              setSelectedLayerId(layer.id);
              onSeek(layer.from);
            }}
            onEditLayer={(layer) => {
              setSelectedLayerId(layer.id);
              setModalLayer(layer);
            }}
            onToggleVisibility={timelineActions.handleToggleLayerVisibility}
            onRemoveCustomLayer={timelineActions.handleRemoveCustomLayer}
          />

          <TimelineClipLanes
            layers={layers}
            subtitles={subtitleCues}
            selectedLayerId={selectedLayerId}
            layerColors={activeComposition.props.layerColors}
            durationInFrames={durationInFrames}
            lastFrame={lastFrame}
            fps={fps}
            progress={progress}
            zoomMultiplier={interactions.zoomMultiplier}
            rulerWidth={interactions.rulerWidth}
            inPercent={inPercent}
            outPercent={outPercent}
            rulerRef={interactions.rulerRef}
            leftScrollRef={interactions.leftScrollRef}
            rightScrollRef={interactions.rightScrollRef}
            setTimelineZoom={setTimelineZoom}
            onSeek={onSeek}
            onSeekFromClientX={interactions.seekFromClientX}
            onStartClipDrag={interactions.startClipDrag}
            onEditLayer={(layer) => {
              setSelectedLayerId(layer.id);
              setModalLayer(layer);
            }}
          />
        </div>
      )}

      {!isTimelineCollapsed && editorMode !== "tracks" && (
        <MotionEditorSuite
          mode={editorMode}
          onModeChange={setEditorMode}
          layers={layers}
          durationInFrames={durationInFrames}
          fps={fps}
          currentFrame={currentFrame}
          channels={activeChannels}
          nlaStrips={activeNlaStrips}
          drivers={activeDrivers}
          onSeek={onSeek}
          onChangeChannels={(nextChannels) => {
            actions.updateActiveProps({ fcurveChannels: nextChannels });
            const offsetYCh = nextChannels.find((c) => c.property === "offsetY");
            if (offsetYCh) {
              // K-MOT14: offset preview value comes from Rust `core/motion`.
              const safeFps = Math.max(1, fps);
              void sampleMotion({
                t: currentFrame / safeFps,
                fps: safeFps,
                channels: [offsetYCh],
              }).then((res) => {
                const yVal = res?.values[channelValueKey(offsetYCh)];
                if (yVal === undefined || !Number.isFinite(yVal)) return;
                const curOffsets = activeComposition.props.layerOffsets ?? {};
                const prevOff = curOffsets[offsetYCh.layerId] ?? { x: 0, y: 0 };
                actions.updateActiveProps({
                  layerOffsets: {
                    ...curOffsets,
                    [offsetYCh.layerId]: { x: prevOff.x, y: Math.round(yVal) },
                  },
                });
              });
            }
          }}
          onChangeNlaStrips={(nextNla) => actions.updateActiveProps({ nlaStrips: nextNla })}
          onChangeDrivers={(nextDrv) => actions.updateActiveProps({ propertyDrivers: nextDrv })}
        />
      )}

      {modalLayer && (
        <ClipEditModal
          isOpen={Boolean(modalLayer)}
          layer={modalLayer}
          onClose={() => setModalLayer(null)}
          onSaveContent={timelineActions.handleUpdateLayerContent}
          onSaveTiming={timelineActions.handleUpdateLayerTiming}
          onSaveColor={timelineActions.handleUpdateLayerColor}
          onToggleVisibility={timelineActions.handleToggleLayerVisibility}
          onDeleteCustom={timelineActions.handleRemoveCustomLayer}
          durationInFrames={durationInFrames}
          fps={fps}
        />
      )}
    </section>
  );
};
