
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
  path: string[];
  folders: CatalogTreeNode[];
  entries: AssetBrowserEntry[];
}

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
