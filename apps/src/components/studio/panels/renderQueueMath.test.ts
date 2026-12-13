import { describe, expect, it } from "vitest";
import { canResume, frameRows, nextFrameToRender, queueProgress } from "./renderQueueMath";

describe("render queue math (K-WF20)", () => {
  const frames = {
    "1": "done",
    "2": "done",
    "3": "failed",
    "4": "pending",
    "5": "placeholder",
  };

  it("computes progress and resume point", () => {
    expect(queueProgress(frames)).toEqual({ done: 2, failed: 1, total: 5, percent: 40 });
    expect(nextFrameToRender(frames)).toBe(3);
    expect(canResume(frames)).toBe(true);
    expect(canResume({ "1": "done" })).toBe(false);
    expect(queueProgress({})).toEqual({ done: 0, failed: 0, total: 0, percent: 100 });
  });

  it("orders frame rows numerically", () => {
    const rows = frameRows({ "10": "pending", "2": "done", "1": "failed" });
    expect(rows.map((r) => r.frame)).toEqual([1, 2, 10]);
    expect(rows[0].status).toBe("failed");
  });
});
