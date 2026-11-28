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

test.describe("Rig Mannequin Popup (Motion Dots + Custom Pointer + Save for LLM)", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("opens Mannequin popup, renders interactive motion dots, drags HandR IK dot, adds custom pointer, saves LLM-readable rig-film.json, and renders across all 3 themes", async ({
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

    const mannequinBtn = page.getByRole("button", { name: "Buka Popup Mannequin Rig" });
    await expect(mannequinBtn).toBeVisible({ timeout: 20_000 });
    await mannequinBtn.click();

    const modal = page.getByTestId("rig-mannequin-modal");
    await expect(modal).toBeVisible({ timeout: 15_000 });

    // Wait for live GPU mannequin image & interactive HandR motion dot
    const img = page.getByAltText("Mannequin Rig Preview");
    await expect(img).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(async () => img.evaluate((el: HTMLImageElement) => el.naturalWidth), { timeout: 15_000 })
      .toBeGreaterThan(200);

    const handRDot = page.getByTestId("rig-dot-HandR");
    await expect(handRDot).toBeVisible({ timeout: 15_000 });

    // Drag HandR dot upward to raise the mannequin's right hand via 2-Bone IK
    const box = await handRDot.boundingBox();
    expect(box).not.toBeNull();
    if (box) {
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx + 28, cy - 85, { steps: 6 });
      await page.mouse.up();
    }

    // Add a custom pointer ("topi") bound to Head
    await page.getByLabel("Nama Pointer Baru").fill("topi");
    await page.getByRole("button", { name: "Tambah Pointer" }).click();
    await expect(page.getByTestId("rig-dot-topi")).toBeVisible({ timeout: 15_000 });

    // Save to workspace rig-film.json so the LLM can read & attach artwork
    await page.getByRole("button", { name: "Simpan Rig Mannequin ke Workspace" }).click();
    await expect(page.getByTestId("mannequin-status-msg")).toContainText("rig-film.json", {
      timeout: 15_000,
    });

    // Verify rig-film.json exists on disk in isolated workspace with pointer + manual pose!
    const savedPath = path.join(stack.workspaceDir, "rig-film.json");
    expect(fs.existsSync(savedPath)).toBe(true);
    const savedJson = JSON.parse(fs.readFileSync(savedPath, "utf8")) as {
      actors: Array<{ pointers?: Array<{ id: string }>; manual_poses?: Array<{ hand_r?: number[] }> }>;
    };
    expect(savedJson.actors[0].pointers?.some((p) => p.id === "topi")).toBe(true);
    expect((savedJson.actors[0].manual_poses?.length ?? 0) >= 1).toBe(true);

    // Inspect all 3 themes
    const shotDir = process.env.AETHERIA_MANNEQUIN_SHOTS_DIR;
    if (shotDir) fs.mkdirSync(shotDir, { recursive: true });
    for (const theme of ["dark", "light", "neobrutalism"] as const) {
      await applyTheme(page, theme);
      await page.waitForTimeout(120);
      if (shotDir) {
        await page.screenshot({ path: path.join(shotDir, `mannequin_popup_${theme}.png`) });
      }
    }

    expect(appErrors).toEqual([]);
  });
});
