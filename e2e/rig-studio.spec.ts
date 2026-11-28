import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { startLiveStack, type LiveStack } from "./live-stack.mjs";

async function applyTheme(page: Page, theme: "dark" | "light" | "neobrutalism") {
  await page.evaluate((t) => {
    document.documentElement.setAttribute("data-theme", t);
    document.documentElement.classList.remove("light", "dark", "neobrutalism");
    if (t === "neobrutalism") {
      document.documentElement.classList.add("light", "neobrutalism");
    } else {
      document.documentElement.classList.add(t);
    }
  }, theme);
}

test.describe("Aetheria Rig 3D/2.5D Studio Panel E2E (Real Engine + GPU + Browser)", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("toggles 3D Rig panel, loads presets & live GPU preview, switches character/stage, scrubs timeline, and renders across all 3 themes without console errors", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const appErrors: string[] = [];
    page.on("pageerror", (err) => appErrors.push(`pageerror: ${err.message}`));
    page.on("console", (msg) => {
      if (msg.type() === "error" && !msg.text().includes("fonts.googleapis.com")) {
        appErrors.push(`console.error: ${msg.text()}`);
      }
    });

    await page.addInitScript((ws) => {
      localStorage.setItem("aetheria_active_folder", ws);
    }, stack.workspaceDir);

    await page.goto(stack.webUrl, { waitUntil: "domcontentloaded" });

    // Open Studio preview tab if not already visible
    const rigToggle = page.getByRole("button", { name: "Toggle 3D Rig Preview" });
    if (!(await rigToggle.isVisible().catch(() => false))) {
      const studioBtn = page.getByRole("button", { name: /Studio/i }).first();
      if (await studioBtn.isVisible().catch(() => false)) {
        await studioBtn.click();
      }
    }

    await expect(rigToggle).toBeVisible({ timeout: 20_000 });
    await rigToggle.click();

    const panel = page.getByTestId("rig-studio-panel");
    await expect(panel).toBeVisible({ timeout: 15_000 });

    // Wait for live GPU-rendered PNG preview image to load with non-zero natural dimensions
    const previewImg = page.getByAltText("Aetheria Rig 3D Preview");
    await expect(previewImg).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(async () => previewImg.evaluate((el: HTMLImageElement) => el.naturalWidth), {
        timeout: 15_000,
      })
      .toBeGreaterThan(200);

    // Switch character preset to Nadia and stage to Jalan Senja, then scrub timeline
    await page.getByLabel("Pilih Karakter 3D Rig").selectOption("nadia");
    await page.getByLabel("Pilih Panggung 3D").selectOption("jalan_senja");
    await page.getByLabel("Scrub Timeline 3D Rig").fill("7.5");
    await expect
      .poll(async () => previewImg.evaluate((el: HTMLImageElement) => el.naturalWidth), {
        timeout: 15_000,
      })
      .toBeGreaterThan(200);

    // Inspect all 3 themes defined in apps/src/index.css
    const shotDir = process.env.AETHERIA_RIG_THEME_SHOTS_DIR;
    if (shotDir) fs.mkdirSync(shotDir, { recursive: true });
    for (const theme of ["dark", "light", "neobrutalism"] as const) {
      await applyTheme(page, theme);
      await page.waitForTimeout(120);
      if (shotDir) {
        await page.screenshot({ path: path.join(shotDir, `rig_panel_${theme}.png`) });
      }
    }

    expect(appErrors).toEqual([]);
  });
});
