
export interface OutlinerNodeLike {
  id: string;
  label: string;
  kind: string;
  badges?: string[];
  children?: OutlinerNodeLike[];
}

export interface OutlinerRow {
  id: string;
  label: string;
  kind: string;
  depth: number;
  hasChildren: boolean;
  badges: string[];
}

export interface OutlinerModeInfo {
  id: string;
  label: string;
}

export const OUTLINER_MODES: OutlinerModeInfo[] = [
  { id: "view-layer", label: "View Layer" },
  { id: "scenes", label: "Scenes" },
  { id: "data-api", label: "Data API" },
  { id: "libraries", label: "Libraries" },
  { id: "orphaned-data", label: "Orphaned Data" },
  { id: "library-overrides", label: "Library Overrides" },
  { id: "video-sequencer", label: "Video Sequencer" },
];

export function flattenOutliner(
  nodes: OutlinerNodeLike[],
  collapsed: ReadonlySet<string>,
): OutlinerRow[] {
  const out: OutlinerRow[] = [];
  const walk = (node: OutlinerNodeLike, depth: number) => {
    out.push({
      id: node.id,
      label: node.label,
      kind: node.kind,
      depth,
      hasChildren: (node.children?.length ?? 0) > 0,
      badges: node.badges ?? [],
    });
    if (collapsed.has(node.id)) return;
    for (const c of node.children ?? []) walk(c, depth + 1);
  };
  for (const n of nodes) walk(n, 0);
  return out;
}

export function toggleCollapsed(collapsed: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(collapsed);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return next;
}

export function filterOutliner(
  nodes: OutlinerNodeLike[],
  query: string,
): OutlinerNodeLike[] {
  const q = query.trim().toLowerCase();
  if (q.length === 0) return nodes;
  const matches = (n: OutlinerNodeLike) =>
    n.label.toLowerCase().includes(q) ||
    n.id.toLowerCase().includes(q) ||
    n.kind.toLowerCase().includes(q) ||
    (n.badges ?? []).some((b) => b.toLowerCase().includes(q));
  const keep = (n: OutlinerNodeLike): OutlinerNodeLike | null => {
    const kids = (n.children ?? [])
      .map(keep)
      .filter((c): c is OutlinerNodeLike => c !== null);
    if (matches(n) || kids.length > 0) {
      return { ...n, children: kids };
    }
    return null;
  };
  return nodes.map(keep).filter((n): n is OutlinerNodeLike => n !== null);
}

export type LinkCell = "include" | "exclude" | "block" | "all" | "none";

export interface LightLinkEntryLike {
  targetId: string;
  state: "include" | "exclude";
}

export function lightLinkCell(
  collectionId: string,
  receivers: LightLinkEntryLike[],
  blockers: LightLinkEntryLike[],
): LinkCell {
  for (const b of blockers) {
    if (b.state === "include" && b.targetId === collectionId) return "block";
  }
  if (receivers.length === 0) return "all";
  let included = false;
  for (const r of receivers) {
    if (r.targetId === collectionId) {
      if (r.state === "exclude") return "exclude";
      included = true;
    }
  }
  return included ? "include" : "none";
}
