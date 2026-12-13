import { describe, expect, it } from "vitest";
import { canSwap, swapSteps, type ProxyInfo } from "./previsSwapMath";

describe("previs swap math (K-WF20)", () => {
  const proxy: ProxyInfo = {
    proxyId: "previs_hero",
    heroAssetId: "hero_rig_v2",
    objectCount: 3,
    offset: [1, 2, 3],
  };

  it("gates swap readiness", () => {
    expect(canSwap(proxy, "hero")).toBe(true);
    expect(canSwap(proxy, "previs_hero")).toBe(false);
    expect(canSwap(proxy, "")).toBe(false);
    expect(canSwap(null, "hero")).toBe(false);
  });

  it("describes the transfer steps", () => {
    const steps = swapSteps(proxy, { id: "hero", label: "Hero Rig v2" }, 4);
    expect(steps).toHaveLength(4);
    expect(steps[0]).toContain("[1, 2, 3]");
    expect(steps[1]).toContain("3 object(s)");
    expect(steps[2]).toContain("4 timeline marker(s)");
    expect(steps[3]).toContain("hero_rig_v2");
  });
});
