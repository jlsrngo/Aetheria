import { useMemo, useEffect, memo } from "react";
import { Folder, FolderOpen, FolderX, GripHorizontal, PanelLeftClose, PanelLeftOpen, RotateCw, Trash2, X } from "lucide-react";
import FileTree from "../workspace/FileTree";
import { CanvasItem, WorkspaceFile, Workspace } from "./explorer/types";
import { useNativeFileTree } from "./explorer/useNativeFileTree";
import { ExplorerMediaAssets } from "./explorer/ExplorerMediaAssets";
import { useI18n } from "../../lib/i18n";
import { Dialog, DialogContent, DialogFooter, Button } from "../ui";

export type { CanvasItem, WorkspaceFile, Workspace };

interface WorkstationLeftExplorerProps {
  collapsed: boolean;
  onClose: () => void;
  onToggle?: () => void;
  activeWorkspace: Workspace | null;
  workspaceFiles: WorkspaceFile[];
  onOpenFileTab: (path: string, name: string, content?: string) => void;
  onOpenFolderModal?: () => void;
  onCloseFolder?: () => void;
  width?: number | string;
  onNativeFilesChange?: (names: string[]) => void;
  recentCanvases?: CanvasItem[];
  onOpenCanvasTab?: (item: CanvasItem) => void;
  isFloating?: boolean;
}

function WorkstationLeftExplorerComponent({
  collapsed,
  onClose,
  onToggle,
  activeWorkspace,
  workspaceFiles,
  onOpenFileTab,
  onOpenFolderModal,
  width = "100%",
  onNativeFilesChange,
  onCloseFolder,
  isFloating = false,
}: WorkstationLeftExplorerProps) {
  const { t } = useI18n();

  const {
    nativeTree,
    loadState,
    isRefreshing,
    handleRefresh,
    handleRenamePath,
    handleDeletePath,
    deleteTarget,
    setDeleteTarget,
    confirmDelete,
    handleCreateFile,
    handleCreateFolder,
  } = useNativeFileTree({
    activeWorkspace,
    onOpenFileTab,
    onNativeFilesChange,
  });

  const apiFiles = useMemo(
    () =>
      workspaceFiles.map((f) => ({
        id: f.id,
        name: f.name,
        type: f.type,
        size: f.size,
      })),
    [workspaceFiles]
  );

  const handleToggle = onToggle || onClose;
  const hasNative = nativeTree.length > 0;
  const explorerTitle =
    activeWorkspace?.name ||
    activeWorkspace?.rootPath?.split(/[\\/]/).filter(Boolean).pop() ||
    t("explorer", "Explorer");

  useEffect(() => {
    if (!deleteTarget) return;
    const handleModalKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setDeleteTarget(null);
      } else if (e.key === "Enter") {
        e.preventDefault();
        confirmDelete();
      }
    };
    window.addEventListener("keydown", handleModalKeyDown);
    return () => window.removeEventListener("keydown", handleModalKeyDown);
  }, [deleteTarget, confirmDelete, setDeleteTarget]);

  if (collapsed) {
    return (
      <aside className="w-10 bg-[var(--bg-panel)] border-r border-[var(--border-color)] flex flex-col items-center py-2 shrink-0 select-none transition-colors duration-150">
        <button
          type="button"
          onClick={handleToggle}
          className="text-[var(--text-muted)] hover:text-[var(--text-primary)] p-1.5 rounded-md hover:bg-[var(--bg-hover)] transition-colors cursor-pointer"
          title={`${t("openExplorer", "Open Explorer Panel")} (Ctrl+B)`}
        >
          <PanelLeftOpen className="w-4 h-4 text-[var(--text-primary)]" strokeWidth={1.5} />
        </button>
        <div className="mt-4 flex flex-col items-center gap-4 text-[var(--text-muted)]">
          <button
            type="button"
            onClick={handleToggle}
            className="p-1.5 rounded-md hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer text-[var(--text-muted)]"
            title={`${t("openExplorer", "Open Explorer Panel")} (Ctrl+B)`}
          >
            <Folder className="w-4 h-4 opacity-50 hover:opacity-100" strokeWidth={1.5} />
          </button>
        </div>
      </aside>
    );
  }

  return (
    <aside
      className="bg-[var(--bg-panel)] text-[var(--text-primary)] border-r border-[var(--border-color)] flex flex-col shrink-0 transition-colors duration-150"
      style={{ width }}
    >
      <div
        className="h-9 px-3 box-border border-b border-[var(--border-color)] flex items-center justify-between shrink-0"
        title="Drag header to detach into a floating resizable window"
      >
        <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5 min-w-0">
          <GripHorizontal className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
          <Folder className="w-3.5 h-3.5 text-[var(--text-primary)] shrink-0" strokeWidth={2} />
          <span className="truncate" title={activeWorkspace?.rootPath || explorerTitle}>
            {explorerTitle}
          </span>
        </span>
        <div className="flex items-center gap-1 shrink-0">
          {activeWorkspace?.rootPath ? (
            <>
              <button
                type="button"
                onClick={handleRefresh}
                className={`w-6 h-6 rounded-md bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-center transition-colors cursor-pointer ${isRefreshing ? "animate-spin" : ""}`}
                title={t("refreshExplorer", "Refresh Explorer")}
                disabled={isRefreshing}
              >
                <RotateCw className="w-3.5 h-3.5" strokeWidth={1.5} />
              </button>
              {onCloseFolder && (
                <button
                  type="button"
                  onClick={onCloseFolder}
                  className="w-6 h-6 rounded-md bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-secondary)] hover:text-red-500 hover:bg-[var(--bg-hover)] flex items-center justify-center transition-colors cursor-pointer"
                  title={t("closeFolderTooltip", "Close Folder")}
                >
                  <FolderX className="w-3.5 h-3.5" strokeWidth={1.5} />
                </button>
              )}
            </>
          ) : (
            onOpenFolderModal && (
              <button
                type="button"
                onClick={onOpenFolderModal}
                className="w-6 h-6 rounded-md bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-center transition-colors cursor-pointer"
                title={t("openFolder", "Open Folder...")}
              >
                <FolderOpen className="w-3.5 h-3.5" strokeWidth={1.5} />
              </button>
            )
          )}
          <button
            type="button"
            onClick={isFloating ? onClose : handleToggle}
            className="w-6 h-6 rounded-md bg-[var(--bg-panel)] border border-[var(--border-color)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-center transition-colors cursor-pointer"
            title={isFloating ? "Return to Sidebar" : `${t("closeExplorer", "Close Explorer")} (Ctrl+B)`}
          >
            {isFloating ? (
              <X className="w-3.5 h-3.5" strokeWidth={1.75} />
            ) : (
              <PanelLeftClose className="w-3.5 h-3.5" strokeWidth={1.75} />
            )}
          </button>
        </div>
      </div>

      {activeWorkspace ? (
        <div className="flex-1 flex flex-col overflow-y-auto min-h-0">
          {loadState === "loading" ? (
            <div className="flex flex-col gap-1 px-3 py-3 animate-pulse">
              {[...Array(6)].map((_, i) => (
                <div
                  key={i}
                  className="h-4 rounded bg-[var(--bg-hover)]"
                  style={{ width: `${60 + Math.random() * 30}%`, opacity: 1 - i * 0.1 }}
                />
              ))}
            </div>
          ) : loadState === "error" ? (
            <div className="flex flex-col items-center justify-center p-6 text-center">
              <Folder className="w-7 h-7 text-[var(--text-dim)] opacity-40 mb-2 stroke-[1.5]" />
              <p className="text-xs text-[var(--text-dim)] text-center py-6 font-mono">
                {t("failedToReadFolder", "Failed to read folder")}
              </p>
              <button
                type="button"
                onClick={handleRefresh}
                className="mt-2 text-[10px] text-[var(--text-muted)] hover:text-[var(--text-primary)] underline cursor-pointer"
              >
                {t("tryAgain", "Try again")}
              </button>
            </div>
          ) : (
            <FileTree
              files={hasNative ? [] : apiFiles}
              nativeTree={hasNative ? nativeTree : undefined}
              workspaceName={activeWorkspace.name || "Workspace"}
              workspaceFolderPath={activeWorkspace.rootPath || undefined}
              onFileClick={(p, n, content) => onOpenFileTab(p, n, content)}
              onRefresh={handleRefresh}
              onCreateFile={handleCreateFile}
              onCreateFolder={handleCreateFolder}
              onRenamePath={handleRenamePath}
              onDeletePath={handleDeletePath}
            />
          )}
        </div>
      ) : (
        <div className="flex-1 flex flex-col items-center justify-center p-6 text-center select-none">
          <Folder className="w-9 h-9 text-[var(--text-muted)] opacity-35 mb-3 stroke-[1.5]" />
          <p className="text-xs font-semibold text-[var(--text-primary)] mb-1">
            {t("noFolderOpened", "No folder opened")}
          </p>
          <p className="text-[11px] text-[var(--text-muted)] max-w-[200px] leading-relaxed mb-4">
            {t("openFolderDescription", "Open a project folder to inspect documents and start working with Aetheria.")}
          </p>
          {onOpenFolderModal && (
            <button
              type="button"
              onClick={onOpenFolderModal}
              className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-[var(--bg-hover)] hover:bg-[var(--bg-card)] border border-[var(--border-strong)] text-xs font-semibold text-[var(--text-primary)] transition-all cursor-pointer active:scale-95"
            >
              <FolderOpen className="w-3.5 h-3.5 text-[var(--text-primary)]" strokeWidth={1.5} />
              <span>{t("openFolder", "Open Folder...")}</span>
            </button>
          )}
        </div>
      )}

      <ExplorerMediaAssets />

      <Dialog open={Boolean(deleteTarget)} onOpenChange={(open) => !open && setDeleteTarget(null)}>
        {deleteTarget && (
          <DialogContent hideCloseButton className="max-w-[480px] p-6">
            <div className="flex items-start gap-4">
              <div className="w-10 h-10 rounded-xl bg-rose-600 flex items-center justify-center shrink-0">
                <Trash2 className="w-5 h-5 text-white" strokeWidth={2} />
              </div>
              <div className="flex-1 min-w-0">
                <h3 className="text-sm font-semibold text-[var(--text-primary)] tracking-tight">
                  {t("deleteItemTitle", "Delete File")}
                </h3>
                <p className="text-xs text-[var(--text-secondary)] mt-2 leading-relaxed">
                  {t("deleteItemDesc", "Are you sure you want to delete")}{" "}
                  <span className="font-semibold text-[var(--text-primary)] font-mono px-1.5 py-0.5 rounded bg-[var(--bg-panel-sub)] border border-[var(--border-color)] break-all">
                    "{deleteTarget.name}"
                  </span>
                  ?
                </p>
                <p className="text-[11px] text-[var(--text-muted)] mt-1.5 leading-normal">
                  {t("deleteItemWarning", "This will permanently delete this item from your filesystem.")}
                </p>
              </div>
            </div>

            <DialogFooter className="mt-2">
              <Button variant="secondary" onClick={() => setDeleteTarget(null)}>
                {t("cancel", "Cancel")}
              </Button>
              <Button variant="destructive" onClick={confirmDelete}>
                <Trash2 className="w-3.5 h-3.5" />
                <span>{t("deleteItemAction", "Delete")}</span>
              </Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>
    </aside>
  );
}

export const WorkstationLeftExplorer = memo(WorkstationLeftExplorerComponent);
