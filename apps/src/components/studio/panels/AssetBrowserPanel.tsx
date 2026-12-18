import { memo, useMemo, useRef, useState } from "react";
import { Library, RefreshCw, Search, Upload, X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  buildCatalogTree,
  filterAssets,
  presentTypes,
  type AssetBrowserEntry,
  type AssetBrowserEntryType,
  type CatalogTreeNode,
} from "./assetBrowserMath";

export interface AssetBrowserPanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  /** Catalog entries from the headless asset library (M17); empty state when none. */
  entries?: AssetBrowserEntry[];
  onSelectEntry?: (entry: AssetBrowserEntry) => void;
  onImportFiles?: (files: FileList) => void;
  onRefresh?: () => void;
  isLoading?: boolean;
}

const TYPE_LABELS: Record<AssetBrowserEntryType, string> = {
  audio: "Audio",
  mesh: "3D / Mesh",
  image: "Image",
  video: "Video",
  action: "Action",
  rig: "Rig",
  material: "Material",
  mask: "Mask",
  greasePencil: "Grease Pencil",
  scene: "Scene",
  other: "Other",
};

/**
 * Asset Browser (roadmap M23, headless-first): thin viewer over the M17 asset
 * library catalog — search, type filter, and folder tree. All catalog logic lives
 * in `assetBrowserMath` (pure, tested); this panel only presents entries.
 */
export const AssetBrowserPanel = memo(function AssetBrowserPanel({
  width = "100%",
  isFloating = false,
  onClose,
  entries = [],
  onSelectEntry,
  onImportFiles,
  onRefresh,
  isLoading = false,
}: AssetBrowserPanelProps) {
  const [query, setQuery] = useState("");
  const [typeFilter, setTypeFilter] = useState<AssetBrowserEntryType | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const importInputRef = useRef<HTMLInputElement | null>(null);

  const filtered = useMemo(
    () => filterAssets(entries, query, typeFilter),
    [entries, query, typeFilter],
  );
  const tree = useMemo(() => buildCatalogTree(filtered), [filtered]);
  const types = useMemo(() => presentTypes(entries), [entries]);

  return (
    <div
      className="flex flex-col h-full min-h-0 text-[13px]"
      style={{ width }}
      data-testid="asset-browser-panel"
    >
      <div className="flex items-center gap-2 px-3 h-[38px] shrink-0 border-b border-[var(--border-color)]">
        <Library className="w-4 h-4 text-[var(--text-muted)]" />
        <span className="font-semibold tracking-wide">Asset Browser</span>
        <div className="flex-1" />
        {onImportFiles && (
          <>
            <input
              ref={importInputRef}
              type="file"
              multiple
              accept=".mp3,.wav,.m4a,.aac,.ogg,.flac,.glb,.gltf,.obj,.fbx,.usd,.usda,.usdc,.abc,.ply,.stl,.vrm,.png,.jpg,.jpeg,.svg,.webp,.gif,.mp4,.mov,.webm,.mkv,.json"
              className="hidden"
              onChange={(e) => {
                if (e.target.files && e.target.files.length > 0) {
                  onImportFiles(e.target.files);
                  e.target.value = "";
                }
              }}
            />
            <button
              type="button"
              onClick={() => importInputRef.current?.click()}
              title="Import Audio, 3D Mesh, Image, or Video"
              className="h-6 px-2 flex items-center gap-1 rounded text-[11px] font-medium border border-[var(--border-color)] hover:bg-[var(--bg-hover)] cursor-pointer"
              data-testid="asset-browser-import"
            >
              <Upload className="w-3 h-3" />
              <span>Import</span>
            </button>
          </>
        )}
        {onRefresh && (
          <button
            type="button"
            onClick={onRefresh}
            aria-label="Refresh assets"
            className="w-6 h-6 flex items-center justify-center rounded hover:bg-[var(--bg-hover)] cursor-pointer"
            data-testid="asset-browser-refresh"
          >
            <RefreshCw className={cn("w-3.5 h-3.5", isLoading && "animate-spin")} />
          </button>
        )}
        {onClose && (
          <button
            type="button"
            onClick={onClose}
            aria-label="Close asset browser"
            className="w-6 h-6 flex items-center justify-center rounded hover:bg-[var(--bg-hover)] cursor-pointer"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-3">
        <div className="flex items-center gap-2 rounded-[var(--radius-md)] border border-[var(--border-color)] px-2">
          <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search assets, tags, catalogs…"
            className="flex-1 bg-transparent outline-none py-1.5 min-w-0"
            aria-label="Search assets"
            data-testid="asset-browser-search"
          />
        </div>

        {types.length > 1 && (
          <div className="flex flex-wrap gap-1">
            <TypeChip label="All" active={typeFilter === null} onClick={() => setTypeFilter(null)} />
            {types.map((t) => (
              <TypeChip
                key={t}
                label={TYPE_LABELS[t]}
                active={typeFilter === t}
                onClick={() => setTypeFilter(typeFilter === t ? null : t)}
              />
            ))}
          </div>
        )}

        {entries.length === 0 ? (
          <div className="rounded-[var(--radius-md)] border border-dashed border-[var(--border-strong)] p-4 text-center text-[var(--text-muted)]">
            No assets registered.
            <div className="mt-1 text-[11px]">
              Assets scanned into the library (M17) will appear here grouped by catalog.
            </div>
          </div>
        ) : filtered.length === 0 ? (
          <div className="text-center text-[var(--text-muted)] py-4">No assets match the current filter.</div>
        ) : (
          <TreeLevel
            node={tree}
            depth={0}
            selectedId={selectedId}
            onSelect={(entry) => {
              setSelectedId(entry.id);
              onSelectEntry?.(entry);
            }}
          />
        )}

        {isFloating && (
          <div className="text-[11px] text-[var(--text-muted)]">
            Floating panel — drag the header to move, dock with the close action.
          </div>
        )}
      </div>
    </div>
  );
});

function TypeChip({
  label,
  active,
  onClick,
}: {
  label: string;
  active: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn(
        "px-2 py-0.5 rounded-full border text-[11px] cursor-pointer",
        active
          ? "border-[var(--border-strong)] bg-[var(--bg-hover)] font-semibold"
          : "border-[var(--border-color)] text-[var(--text-muted)] hover:bg-[var(--bg-hover)]",
      )}
    >
      {label}
    </button>
  );
}

function TreeLevel({
  node,
  depth,
  selectedId,
  onSelect,
}: {
  node: CatalogTreeNode;
  depth: number;
  selectedId: string | null;
  onSelect: (entry: AssetBrowserEntry) => void;
}) {
  return (
    <div className="flex flex-col gap-1" style={{ paddingLeft: depth ? 10 : 0 }}>
      {depth > 0 && (
        <div className="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-muted)] pt-1">
          {node.name}
        </div>
      )}
      {node.entries.map((entry) => (
        <button
          key={entry.id}
          type="button"
          onClick={() => onSelect(entry)}
          className={cn(
            "flex items-center gap-2 rounded-[var(--radius-md)] border px-2 py-1.5 text-left cursor-pointer",
            entry.id === selectedId
              ? "border-[var(--border-strong)] bg-[var(--bg-hover)]"
              : "border-transparent hover:bg-[var(--bg-hover)]",
          )}
        >
          <span className="text-[10px] uppercase tracking-wide text-[var(--text-muted)] shrink-0 w-14">
            {TYPE_LABELS[entry.type]}
          </span>
          <span className="font-medium truncate">{entry.name}</span>
        </button>
      ))}
      {node.folders.map((child) => (
        <TreeLevel
          key={child.path.join("/")}
          node={child}
          depth={depth + 1}
          selectedId={selectedId}
          onSelect={onSelect}
        />
      ))}
    </div>
  );
}
