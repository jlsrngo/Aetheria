// Geometry Nodes editor panel (K-SIM23, minimal mount): node palette
// grouped by family (zones framed), node-group list, Viewer toggles
// and the attribute Spreadsheet. Graph evaluation stays in Rust
// (`GeometryNodeGraph`); this panel emits typed requests only.
import { useState } from "react";
import { GEO_NODE_GROUPS, type SpreadsheetRow } from "./geoNodesPanelMath";

export type GeoNodeAction =
  | { type: "add_modifier"; kind: string }
  | { type: "toggle_viewer"; nodeId: string; enabled: boolean }
  | { type: "bake"; frames: number };

interface Props {
  onAction: (action: GeoNodeAction) => void;
  /** Attribute rows for the spreadsheet (from the evaluated mesh). */
  spreadsheet?: SpreadsheetRow[];
  /** Registered node-group names (K-SIM15 nested groups). */
  nodeGroups?: string[];
}

export function GeoNodesPanel({ onAction, spreadsheet = [], nodeGroups = [] }: Props) {
  const [viewerNode, setViewerNode] = useState("");
  const [frames, setFrames] = useState(120);
  return (
    <div className="flex flex-col gap-1.5" data-testid="geonodes-panel">
      <div className="text-[11px] font-medium text-[var(--text-primary)]">Geometry Nodes</div>
      {GEO_NODE_GROUPS.map((group) => (
        <div key={group.id} className="flex flex-col gap-0.5">
          <div className="text-[10px] text-[var(--text-muted)]">{group.label}</div>
          <div className="flex flex-wrap gap-1">
            {group.kinds.map((kind) => (
              <button
                key={kind}
                type="button"
                data-zone={group.isZone ? "true" : undefined}
                onClick={() => onAction({ type: "add_modifier", kind })}
                className={`h-5 px-1.5 rounded text-[10px] cursor-pointer bg-[var(--bg-card)] text-[var(--text-primary)] ${
                  group.isZone ? "border border-[#c47b2a]" : "border border-[var(--border-color)]"
                }`}
              >
                {kind}
              </button>
            ))}
          </div>
        </div>
      ))}
      {nodeGroups.length > 0 && (
        <div className="text-[10px] text-[var(--text-muted)]">
          Groups: {nodeGroups.join(", ")}
        </div>
      )}
      <div className="flex items-center gap-2 text-[10px] text-[var(--text-muted)]">
        <span>Viewer node</span>
        <input
          type="text"
          value={viewerNode}
          onChange={(e) => setViewerNode(e.target.value)}
          placeholder="node id"
          className="h-5 w-24 rounded bg-[var(--bg-card)] text-[var(--text-primary)] px-1"
          aria-label="Viewer node id"
        />
        <button
          type="button"
          onClick={() => onAction({ type: "toggle_viewer", nodeId: viewerNode, enabled: viewerNode.length > 0 })}
          className="h-5 px-2 rounded text-[10px] bg-[var(--bg-card)] text-[var(--text-primary)] cursor-pointer"
        >
          Preview
        </button>
        <span>Frames</span>
        <input
          type="number"
          min={1}
          value={frames}
          onChange={(e) => setFrames(Math.max(1, Math.round(Number(e.target.value) || 1)))}
          className="h-5 w-16 rounded bg-[var(--bg-card)] text-[var(--text-primary)] px-1"
          aria-label="GeoNodes bake frames"
        />
        <button
          type="button"
          onClick={() => onAction({ type: "bake", frames })}
          className="h-5 px-2 rounded text-[10px] bg-[var(--bg-card)] text-[var(--text-primary)] cursor-pointer"
        >
          Bake
        </button>
      </div>
      <div className="text-[10px] text-[var(--text-muted)]">Spreadsheet</div>
      {spreadsheet.length === 0 ? (
        <div className="text-[10px] text-[var(--text-muted)]">No attributes on the evaluated mesh yet.</div>
      ) : (
        <table className="w-full text-[10px] text-[var(--text-primary)]">
          <thead>
            <tr>
              <th className="text-left font-normal text-[var(--text-muted)]">Name</th>
              <th className="text-left font-normal text-[var(--text-muted)]">Domain</th>
              <th className="text-right font-normal text-[var(--text-muted)]">Count</th>
            </tr>
          </thead>
          <tbody>
            {spreadsheet.map((row) => (
              <tr key={`${row.domain}:${row.name}`}>
                <td>{row.name}</td>
                <td>{row.domain}</td>
                <td className="text-right">{row.count}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
