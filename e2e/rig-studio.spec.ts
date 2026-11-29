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

test.describe("Aetheria Rig Minimal LLM-First Studio Panel E2E (Real Engine + GPU + Browser)", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("renders minimal LLM-first 9:16 GPU preview, reloads LLM-written rig-film.json, handles invalid spec cleanly, and renders across all 3 themes", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const appErrors: string[] = [];
    let allowExpected400 = false;
    page.on("pageerror", (err) => appErrors.push(`pageerror: ${err.message}`));
    page.on("console", (msg) => {
      const txt = msg.text();
      if (msg.type() === "error" && !txt.includes("fonts.googleapis.com")) {
        if (allowExpected400 && txt.includes("400")) return;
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

    const panel = page.getByTestId("rig-studio-panel");
    await expect(panel).toBeVisible({ timeout: 15_000 });

    // Confirm minimal UI: no cluttered dropdowns or form drawers
    await expect(panel.locator("select")).toHaveCount(0);

    const previewImg = page.getByAltText("Aetheria Rig 3D Preview");
    await expect(previewImg).toBeVisible({ timeout: 20_000 });

    // Default 9:16 portrait preview (360x640)
    await expect
      .poll(
        async () =>
          previewImg.evaluate((el: HTMLImageElement) => ({
            w: el.naturalWidth,
            h: el.naturalHeight,
          })),
        { timeout: 15_000 }
      )
      .toEqual({ w: 360, h: 640 });

    // Simulate LLM writing a custom 9:16 Anime On-2s rig-film.json into workspace -> 1-click reload
    const llmSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 1080,
      height: 1920,
      fps: 24,
      anime_stepped_fps: 12,
      stage: { preset: "jalan_senja", props: [] },
      actors: [{ id: "aria", preset: "aria", start_pos: [0, 0, 0], start_yaw: 15 }],
      timeline: [{ t: [0, 4], actor: "aria", base: "walk", move_to: [1.2, 0, 0], yaw: 80, yaw_to: 80, expr: "semangat" }],
      camera: [{ t: [0, 4], mode: "track", target: "aria", dist: 3.2, fov: 44 }],
    };
    fs.writeFileSync(path.join(stack.workspaceDir, "rig-film.json"), JSON.stringify(llmSpec, null, 2), "utf8");
    // Simulate engine SSE file.edited notification after LLM writes rig-film.json -> auto-reloads with zero clicks!
    await page.evaluate(() => {
      window.dispatchEvent(new CustomEvent("aetheria:sse-file-edited", { detail: { path: "rig-film.json" } }));
    });
    await expect(page.getByTestId("rig-spec-badge")).toContainText("rig-film.json", { timeout: 10_000 });
    await expect(page.getByTestId("rig-spec-badge")).toContainText("12fps");

    await page.getByLabel("Scrub Timeline 3D Rig").fill("2.5");
    await expect
      .poll(async () => previewImg.evaluate((el: HTMLImageElement) => el.naturalHeight), {
        timeout: 15_000,
      })
      .toBe(640);

    // Inspect all 3 themes defined in apps/src/index.css
    const shotDir = process.env.AETHERIA_RIG_THEME_SHOTS_DIR;
    if (shotDir) fs.mkdirSync(shotDir, { recursive: true });
    for (const theme of ["dark", "light", "neobrutalism"] as const) {
      await applyTheme(page, theme);
      await page.waitForTimeout(120);
      if (shotDir) {
        await page.screenshot({ path: path.join(shotDir, `rig_minimal_${theme}.png`) });
      }
    }

    // Failure path: malformed rig-film.json shows clear alert without crashing
    allowExpected400 = true;
    fs.writeFileSync(path.join(stack.workspaceDir, "rig-film.json"), "{ invalid json", "utf8");
    await page.getByRole("button", { name: "Muat Ulang Spec Rig" }).click();
    await expect(page.getByRole("alert")).toBeVisible({ timeout: 10_000 });
    allowExpected400 = false;

    expect(appErrors).toEqual([]);
  });
});
