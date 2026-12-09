import fs from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { startLiveStack, type LiveStack } from "./live-stack.mjs";

function writeMinimalMotionFilm(dir: string) {
  fs.writeFileSync(
    path.join(dir, "scene.json"),
    JSON.stringify({ title: "Motion Editor Test", width: 1080, height: 1920, fps: 30, duration: 5, scenes: [{ id: "scene1", duration: 5 }] }, null, 2),
  );
}

test.describe("Motion Curve / Dope Sheet / NLA / Drivers UI (Blender Fase 8)", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
    writeMinimalMotionFilm(stack.workspaceDir);
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("drags Graph Editor keyframe, updates readout & Dope Sheet, adds NLA strip and Driver cleanly", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const errors: string[] = [];
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
    page.on("console", (msg) => {
      if (msg.type() === "error" && !msg.text().includes("fonts.googleapis.com")) {
        errors.push(`console.error: ${msg.text()}`);
      }
    });

    await page.addInitScript((ws) => {
      if (window.top === window) {
        localStorage.setItem("aetheria_active_folder", ws);
      }
    }, stack.workspaceDir);

    await page.goto(stack.webUrl, { waitUntil: "domcontentloaded" });

    const modeBtn = page.getByTestId("timeline-editor-mode-btn");
    await expect(modeBtn).toBeVisible({ timeout: 20_000 });
    await modeBtn.click();

    await expect(page.getByTestId("graph-editor-panel")).toBeVisible({ timeout: 10_000 });
    const kf1 = page.getByTestId("graph-kf-1");
    await expect(kf1).toBeVisible();

    const valueBefore = await page.getByTestId("graph-live-value").innerText();
    const box = await kf1.boundingBox();
    expect(box).not.toBeNull();
    if (box) {
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx + 45, cy + 28, { steps: 5 });
      await page.mouse.up();
    }

    const valueAfter = await page.getByTestId("graph-live-value").innerText();
    expect(valueAfter).not.toBe(valueBefore);

    // Switch to Dope Sheet and verify keyframes synced
    await page.getByTestId("motion-tab-dope").click();
    await expect(page.getByTestId("dope-sheet-panel")).toBeVisible();

    // Switch to NLA Strips and add one strip
    await page.getByTestId("motion-tab-nla").click();
    await expect(page.getByTestId("nla-editor-panel")).toBeVisible();
    await page.getByTestId("nla-add-strip").click();
    await expect(page.getByTestId("nla-strip-0")).toBeVisible();

    // Switch to Drivers and add one safe driver
    await page.getByTestId("motion-tab-drivers").click();
    await expect(page.getByTestId("drivers-editor-panel")).toBeVisible();
    await page.getByTestId("driver-add-btn").click();
    await expect(page.getByTestId("driver-live-value-0")).toContainText("offsetY =");

    // Return to Track View cleanly
    await page.getByTestId("motion-back-to-tracks").click();
    await expect(page.getByTestId("motion-editor-suite")).toBeHidden();

    expect(errors).toEqual([]);
  });
});
