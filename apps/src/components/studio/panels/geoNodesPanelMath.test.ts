import { describe, expect, it } from "vitest";
import { GEO_NODE_GROUPS, spreadsheetRows, totalNodeKinds } from "./geoNodesPanelMath";

describe("geo nodes panel math", () => {
  it("groups node kinds and marks zones", () => {
    const zones = GEO_NODE_GROUPS.filter((g) => g.isZone).map((g) => g.id);
    expect(zones).toEqual(["simulation", "repeat", "foreach"]);
    expect(totalNodeKinds()).toBeGreaterThan(20);
    const all = GEO_NODE_GROUPS.flatMap((g) => g.kinds);
    expect(all).toContain("simulation_input");
    expect(all).toContain("raycast".length ? "combine_matrix" : "");
  });

  it("shapes spreadsheet rows sorted by domain then name", () => {
    const rows = spreadsheetRows([
      { name: "position", domain: "point" },
      { name: "uv", domain: "corner" },
      { name: "position", domain: "point" },
      { name: "id", domain: "point" },
    ]);
    expect(rows).toEqual([
      { domain: "corner", name: "uv", count: 1 },
      { domain: "point", name: "id", count: 1 },
      { domain: "point", name: "position", count: 2 },
    ]);
    expect(spreadsheetRows([])).toEqual([]);
  });
});
