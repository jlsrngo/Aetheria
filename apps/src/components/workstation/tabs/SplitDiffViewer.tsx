import { useMemo, useRef, memo } from "react";
import { GitCompare, RotateCcw, Check, FileText } from "lucide-react";
import { computeSideBySideDiff } from "./diffUtils";
import { cn } from "../../../lib/utils";
import { useI18n } from "../../../lib/i18n";

interface SplitDiffViewerProps {
  fileName: string;
  filePath?: string;
  beforeContent: string;
  afterContent: string;
  onRevert?: () => void;
  onAccept?: () => void;
}

const HATCHED_PATTERN =
  "repeating-linear-gradient(-45deg, transparent, transparent 4px, rgba(255, 255, 255, 0.035) 4px, rgba(255, 255, 255, 0.035) 8px)";

export const SplitDiffViewer = memo(function SplitDiffViewer({
  fileName,
  filePath,
  beforeContent,
  afterContent,
  onRevert,
  onAccept,
}: SplitDiffViewerProps) {
  const { t } = useI18n();
  const leftScrollRef = useRef<HTMLDivElement>(null);
  const rightScrollRef = useRef<HTMLDivElement>(null);
  const isScrollingRef = useRef(false);
  const isNew = !beforeContent || beforeContent.length === 0;

  const rows = useMemo(
    () => computeSideBySideDiff(beforeContent || "", afterContent || ""),
    [beforeContent, afterContent]
  );

  const stats = useMemo(() => {
    let added = 0;
    let deleted = 0;
    for (const r of rows) {
      if (r.left.type === "deleted") deleted++;
      if (r.right.type === "added") added++;
    }
    return { added, deleted };
  }, [rows]);

  const handleLeftScroll = () => {
    if (isScrollingRef.current) return;
    isScrollingRef.current = true;
    if (rightScrollRef.current && leftScrollRef.current) {
      rightScrollRef.current.scrollTop = leftScrollRef.current.scrollTop;
      rightScrollRef.current.scrollLeft = leftScrollRef.current.scrollLeft;
    }
    requestAnimationFrame(() => {
      isScrollingRef.current = false;
    });
  };

  const handleRightScroll = () => {
    if (isScrollingRef.current) return;
    isScrollingRef.current = true;
    if (leftScrollRef.current && rightScrollRef.current) {
      leftScrollRef.current.scrollTop = rightScrollRef.current.scrollTop;
      leftScrollRef.current.scrollLeft = rightScrollRef.current.scrollLeft;
    }
    requestAnimationFrame(() => {
      isScrollingRef.current = false;
    });
  };

  return (
    <div className="flex-1 flex flex-col h-full w-full bg-[var(--bg-app)] text-[var(--text-primary)] select-text overflow-hidden">
      <div className="h-10 px-4 bg-[var(--bg-panel)] border-b border-[var(--border-color)] flex items-center justify-between gap-3 shrink-0 select-none">
        <div className="flex items-center gap-2 min-w-0 flex-1">
          <GitCompare className="w-4 h-4 text-[var(--text-primary)] shrink-0" strokeWidth={1.6} />
          <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5 font-mono min-w-0">
            <FileText className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
            <span className="truncate">{fileName}</span>
            <span className="text-[var(--text-muted)] font-normal text-[11px] shrink-0">(Working Tree)</span>
            {isNew ? (
              <span
                className="px-1.5 py-0.5 rounded bg-[var(--text-primary)] text-[var(--bg-card)] text-[10px] font-bold leading-none select-none shrink-0"
                title={t("newFileBadge", "New")}
              >
                N
              </span>
            ) : (
              <span
                className="px-1.5 py-0.5 rounded bg-[#cf6613] text-white text-[10px] font-bold leading-none select-none shrink-0"
                title={t("modifiedBadge", "Modified")}
              >
                M
              </span>
            )}
          </span>
          <div className="flex items-center gap-1.5 ml-1 shrink-0">
            <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-[var(--bg-hover)] text-[var(--text-primary)] border border-[var(--border-strong)]">
              +{stats.added}
            </span>
            <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-[var(--bg-hover)] text-[var(--text-primary)] border border-[var(--border-strong)]">
              -{stats.deleted}
            </span>
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {onRevert && (
            <button
              type="button"
              onClick={onRevert}
              className="h-7 px-2.5 flex items-center gap-1.5 rounded-md text-[11px] font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] bg-[var(--bg-hover)] border border-[var(--border-strong)] transition-all cursor-pointer active:scale-95 whitespace-nowrap shrink-0"
              title={t("discardChanges", "Discard Changes")}
            >
              <RotateCcw className="w-3 h-3 text-rose-500 shrink-0" />
              <span>{t("discardChanges", "Discard Changes")}</span>
            </button>
          )}

          {onAccept && (
            <button
              type="button"
              onClick={onAccept}
              className="h-7 px-2.5 flex items-center gap-1.5 rounded-md text-[11px] font-semibold bg-[var(--text-primary)] text-[var(--bg-card)] hover:opacity-90 transition-all cursor-pointer active:scale-95 whitespace-nowrap shrink-0"
              title={t("saveToDisk", "Save to Disk")}
            >
              <Check className="w-3 h-3 shrink-0" strokeWidth={2.5} />
              <span>{t("saveToDisk", "Save to Disk")}</span>
            </button>
          )}
        </div>
      </div>

      <div className="h-7 px-4 bg-[var(--bg-panel-sub)] border-b border-[var(--border-color)] flex items-center justify-between text-[11px] text-[var(--text-muted)] font-mono shrink-0 select-none">
        <div className="truncate">
          {filePath || fileName}
        </div>
        <div className="flex items-center gap-6 shrink-0">
          <span>{isNew ? t("newFileBadge", "New File") : "Original (Last Saved)"}</span>
          <span>Modified (Working Tree)</span>
        </div>
      </div>

      <div className="flex-1 grid grid-cols-2 min-h-0 overflow-hidden font-mono text-[12px] leading-[20px]">
        <div
          ref={leftScrollRef}
          onScroll={handleLeftScroll}
          className="h-full overflow-y-auto overflow-x-auto border-r border-[var(--border-color)] bg-[var(--bg-editor)] select-text"
        >
          {isNew ? (
            <div className="p-4 text-xs text-[var(--text-muted)] italic font-sans flex items-center gap-2">
              <span>{t("newFileEmptyOriginal", "New document — no previous version saved on disk.")}</span>
            </div>
          ) : (
            <div className="min-w-fit py-0.5">
            {rows.map((row) => {
              const isDel = row.left.type === "deleted";
              const isEmpty = row.left.type === "empty";

              return (
                <div
                  key={`left-${row.id}`}
                  className={cn(
                    "flex items-stretch min-h-[20px] px-0 relative",
                    isDel && "bg-rose-500/15 text-rose-600 dark:text-rose-400",
                    isEmpty && "select-none"
                  )}
                  style={isEmpty ? { backgroundImage: HATCHED_PATTERN } : undefined}
                >
                  <div
                    className={cn(
                      "w-12 text-right pr-2.5 select-none text-[11px] font-mono shrink-0 border-r border-transparent",
                      isDel ? "text-rose-600 dark:text-rose-400 font-semibold" : "text-[var(--text-dim)]"
                    )}
                  >
                    {row.left.lineNumber !== undefined
                      ? `${row.left.lineNumber}${isDel ? "-" : " "}`
                      : ""}
                  </div>

                  <pre
                    className={cn(
                      "flex-1 font-mono text-[12px] pl-3 pr-2 whitespace-pre m-0 p-0 overflow-visible",
                      isDel ? "text-rose-700 dark:text-rose-300" : "text-[var(--text-primary)]"
                    )}
                  >
                    {row.left.content}
                  </pre>
                </div>
              );
            })}
          </div>
          )}
        </div>

        <div
          ref={rightScrollRef}
          onScroll={handleRightScroll}
          className="h-full overflow-y-auto overflow-x-auto bg-[var(--bg-editor)] select-text"
        >
          <div className="min-w-fit py-0.5">
            {rows.map((row) => {
              const isAdd = row.right.type === "added";
              const isEmpty = row.right.type === "empty";

              return (
                <div
                  key={`right-${row.id}`}
                  className={cn(
                    "flex items-stretch min-h-[20px] px-0 relative",
                    isAdd && "bg-sky-500/15 text-sky-700 dark:text-sky-400",
                    isEmpty && "select-none"
                  )}
                  style={isEmpty ? { backgroundImage: HATCHED_PATTERN } : undefined}
                >
                  <div
                    className={cn(
                      "w-12 text-right pr-2.5 select-none text-[11px] font-mono shrink-0 border-r border-transparent",
                      isAdd ? "text-sky-700 dark:text-sky-400 font-semibold" : "text-[var(--text-dim)]"
                    )}
                  >
                    {row.right.lineNumber !== undefined
                      ? `${row.right.lineNumber}${isAdd ? "+" : " "}`
                      : ""}
                  </div>

                  <pre
                    className={cn(
                      "flex-1 font-mono text-[12px] pl-3 pr-2 whitespace-pre m-0 p-0 overflow-visible",
                      isAdd ? "text-sky-800 dark:text-sky-300" : "text-[var(--text-primary)]"
                    )}
                  >
                    {row.right.content}
                  </pre>
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
});
