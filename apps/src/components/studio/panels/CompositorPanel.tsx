import { memo, useMemo, useState } from "react";
import { X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  NODE_PALETTE,
  flattenCubicBezier,
  layoutDagNodes,
  maskBounds,
  validateDagLinks,
  type DagLinkLike,
  type DagNodeLike,
  type Pt,
} from "./compositorPanelMath";

export interface CompositorPanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  /** Current DAG nodes (backend `DagNodeKind` snake_case tags, K-CMP19). */
  nodes?: DagNodeLike[];
  links?: DagLinkLike[];
  /** First mask spline control points (p0, h1, h2, p3) shown as overlay. */
  maskPoints?: Pt[];
  onAddNode?: (kind: string) => void;
  onSelectNode?: (id: string) => void;
}

/**
 * Compositor Node Editor (K-CMP19): node palette, layered graph
 * canvas with link validation, and a mask spline overlay. Purely
 * presentational — the parent owns the DAG state and persists it
 * through the Studio bridge / `compositor_director` contract.
 */
export const CompositorPanel = memo(function CompositorPanel({
  width = "100%",
  isFloating = false,
  onClose,
  nodes = [],
  links = [],
  maskPoints = [],
  onAddNode,
  onSelectNode,
}: CompositorPanelProps) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const placements = useMemo(() => layoutDagNodes(nodes, links), [nodes, links]);
  const errors = useMemo(() => validateDagLinks(nodes, links), [nodes, links]);
  const maskPolyline = useMemo(() => {
    if (maskPoints.length < 4) return "";
    const [p0, p1, p2, p3] = maskPoints;
    return flattenCubicBezier(p0, p1, p2, p3, 24)
      .map((p) => `${p.x},${p.y}`)
      .join(" ");
  }, [maskPoints]);
  const bounds = useMemo(() => maskBounds(maskPoints), [maskPoints]);
  const maxX = Math.max(320, ...[...placements.values()].map((p) => p.x + 200));
  const maxY = Math.max(240, ...[...placements.values()].map((p) => p.y + 70));

  return (
    <div
      className={cn(
        "flex flex-col overflow-hidden rounded-md border border-border bg-card text-card-foreground",
        isFloating && "shadow-lg",
      )}
      style={{ width }}
    >
      <div className="flex items-center justify-between border-b border-border px-3 py-2">
        <span className="text-xs font-semibold tracking-wide">Compositor</span>
        <div className="flex items-center gap-2">
          <span className="text-[11px] text-muted-foreground">
            {nodes.length} nodes · {links.length} links
          </span>
          {onClose ? (
            <button type="button" aria-label="Close compositor panel" onClick={onClose}>
              <X className="h-3.5 w-3.5" />
            </button>
          ) : null}
        </div>
      </div>

      <div className="flex max-h-28 flex-wrap gap-x-3 gap-y-1 overflow-auto border-b border-border px-3 py-2">
        {NODE_PALETTE.map((cat) => (
          <span key={cat.category} className="flex items-center gap-1">
            <span className="text-[10px] font-semibold uppercase text-muted-foreground">
              {cat.category}
            </span>
            {cat.kinds.map((k) => (
              <button
                key={k.kind}
                type="button"
                className="rounded border border-border px-1.5 py-0.5 text-[11px] hover:bg-accent"
                onClick={() => onAddNode?.(k.kind)}
              >
                {k.label}
              </button>
            ))}
          </span>
        ))}
      </div>

      <div className="relative overflow-auto" style={{ height: 320 }}>
        <div className="relative" style={{ width: maxX, height: maxY }}>
          <svg className="absolute inset-0" width={maxX} height={maxY}>
            {links.map((l, i) => {
              const a = placements.get(l.fromNode);
              const b = placements.get(l.toNode);
              if (!a || !b) return null;
              return (
                <line
                  key={i}
                  x1={a.x + 180}
                  y1={a.y + 27}
                  x2={b.x}
                  y2={b.y + 27}
                  stroke="currentColor"
                  strokeOpacity={0.4}
                />
              );
            })}
          </svg>
          {nodes.map((n) => {
            const p = placements.get(n.id);
            if (!p) return null;
            return (
              <button
                key={n.id}
                type="button"
                className={cn(
                  "absolute rounded border px-2 py-1 text-left text-[11px]",
                  selectedId === n.id
                    ? "border-primary bg-primary/10"
                    : "border-border bg-background",
                )}
                style={{ left: p.x, top: p.y, width: 180, height: 54 }}
                onClick={() => {
                  setSelectedId(n.id);
                  onSelectNode?.(n.id);
                }}
              >
                <div className="font-medium">{n.id}</div>
                <div className="text-muted-foreground">{n.kind}</div>
              </button>
            );
          })}
          {maskPolyline ? (
            <svg className="absolute right-2 top-2" width={160} height={110} viewBox={`${bounds.minX} ${bounds.minY} ${Math.max(1, bounds.maxX - bounds.minX)} ${Math.max(1, bounds.maxY - bounds.minY)}`}>
              <polyline points={maskPolyline} fill="none" stroke="currentColor" strokeOpacity={0.7} />
            </svg>
          ) : null}
        </div>
      </div>

      {errors.length > 0 ? (
        <ul className="border-t border-border px-3 py-1 text-[11px] text-destructive">
          {errors.map((e, i) => (
            <li key={i}>{e}</li>
          ))}
        </ul>
      ) : null}
    </div>
  );
});
