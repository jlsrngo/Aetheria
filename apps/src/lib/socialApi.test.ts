import { describe, expect, it } from "vitest";
import { mapEngineStatusToUi, parseScheduleTimestampMs } from "./socialApi";

describe("socialApi helpers", () => {
  it("maps engine schedule statuses to UI ScheduleStatus cleanly", () => {
    expect(mapEngineStatusToUi("published")).toBe("posted");
    expect(mapEngineStatusToUi("posted")).toBe("posted");
    expect(mapEngineStatusToUi("failed")).toBe("failed");
    expect(mapEngineStatusToUi("scheduled")).toBe("queued");
    expect(mapEngineStatusToUi("queued")).toBe("queued");
  });

  it("parses TODAY / TOMORROW / ISO date + time labels deterministically", () => {
    const base = new Date(2026, 11, 1, 10, 0, 0, 0).getTime();
    const todayTs = parseScheduleTimestampMs("TODAY", "18:30 WIB (Peak Audience)", base);
    const d1 = new Date(todayTs);
    expect(d1.getDate()).toBe(1);
    expect(d1.getHours()).toBe(18);
    expect(d1.getMinutes()).toBe(30);

    const tomTs = parseScheduleTimestampMs("TOMORROW", "12:15 WIB", base);
    const d2 = new Date(tomTs);
    expect(d2.getDate()).toBe(2);
    expect(d2.getHours()).toBe(12);
    expect(d2.getMinutes()).toBe(15);
  });
});
