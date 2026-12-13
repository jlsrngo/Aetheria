import { memo, useMemo, useState } from "react";
import { X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  canSwap,
  swapSteps,
  type HeroInfo,
  type ProxyInfo,
} from "./previsSwapMath";

export interface PrevisSwapReportLike {
  movedObjects: string[];
  transferredMarkers: number;
  heroAssetId: string;
}

export interface PrevisSwapPanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  proxies?: ProxyInfo[];
  heroes?: HeroInfo[];
  /** Markers bound to the selected proxy (for the step preview). */
  markerCountFor?: (proxyId: string) => number;
  report?: PrevisSwapReportLike | null;
  onSwap?: (proxyId: string, heroId: string) => void;
}

/**
 * Previs → Hero Swap wizard (K-WF20): pick a stand-in proxy and a
 * hero collection, preview the exact transfer steps the Rust
 * `previs::execute_swap` performs, then execute via callback.
 */
export const PrevisSwapPanel = memo(function PrevisSwapPanel({
  width = "100%",
  isFloating = false,
  onClose,
  proxies = [],
  heroes = [],
  markerCountFor,
  report = null,
  onSwap,
}: PrevisSwapPanelProps) {
  const [proxyId, setProxyId] = useState<string | null>(null);
  const [heroId, setHeroId] = useState<string | null>(null);
  const proxy = useMemo(
    () => proxies.find((p) => p.proxyId === proxyId) ?? null,
    [proxies, proxyId],
  );
  const hero = useMemo(
    () => heroes.find((h) => h.id === heroId) ?? null,
    [heroes, heroId],
  );
  const ready = canSwap(proxy, heroId);
  const steps = useMemo(() => {
    if (!proxy || !hero) return [];
    return swapSteps(proxy, hero, markerCountFor?.(proxy.proxyId) ?? 0);
  }, [proxy, hero, markerCountFor]);

  return (
    <div
      className={cn(
        "flex flex-col overflow-hidden rounded-md border border-border bg-card text-card-foreground",
        isFloating && "shadow-lg",
      )}
      style={{ width }}
    >
      <div className="flex items-center justify-between border-b border-border px-3 py-2">
        <span className="text-xs font-semibold tracking-wide">Previs → Hero Swap</span>
        {onClose ? (
          <button type="button" aria-label="Close previs swap panel" onClick={onClose}>
            <X className="h-3.5 w-3.5" />
          </button>
        ) : null}
      </div>

      <div className="flex flex-col gap-2 px-3 py-2 text-xs">
        <label className="flex flex-col gap-1">
          <span className="text-muted-foreground">Previs proxy collection</span>
          <select
            className="rounded border border-border bg-background px-2 py-1"
            value={proxyId ?? ""}
            onChange={(e) => setProxyId(e.target.value || null)}
          >
            <option value="">Select proxy…</option>
            {proxies.map((p) => (
              <option key={p.proxyId} value={p.proxyId}>
                {p.proxyId} → {p.heroAssetId} ({p.objectCount} objects)
              </option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-muted-foreground">Hero collection</span>
          <select
            className="rounded border border-border bg-background px-2 py-1"
            value={heroId ?? ""}
            onChange={(e) => setHeroId(e.target.value || null)}
          >
            <option value="">Select hero…</option>
            {heroes.map((h) => (
              <option key={h.id} value={h.id}>
                {h.label}
              </option>
            ))}
          </select>
        </label>

        {steps.length > 0 ? (
          <ol className="list-decimal space-y-0.5 pl-4 text-muted-foreground">
            {steps.map((s, i) => (
              <li key={i}>{s}</li>
            ))}
          </ol>
        ) : null}

        <button
          type="button"
          disabled={!ready}
          className="rounded bg-primary px-3 py-1.5 text-primary-foreground disabled:opacity-40"
          onClick={() => {
            if (proxy && heroId) onSwap?.(proxy.proxyId, heroId);
          }}
        >
          Execute swap
        </button>

        {report ? (
          <div className="rounded border border-border px-2 py-1 text-muted-foreground">
            Swapped to hero asset <span className="text-foreground">{report.heroAssetId}</span>:{" "}
            {report.movedObjects.length} object(s), {report.transferredMarkers} marker(s) transferred.
          </div>
        ) : null}
      </div>
    </div>
  );
});
