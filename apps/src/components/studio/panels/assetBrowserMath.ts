// Pure asset-browser view-model helpers (roadmap M23, headless-first).
// Mirrors the Rust `scene-core::asset_library` catalog semantics (M17) on the
// TypeScript side: entries carry catalog paths; this module builds the folder
// tree and applies search/type filters for the thin Asset Browser panel.

export type AssetBrowserEntryType =
  | "audio"
  | "mesh"
  | "image"
  | "video"
  | "action"
  | "rig"
  | "material"
  | "mask"
  | "greasePencil"
  | "scene"
  | "other";

export interface AssetBrowserEntry {
  id: string;
  name: string;
  type: AssetBrowserEntryType;
  sourcePath: string;
  catalogPath: string[];
  tags: string[];
  fingerprint: number;
}

export interface CatalogTreeNode {
  name: string;
  /** Full catalog path of this folder (empty array for the synthetic root). */
  path: string[];
  folders: CatalogTreeNode[];
  entries: AssetBrowserEntry[];
}

/** Builds the nested catalog tree from flat entries (folder = path segment). */
export function buildCatalogTree(entries: AssetBrowserEntry[]): CatalogTreeNode {
  const root: CatalogTreeNode = { name: "", path: [], folders: [], entries: [] };
  for (const entry of entries) {
    let node = root;
    const currentPath: string[] = [];
    for (const segment of entry.catalogPath) {
      currentPath.push(segment);
      let child = node.folders.find((f) => f.name === segment);
      if (!child) {
        child = { name: segment, path: [...currentPath], folders: [], entries: [] };
        node.folders.push(child);
        node.folders.sort((a, b) => a.name.localeCompare(b.name));
      }
      node = child;
    }
    node.entries.push(entry);
  }
  const sortEntries = (n: CatalogTreeNode) => {
    n.entries.sort((a, b) => a.name.localeCompare(b.name));
    n.folders.forEach(sortEntries);
  };
  sortEntries(root);
  return root;
}

/** Case-insensitive search over name/tags/catalog segments (empty query matches all). */
export function filterAssets(
  entries: AssetBrowserEntry[],
  query: string,
  typeFilter: AssetBrowserEntryType | null,
): AssetBrowserEntry[] {
  const q = query.trim().toLowerCase();
  return entries.filter((e) => {
    if (typeFilter && e.type !== typeFilter) return false;
    if (!q) return true;
    return (
      e.name.toLowerCase().includes(q) ||
      e.tags.some((t) => t.toLowerCase().includes(q)) ||
      e.catalogPath.some((c) => c.toLowerCase().includes(q))
    );
  });
}

/** Distinct asset types present, in first-seen order (for filter chips). */
export function presentTypes(entries: AssetBrowserEntry[]): AssetBrowserEntryType[] {
  const seen: AssetBrowserEntryType[] = [];
  for (const e of entries) {
    if (!seen.includes(e.type)) seen.push(e.type);
  }
  return seen;
}

export interface WorkspaceStaticFileLike {
  id: string;
  name: string;
  fileType: string;
  path: string;
  relativePath: string;
  size?: string;
  bytes?: number;
}

const VALID_TYPES = new Set<AssetBrowserEntryType>([
  "audio",
  "mesh",
  "image",
  "video",
  "action",
  "rig",
  "material",
  "mask",
  "greasePencil",
  "scene",
  "other",
]);

/** Maps a backend `NexusStaticFile` (`assets.rs`) into an `AssetBrowserEntry`. */
export function mapWorkspaceFileToAssetEntry(
  file: WorkspaceStaticFileLike,
): AssetBrowserEntry {
  const normalizedType = VALID_TYPES.has(file.fileType as AssetBrowserEntryType)
    ? (file.fileType as AssetBrowserEntryType)
    : "other";
  const parts = file.relativePath.replace(/\\/g, "/").split("/").filter(Boolean);
  const catalogPath = parts.length > 1 ? parts.slice(0, -1) : [];
  return {
    id: file.id || file.relativePath,
    name: file.name,
    type: normalizedType,
    sourcePath: file.relativePath,
    catalogPath,
    tags: [normalizedType, ...(file.size ? [file.size] : [])],
    fingerprint: file.bytes ?? 0,
  };
}

/** Chooses the workspace subfolder for an imported file by extension. */
export function targetSubfolderForImportFile(fileName: string): string {
  const ext = fileName.split(".").pop()?.toLowerCase() ?? "";
  if (["mp3", "wav", "m4a", "aac", "ogg", "flac"].includes(ext)) return "audio";
  if (
    ["glb", "gltf", "obj", "fbx", "usd", "usda", "usdc", "abc", "ply", "stl", "vrm"].includes(
      ext,
    )
  ) {
    return "models";
  }
  if (["png", "jpg", "jpeg", "svg", "webp", "gif"].includes(ext)) return "img";
  if (["mp4", "mov", "webm", "mkv"].includes(ext)) return "media";
  return "assets";
}
