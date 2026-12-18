import { useState, useCallback, useEffect, useMemo } from "react";
import { useLocation } from "react-router-dom";
import { toast } from "sonner";
import { WorkstationLeftExplorer } from "../components/workstation/WorkstationLeftExplorer";
import { WorkstationActivityBar, type SidebarView } from "../components/workstation/activity/WorkstationActivityBar";
import { WorkspaceSearchPanel } from "../components/workstation/search/WorkspaceSearchPanel";
import { ScriptPanel } from "../components/studio/panels/ScriptPanel";
import { RenderQueuePanel } from "../components/studio/panels/RenderQueuePanel";
import { ClipEditorPanel } from "../components/studio/panels/ClipEditorPanel";
import { GreasePencilEditorPanel } from "../components/studio/panels/GreasePencilEditorPanel";
import { AssetBrowserPanel } from "../components/studio/panels/AssetBrowserPanel";
import { CompositorPanel } from "../components/studio/panels/CompositorPanel";
import { VsePanel } from "../components/studio/panels/VsePanel";
import { OutlinerPanel } from "../components/studio/panels/OutlinerPanel";
import { PrevisSwapPanel, type PrevisSwapReportLike } from "../components/studio/panels/PrevisSwapPanel";
import type { DagLinkLike, DagNodeLike } from "../components/studio/panels/compositorPanelMath";
import type { VseStripLike } from "../components/studio/panels/vsePanelMath";
import type { OutlinerNodeLike } from "../components/studio/panels/outlinerPanelMath";
import type { GpDatablockLike } from "../components/studio/panels/greasePencilMath";
import type { ClipFrameImage, ClipTrack } from "../components/studio/panels/clipEditorMath";
import {
  mapWorkspaceFileToAssetEntry,
  targetSubfolderForImportFile,
  type AssetBrowserEntry,
  type WorkspaceStaticFileLike,
} from "../components/studio/panels/assetBrowserMath";
import { API_BASE, apiFetch, directoryQuery } from "../lib/api";
import {
  DetachablePanelShell,
  type FloatingPanelGeometry,
} from "../components/studio/panels/DetachablePanelShell";
import { WorkstationCenterPanel } from "../components/workstation/WorkstationCenterPanel";
import { WorkstationRightChat } from "../components/workstation/WorkstationRightChat";
import { ConnectFolderModal } from "../components/workstation/ConnectFolderModal";
import { SearchSectionModal } from "../components/workstation/SearchSectionModal";
import { QuickOpenFileModal } from "../components/workstation/QuickOpenFileModal";
import { useTabs } from "../components/workstation/tabs/useTabs";
import { useWorkstationChat } from "../components/workstation/chat/useWorkstationChat";
import { useWorkstationSession } from "../components/workstation/hooks/useWorkstationSession";
import { useWorkstationFiles } from "../components/workstation/hooks/useWorkstationFiles";
import { useWorkstationLayout } from "../components/workstation/hooks/useWorkstationLayout";
import { useStudioCurrentFrame, useStudioStore } from "../hooks/useStudioStore";
import { buildCompositionLayers, type VideoLayerSpec } from "../types/video";
import { ErrorBoundary } from "../components/common/ErrorBoundary";

export function UnifiedWorkstationPage() {
  const location = useLocation();
  const isWorkstationRoute =
    location.pathname === "/" || location.pathname.startsWith("/workspace");

  // 1. Session & Folder Isolation Management
  const {
    activeFolder,
    activeWorkspace,
    activeChatId,
    setActiveChatId,
    openFolder,
    handleCloseFolderAction,
    handleSelectSessionAction,
  } = useWorkstationSession({ isWorkstationRoute });

  // 2. Workspace Files & Mentions Query
  const {
    workspaceFiles,
    refetchFiles,
    setNativeFileNames,
    mentionFiles,
  } = useWorkstationFiles({ activeFolder });

  // 3. Document Tabs Management
  const tabs = useTabs({ activeFolder, activeChatId, refetchFiles });

  // 4. Workstation Chat Engine
  const chat = useWorkstationChat({
    activeFolder,
    activeChatId,
    setActiveChatId,
    refetchFiles,
    reloadOpenTabsContent: tabs.reloadOpenTabsContent,
    onOpenFileTab: tabs.handleOpenFileTab,
    upsertCanvasTab: tabs.upsertCanvasTab,
    setRecentCanvases: tabs.setRecentCanvases,
  });

  const handleSaveActiveTab = useCallback(() => {
    const activeTab = tabs.tabs.find((t) => t.id === tabs.activeTabId);
    if (activeTab && (activeTab.type === "file" || activeTab.type === "app")) {
      tabs.handleSaveFileTab(activeTab.id, activeTab.content || "");
      return;
    }
    toast.info("Nothing to save - open a document first.");
  }, [tabs]);

  const handleOpenCanvas = useCallback(
    (content: string) => {
      tabs.upsertCanvasTab(content, true);
    },
    [tabs]
  );

  // 5. Layout Panels & Global Window Event Handlers
  const {
    containerRef,
    leftCollapsed,
    rightCollapsed,
    startDrag,
    handleCloseLeft,
    handleToggleLeft,
    handleToggleRight,
    showFolderModal,
    handleOpenFolderModal,
    handleCloseFolderModal,
    showSearchSectionModal,
    handleOpenSearchModal,
    handleCloseSearchModal,
  } = useWorkstationLayout({
    onNewChat: chat.handleNewChat,
    onSaveActiveTab: handleSaveActiveTab,
    onOpenCanvas: handleOpenCanvas,
  });

  const [showQuickOpenModal, setShowQuickOpenModal] = useState(false);
  const [importedSketchImage, setImportedSketchImage] = useState<{ name: string; url: string } | null>(null);
  const [activeSidebarView, setActiveSidebarView] = useState<SidebarView>("explorer");
  const [floatingPanels, setFloatingPanels] = useState<
    Partial<Record<SidebarView, FloatingPanelGeometry>>
  >({});
  const [, setTopZIndex] = useState(55);

  const { renderJobs, activeComposition, durationInFrames, actions: studioActions } = useStudioStore();
  const currentFrame = useStudioCurrentFrame();
  const [gpDatablock, setGpDatablock] = useState<GpDatablockLike | undefined>(undefined);
  const [clipFrames] = useState<ClipFrameImage[]>([]);
  const [clipTracks] = useState<ClipTrack[]>([]);
  const [compNodes, setCompNodes] = useState<DagNodeLike[]>([
    { id: "n-render", kind: "render_layers" },
    { id: "n-comp", kind: "composite" },
  ]);
  const [compLinks] = useState<DagLinkLike[]>([
    { fromNode: "n-render", fromSocket: "Image", toNode: "n-comp", toSocket: "Image" },
  ]);
  const [outlinerMode, setOutlinerMode] = useState("view-layer");
  const [previsReport, setPrevisReport] = useState<PrevisSwapReportLike | null>(null);

  const resolvedLayers = useMemo<VideoLayerSpec[]>(
    () => buildCompositionLayers(activeComposition.props, durationInFrames),
    [activeComposition.props, durationInFrames],
  );

  const vseStrips = useMemo<VseStripLike[]>(() => {
    return resolvedLayers.map((layer, idx) => ({
      id: layer.id,
      name: layer.label || layer.id,
      kind: layer.kind === "video" ? "movie" : layer.kind === "audio" ? "sound" : "scene",
      channel: idx + 1,
      startFrame: layer.from,
      endFrame: layer.from + Math.max(1, layer.durationInFrames),
      mute: !layer.visible,
    }));
  }, [resolvedLayers]);

  const outlinerNodes = useMemo<OutlinerNodeLike[]>(() => {
    return [
      {
        id: activeComposition.id,
        label: activeComposition.name || "Scene",
        kind: "scene",
        children: resolvedLayers.map((l) => ({
          id: l.id,
          label: l.label || l.id,
          kind: l.kind || "object",
          badges: l.visible ? [] : ["hidden"],
          children: [],
        })),
      },
    ];
  }, [activeComposition.id, activeComposition.name, resolvedLayers]);
  const [assetEntries, setAssetEntries] = useState<AssetBrowserEntry[]>([]);
  const [assetsLoading, setAssetsLoading] = useState(false);

  const refreshWorkspaceAssets = useCallback(async () => {
    if (!activeFolder) {
      setAssetEntries([]);
      return;
    }
    setAssetsLoading(true);
    try {
      const res = await apiFetch(`${API_BASE}/get-static-files${directoryQuery()}`);
      const json = (await res.json()) as {
        success?: boolean;
        data?: WorkspaceStaticFileLike[];
      };
      if (json.success && Array.isArray(json.data)) {
        setAssetEntries(json.data.map(mapWorkspaceFileToAssetEntry));
      }
    } catch {
      // Keep previous entries if offline/uninitialized
    } finally {
      setAssetsLoading(false);
    }
  }, [activeFolder]);

  useEffect(() => {
    void refreshWorkspaceAssets();
  }, [refreshWorkspaceAssets]);

  const handleImportAssetFiles = useCallback(
    async (files: FileList) => {
      if (!activeFolder) {
        toast.error("Buka folder proyek terlebih dahulu sebelum import asset.");
        return;
      }
      let imported = 0;
      for (const file of Array.from(files)) {
        const buf = await file.arrayBuffer();
        const bytes = new Uint8Array(buf);
        let binary = "";
        for (let i = 0; i < bytes.length; i += 0x8000) {
          binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
        }
        const safeName = file.name.replace(/[\\/]/g, "_");
        const relPath = `${targetSubfolderForImportFile(safeName)}/${safeName}`;
        const res = await apiFetch(`${API_BASE}/write-static-file${directoryQuery()}`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ file_path: relPath, base64_data: btoa(binary) }),
        });
        const json = (await res.json()) as { success?: boolean; error?: string };
        if (json.success) {
          imported += 1;
        } else {
          toast.error(json.error ?? `Gagal import ${file.name}`);
        }
      }
      if (imported > 0) {
        toast.success(`${imported} asset berhasil di-import ke proyek.`);
        await refreshWorkspaceAssets();
      }
    },
    [activeFolder, refreshWorkspaceAssets],
  );
  const activeRenderCount =
    renderJobs.filter((j) => j.status === "rendering" || j.status === "pending").length ||
    renderJobs.length;

  const handleFloatPanel = useCallback(
    (view: SidebarView, pos: { x: number; y: number }) => {
      setTopZIndex((prevZ) => {
        const nextZ = prevZ + 1;
        setFloatingPanels((prev) => ({
          ...prev,
          [view]: {
            x: pos.x,
            y: pos.y,
            width: prev[view]?.width ?? 310,
            zIndex: nextZ,
          },
        }));
        return nextZ;
      });
      if (!leftCollapsed && activeSidebarView === view) {
        handleCloseLeft();
      }
    },
    [leftCollapsed, activeSidebarView, handleCloseLeft]
  );

  const handleDockPanelBack = useCallback(
    (view: SidebarView) => {
      setFloatingPanels((prev) => {
        const next = { ...prev };
        delete next[view];
        return next;
      });
      setActiveSidebarView(view);
      if (leftCollapsed) {
        handleToggleLeft();
      }
    },
    [leftCollapsed, handleToggleLeft]
  );

  const handleUpdateFloatingGeometry = useCallback(
    (view: SidebarView, patch: Partial<FloatingPanelGeometry>) => {
      setFloatingPanels((prev) => {
        const cur = prev[view];
        if (!cur) return prev;
        return {
          ...prev,
          [view]: { ...cur, ...patch },
        };
      });
    },
    []
  );

  const handleFocusFloatingPanel = useCallback((view: SidebarView) => {
    setTopZIndex((prevZ) => {
      const nextZ = prevZ + 1;
      setFloatingPanels((prev) => {
        const cur = prev[view];
        if (!cur || cur.zIndex === prevZ) return prev;
        return {
          ...prev,
          [view]: { ...cur, zIndex: nextZ },
        };
      });
      return nextZ;
    });
  }, []);

  const handleSelectSidebarView = useCallback(
    (view: SidebarView) => {
      if (floatingPanels[view]) {
        handleDockPanelBack(view);
        return;
      }
      if (leftCollapsed) {
        setActiveSidebarView(view);
        handleToggleLeft();
      } else if (activeSidebarView === view) {
        handleToggleLeft();
      } else {
        setActiveSidebarView(view);
      }
    },
    [leftCollapsed, activeSidebarView, handleToggleLeft, floatingPanels, handleDockPanelBack]
  );

  const renderPanelContent = (view: SidebarView, isFloating: boolean) => {
    const onCloseAction = isFloating
      ? () => handleDockPanelBack(view)
      : handleCloseLeft;

    switch (view) {
      case "script":
        return (
          <ScriptPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            activeChatId={activeChatId}
            activeFolder={activeFolder}
            workspaceFiles={workspaceFiles}
            onOpenFileTab={tabs.handleOpenFileTab}
          />
        );
      case "assets":
        return (
          <AssetBrowserPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            entries={assetEntries}
            isLoading={assetsLoading}
            onRefresh={() => void refreshWorkspaceAssets()}
            onImportFiles={(files) => void handleImportAssetFiles(files)}
            onSelectEntry={(entry) => {
              toast.info(`${entry.name} (${entry.sourcePath})`);
            }}
          />
        );
      case "grease":
        return (
          <GreasePencilEditorPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            datablock={gpDatablock}
            onDatablockChange={setGpDatablock}
          />
        );
      case "clip":
        return (
          <ClipEditorPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            frames={clipFrames}
            tracks={clipTracks}
          />
        );
      case "compositor":
        return (
          <CompositorPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            nodes={compNodes}
            links={compLinks}
            onAddNode={(kind) => {
              const id = `n-${kind}-${compNodes.length + 1}`;
              setCompNodes((prev) => [...prev, { id, kind }]);
            }}
            onSelectNode={(id) => toast.info(`Compositor node: ${id}`)}
          />
        );
      case "vse":
        return (
          <VsePanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            strips={vseStrips}
            playheadFrame={currentFrame}
            fps={activeComposition.fps || 30}
            onSeek={(frame) => studioActions.setCurrentFrame(frame)}
            onSelectStrip={(id) => toast.info(`VSE strip: ${id}`)}
          />
        );
      case "outliner":
        return (
          <OutlinerPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            mode={outlinerMode}
            nodes={outlinerNodes}
            onModeChange={setOutlinerMode}
            onSelect={(id) => toast.info(`Outliner selected: ${id}`)}
          />
        );
      case "previs":
        return (
          <PrevisSwapPanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
            proxies={resolvedLayers.map((l) => ({
              proxyId: l.id,
              heroAssetId: l.label || l.id,
              objectCount: 1,
              offset: [0, 0, 0],
            }))}
            heroes={[]}
            report={previsReport}
            onSwap={(proxyId, heroId) =>
              setPrevisReport({
                movedObjects: [proxyId],
                transferredMarkers: 0,
                heroAssetId: heroId,
              })
            }
          />
        );
      case "renders":
        return (
          <RenderQueuePanel
            width="100%"
            isFloating={isFloating}
            onClose={onCloseAction}
          />
        );
      case "explorer":
        return (
          <WorkstationLeftExplorer
            collapsed={false}
            isFloating={isFloating}
            onClose={onCloseAction}
            onToggle={isFloating ? onCloseAction : handleToggleLeft}
            activeWorkspace={activeWorkspace}
            workspaceFiles={workspaceFiles}
            onOpenFileTab={tabs.handleOpenFileTab}
            onOpenFolderModal={handleOpenFolderModal}
            onCloseFolder={handleCloseFolderAction}
            width="100%"
            onNativeFilesChange={setNativeFileNames}
            recentCanvases={tabs.recentCanvases}
            onOpenCanvasTab={tabs.handleOpenCanvasTab}
          />
        );
      case "search":
        return (
          <WorkspaceSearchPanel
            activeFolder={activeFolder}
            workspaceFiles={workspaceFiles}
            onOpenFileTab={tabs.handleOpenFileTab}
            isFloating={isFloating}
            onClose={onCloseAction}
            onToggle={isFloating ? onCloseAction : handleToggleLeft}
            width="100%"
          />
        );
    }
  };

  const isCurrentSidebarFloating = Boolean(floatingPanels[activeSidebarView]);

  useEffect(() => {
    const handleQuickOpenEvent = () => setShowQuickOpenModal((prev) => !prev);
    const handleWorkspaceSearchEvent = () => {
      setActiveSidebarView("search");
      if (leftCollapsed) handleToggleLeft();
    };
    const handleOpenSidebarView = (e: Event) => {
      const custom = e as CustomEvent<SidebarView>;
      if (custom.detail) {
        setActiveSidebarView(custom.detail);
        if (leftCollapsed) handleToggleLeft();
      }
    };
    window.addEventListener("aetheria-quick-open-file", handleQuickOpenEvent);
    window.addEventListener("aetheria-workspace-search", handleWorkspaceSearchEvent);
    window.addEventListener("aetheria-open-sidebar-view", handleOpenSidebarView);
    return () => {
      window.removeEventListener("aetheria-quick-open-file", handleQuickOpenEvent);
      window.removeEventListener("aetheria-workspace-search", handleWorkspaceSearchEvent);
      window.removeEventListener("aetheria-open-sidebar-view", handleOpenSidebarView);
    };
  }, [leftCollapsed, handleToggleLeft]);

  return (
    <div className="flex flex-col h-full w-full bg-[var(--bg-app)] text-[var(--text-primary)] overflow-hidden select-none transition-colors duration-150">
      <div
        ref={containerRef}
        className="flex-1 flex overflow-hidden relative"
        style={{ "--left-panel-width": "256px", "--right-panel-width": "320px" } as React.CSSProperties}
      >
        {/* Activity Bar on far left (Motion Studio + IDE icons) */}
        <WorkstationActivityBar
          activeView={activeSidebarView}
          isCollapsed={leftCollapsed}
          onSelectView={handleSelectSidebarView}
          renderJobCount={activeRenderCount}
        />

        {/* Docked Left Sidebar Panel (Can be dragged out into a floating window) */}
        {!leftCollapsed && !isCurrentSidebarFloating && (
          <DetachablePanelShell
            isFloating={false}
            dockedWidth="var(--left-panel-width)"
            onFloat={(pos) => handleFloatPanel(activeSidebarView, pos)}
            onUpdateGeometry={(patch) =>
              handleUpdateFloatingGeometry(activeSidebarView, patch)
            }
          >
            {renderPanelContent(activeSidebarView, false)}
          </DetachablePanelShell>
        )}

        {!leftCollapsed && !isCurrentSidebarFloating && (
          <div
            className="w-1 cursor-col-resize bg-transparent shrink-0 hover:bg-[var(--border-strong)] transition-colors"
            onMouseDown={(e) => startDrag("left", e)}
          />
        )}

        {/* All Detached Floating Left Panels (Resizable Width & Independent Positioning) */}
        {(Object.keys(floatingPanels) as SidebarView[]).map((viewKey) => {
          const geo = floatingPanels[viewKey];
          if (!geo) return null;
          return (
            <DetachablePanelShell
              key={`float-${viewKey}`}
              isFloating
              geometry={geo}
              onFloat={(pos) => handleFloatPanel(viewKey, pos)}
              onUpdateGeometry={(patch) =>
                handleUpdateFloatingGeometry(viewKey, patch)
              }
              onFocus={() => handleFocusFloatingPanel(viewKey)}
            >
              {renderPanelContent(viewKey, true)}
            </DetachablePanelShell>
          );
        })}

        {/* Center: tabs + video preview + timeline */}
        <WorkstationCenterPanel
          tabs={tabs.tabs}
          activeTabId={tabs.activeTabId}
          activeFolder={activeFolder}
          onSelectTab={tabs.setActiveTabId}
          onCloseTab={tabs.handleCloseTab}
          onUpdateTabContent={tabs.handleUpdateTabContent}
          onSaveTabContent={tabs.handleSaveFileTab}
          importedSketchImage={importedSketchImage}
        />

        {!rightCollapsed && (
          <div
            className="w-1 cursor-col-resize bg-transparent shrink-0 hover:bg-[var(--border-strong)] transition-colors"
            onMouseDown={(e) => startDrag("right", e)}
          />
        )}

        <ErrorBoundary fullScreen={false} fallbackTitle="Chat panel encountered an error">
          <WorkstationRightChat
            activeChatId={activeChatId}
            onSelectSession={handleSelectSessionAction}
            collapsed={rightCollapsed}
            onClose={handleToggleRight}
            chatMessages={chat.chatMessages}
            optimisticMessages={chat.optimisticMessages}
            subagentTracks={chat.subagentTracks}
            liveStatus={chat.liveStatus}
            messagesEndRef={chat.messagesEndRef}
            onChatScrollPosition={chat.handleChatScrollPosition}
            activeWorkspace={activeWorkspace}
            isStreaming={chat.isStreaming}
            onSendMessage={chat.handleSendMessage}
            onImportImageToSketch={setImportedSketchImage}
            width="var(--right-panel-width, 320px)"
            files={mentionFiles}
            queuedPrompts={chat.queuedPrompts}
            onRemoveQueuedPrompt={chat.handleRemoveQueuedPrompt}
            onInjectQueuedPrompt={chat.handleInjectQueuedPrompt}
            onSearchSection={handleOpenSearchModal}
            reasoningEffort={chat.reasoningEffort}
            setReasoningEffort={chat.setReasoningEffort}
            effortOptions={chat.effortOptions}
            activeModel={chat.activeModel}
            modelOptions={chat.providerModels}
            onSelectModel={(m) => chat.setActiveModel(chat.activeModel?.providerID ?? "", m.id)}
            onNewChat={chat.handleNewChat}
            onCancelStream={chat.handleCancelStream}
            onAnswerQuestion={chat.handleAnswerQuestion}
            onCompactSession={chat.handleCompactSession}
            isCompacting={chat.isCompacting}
            isCompacted={chat.isCompacted}
          />
        </ErrorBoundary>
      </div>

      <ConnectFolderModal
        isOpen={showFolderModal}
        onClose={handleCloseFolderModal}
        onOpenFolder={openFolder}
      />

      <SearchSectionModal
        isOpen={showSearchSectionModal}
        activeFolder={activeFolder}
        onClose={handleCloseSearchModal}
        onSelectSession={handleSelectSessionAction}
      />

      <QuickOpenFileModal
        isOpen={showQuickOpenModal}
        onClose={() => setShowQuickOpenModal(false)}
        activeFolder={activeFolder}
        workspaceFiles={workspaceFiles}
        tabs={tabs.tabs}
        onOpenFileTab={tabs.handleOpenFileTab}
        onSelectTab={tabs.setActiveTabId}
        onCloseTab={tabs.handleCloseTab}
      />
    </div>
  );
}
