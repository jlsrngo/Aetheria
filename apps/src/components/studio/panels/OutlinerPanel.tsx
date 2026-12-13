import { memo, useMemo, useState } from "react";
import { ChevronDown, ChevronRight, X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  OUTLINER_MODES,
  filterOutliner,
  flattenOutliner,
  lightLinkCell,
  toggleCollapsed,
  type LightLinkEntryLike,
  type OutlinerNodeLike,
} from "./outlinerPanelMath";

export interface OutlinerPanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  /** Current mode id (see OUTLINER_MODES). */
  mode?: string;
  /** Forest for the active mode (from the Rust outliner model). */
  nodes?: OutlinerNodeLike[];
  /** Collection ids (rows of the light-linking matrix). */
  matrixCollections?: { id: string; label: string }[];
  /** Light ids (columns of the light-linking matrix). */
  matrixLights?: { id: string; label: string }[];
  receivers?: LightLinkEntryLike[];
  blockers?: LightLinkEntryLike[];
  onModeChange?: (mode: string) => void;
  onSelect?: (id: string) => void;
}

/**
 * Scene Outliner (K-WF20): mode tabs, search, collapsible tree,
 * and the collection × light linking matrix. Presentational —
 * trees come from the Rust `scene_core::outliner` model via the
 * Studio bridge; this panel owns only view state (query/collapse).
 */
export const OutlinerPanel = memo(function OutlinerPanel({
  width = "100%",
  isFloating = false,
  onClose,
  mode = "view-layer",
  nodes = [],
  matrixCollections = [],
  matrixLights = [],
  receivers = [],
  blockers = [],
  onModeChange,
  onSelect,
}: OutlinerPanelProps) {
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const filtered = useMemo(() => filterOutliner(nodes, query), [nodes, query]);
  const rows = useMemo(() => flattenOutliner(filtered, collapsed), [filtered, collapsed]);

  return (
    <div
      className={cn(
        "flex flex-col overflow-hidden rounded-md border border-border bg-card text-card-foreground",
        isFloating && "shadow-lg",
      )}
      style={{ width }}
    >
      <div className="flex items-center justify-between border-b border-border px-3 py-2">
        <span className="text-xs font-semibold tracking-wide">Outliner</span>
        {onClose ? (
          <button type="button" aria-label="Close outliner" onClick={onClose}>
            <X className="h-3.5 w-3.5" />
          </button>
        ) : null}
      </div>

      <div className="flex flex-wrap gap-1 border-b border-border px-2 py-1.5">
        {OUTLINER_MODES.map((m) => (
          <button
            key={m.id}
            type="button"
            className={cn(
              "rounded px-1.5 py-0.5 text-[11px]",
              mode === m.id ? "bg-primary text-primary-foreground" : "hover:bg-accent",
            )}
            onClick={() => onModeChange?.(m.id)}
          >
            {m.label}
          </button>
        ))}
      </div>

      <input
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        placeholder="Filter…"
        className="border-b border-border bg-transparent px-3 py-1.5 text-xs outline-none"
      />

      <div className="max-h-64 overflow-auto py-1">
        {rows.map((row) => (
          <div
            key={row.id}
            className="flex cursor-pointer items-center gap-1 px-2 py-0.5 text-xs hover:bg-accent"
            style={{ paddingLeft: 8 + row.depth * 16 }}
            onClick={() => onSelect?.(row.id)}
          >
            {row.hasChildren ? (
              <button
                type="button"
                aria-label={`Toggle ${row.label}`}
                onClick={(e) => {
                  e.stopPropagation();
                  setCollapsed((prev) => toggleCollapsed(prev, row.id));
                }}
              >
                {collapsed.has(row.id) ? (
                  <ChevronRight className="h-3 w-3" />
                ) : (
                  <ChevronDown className="h-3 w-3" />
                )}
              </button>
            ) : (
              <span className="w-3" />
            )}
            <span>{row.label}</span>
            <span className="text-[10px] text-muted-foreground">{row.kind}</span>
            {row.badges.map((b) => (
              <span
                key={b}
                className="rounded bg-muted px-1 text-[10px] text-muted-foreground"
              >
                {b}
              </span>
            ))}
          </div>
        ))}
        {rows.length === 0 ? (
          <div className="px-3 py-2 text-[11px] text-muted-foreground">No entries.</div>
        ) : null}
      </div>

      {matrixCollections.length > 0 && matrixLights.length > 0 ? (
        <table className="w-full border-t border-border text-[11px]">
          <thead>
            <tr>
              <th className="px-2 py-1 text-left font-medium">Light linking</th>
              {matrixLights.map((l) => (
                <th key={l.id} className="px-2 py-1 text-left font-medium">
                  {l.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {matrixCollections.map((c) => (
              <tr key={c.id}>
                <td className="px-2 py-0.5">{c.label}</td>
                {matrixLights.map((l) => {
                  const cell = lightLinkCell(c.id, receivers, blockers);
                  return (
                    <td
                      key={l.id}
                      className={cn(
                        "px-2 py-0.5",
                        cell === "block" && "text-destructive",
                        cell === "include" && "text-emerald-500",
                        cell === "exclude" && "text-amber-500",
                      )}
                    >
                      {cell}
                      {l.id === matrixLights[0]?.id ? "" : ""}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
    </div>
  );
});
