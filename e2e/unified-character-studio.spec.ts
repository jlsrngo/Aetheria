import { expect, test } from "@playwright/test";
import { startLiveStack, type LiveStack } from "./live-stack.mjs";

test.describe("Aetheria Unified 3D Character Studio E2E (AT-11: Real Engine + WebGL2 + wgpu + GLB)", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("builds unified humanoid, steps frames, edits gizmo/material/bone keyframes, toggles ragdoll & transparent wgpu BG, and exports GLB", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const appErrors: string[] = [];
    page.on("pageerror", (err) => appErrors.push(`pageerror: ${err.message}`));
    page.on("console", (msg) => {
      const txt = msg.text();
      if (msg.type() === "error" && !txt.includes("fonts.googleapis.com")) {
        appErrors.push(`console.error: ${txt}`);
      }
    });

    await page.addInitScript((ws) => {
      localStorage.setItem("aetheria_active_folder", ws);
    }, stack.workspaceDir);

    if (!stack.webUrl) {
      throw new Error("Live web server URL not started");
    }
    await page.goto(stack.webUrl, { waitUntil: "domcontentloaded" });

    const rigToggle = page.getByRole("button", { name: "Toggle 3D Rig Preview" });
    if (!(await rigToggle.isVisible().catch(() => false))) {
      const studioBtn = page.getByRole("button", { name: /Studio/i }).first();
      if (await studioBtn.isVisible().catch(() => false)) {
        await studioBtn.click();
      }
    }
    await expect(rigToggle).toBeVisible({ timeout: 20_000 });
    await rigToggle.click();

    await expect(page.getByTestId("rig-studio-panel")).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: "Unified 3D" }).click();

    const unifiedPanel = page.getByTestId("unified-character-studio-panel");
    await expect(unifiedPanel).toBeVisible({ timeout: 15_000 });

    // Wait for real Rust UnifiedScene build (17 parts · 19 bones · 17 PBR · BoneDry OK)
    await expect(unifiedPanel).toContainText("17 parts", { timeout: 30_000 });
    await expect(unifiedPanel).toContainText("BoneDry OK", { timeout: 15_000 });

    // Explicit Prev/Next Frame navigation (`MVC §2.7`)
    const readout = page.getByTestId("unified-frame-readout");
    const beforeFrame = (await readout.textContent()) ?? "";
    await page.getByRole("button", { name: "Next Frame 3D" }).click();
    await expect(readout).not.toHaveText(beforeFrame);
    await page.getByRole("button", { name: "Prev Frame 3D" }).click();
    await expect(readout).toHaveText(beforeFrame);

    // Select entity (`cloak`) and apply Transform Gizmo + Material Re-Bake
    await unifiedPanel.getByRole("button", { name: "cloak", exact: true }).click();
    await unifiedPanel.getByRole("button", { name: "+Y", exact: true }).click();
    await expect(unifiedPanel).toContainText("rev: 2", { timeout: 15_000 });

    // Add per-bone keyframe on timeline (`MVC §2.7`)
    await page.getByTestId("unified-add-bone-keyframe").click();
    await expect(unifiedPanel).toContainText("head@", { timeout: 10_000 });

    // Toggle Jolt Ragdoll on -> observe RAGDOLL state -> toggle off (`MVC §2.4`)
    await page.getByTestId("unified-ragdoll-toggle").click();
    await expect(unifiedPanel).toContainText("Jolt: RAGDOLL", { timeout: 15_000 });
    await page.getByTestId("unified-ragdoll-toggle").click();
    await expect(unifiedPanel).not.toContainText("Jolt: RAGDOLL", { timeout: 15_000 });

    // Toggle Transparent Alpha BG and switch to wgpu GPU Final backend (`MVC §2.6`)
    await page.getByTestId("unified-transparent-bg-toggle").click();
    await page.getByLabel("Backend Render 3D").selectOption("wgpu");
    const previewImg = page.getByAltText("Unified 3D Character Viewport");
    await expect(previewImg).toBeVisible({ timeout: 25_000 });
    await expect
      .poll(
        async () =>
          previewImg.evaluate((el: HTMLImageElement) => el.naturalWidth > 0 && el.naturalHeight > 0),
        { timeout: 20_000 }
      )
      .toBe(true);

    // Export validated GLB into isolated workspace (`AT-12`)
    await unifiedPanel.getByRole("button", { name: "Export GLB" }).click();
    await expect(unifiedPanel).toContainText("GLB Validated", { timeout: 20_000 });

    expect(appErrors).toEqual([]);
  });
});
