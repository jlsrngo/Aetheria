import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { startLiveStack, type LiveStack } from "./live-stack.mjs";

function writeSampleStudioFilm(dir: string) {
  fs.mkdirSync(path.join(dir, "script"), { recursive: true });
  fs.writeFileSync(
    path.join(dir, "script", "scene1.js"),
    `(function(){ AM.registerScene("scene1", { render: function(ctx) { ctx.fillStyle = "#1e293b"; ctx.fillRect(0,0,1080,1920); ctx.fillStyle = "#f97316"; ctx.fillRect(240,700,600,320); } }); })();\n`,
  );
  fs.writeFileSync(
    path.join(dir, "index.html"),
    `<!DOCTYPE html>
<html>
<head><meta charset="utf-8"><title>Markup Test Film</title></head>
<body>
<canvas id="stage" width="1080" height="1920"></canvas>
<script src="/script/aetheria-motion.js"></script>
<script src="/script/scene1.js"></script>
<script>
window.__filmMeta = { title: "Markup Test Film", width: 1080, height: 1920, fps: 30, duration: 5, scenes: [{ id: "scene1", duration: 5 }] };
window.renderAt = function(t) {
  var c = document.getElementById("stage");
  var ctx = c.getContext("2d");
  ctx.fillStyle = "#1e293b";
  ctx.fillRect(0, 0, 1080, 1920);
  ctx.fillStyle = "#f97316";
  ctx.fillRect(240, 700 + Math.sin(t) * 60, 600, 320);
};
window.renderAt(0);
window.__ready = true;
</script>
</body>
</html>`,
  );
}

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

interface RecordedLlmReq {
  messages: Array<{ role?: string; content?: unknown }>;
}

async function startMockVisionLlm() {
  const requests: RecordedLlmReq[] = [];
  const server = http.createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      if (req.url?.endsWith("/models")) {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ data: [{ id: "e2e-vision", object: "model" }] }));
        return;
      }
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString("utf8")) as RecordedLlmReq;
        requests.push(parsed);
      } catch {}
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          choices: [{ finish_reason: "stop", message: { role: "assistant", content: "Siap, markup diterima." } }],
        }),
      );
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const addr = server.address();
  if (!addr || typeof addr === "string") throw new Error("Mock vision LLM listen failed");
  return {
    url: `http://127.0.0.1:${addr.port}/v1`,
    requests,
    close: async () => {
      server.closeAllConnections?.();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
}

test.describe("Studio Preview Visual Markup Loop E2E (Real Engine + Browser)", () => {
  let stack: LiveStack;
  let mockLlm: Awaited<ReturnType<typeof startMockVisionLlm>>;

  test.beforeEach(async () => {
    mockLlm = await startMockVisionLlm();
    stack = await startLiveStack({
      aetheriaConfig: {
        provider: {
          "e2e-mock": {
            name: "E2E Mock Provider",
            type: "openai",
            options: { baseURL: mockLlm.url, apiKey: "e2e-key" },
            models: {
              "e2e-vision": { name: "E2E Vision Model", modalities: { input: ["text", "image"] } },
            },
          },
        },
      },
    });
  });

  test.afterEach(async () => {
    await stack?.stop();
    await mockLlm?.close();
  });

  test("pauses player, draws red stroke & numbered pins, sends 2 PNGs + coordinates to real Rust session/prompt across themes", async ({
    page,
  }) => {
    writeSampleStudioFilm(stack.workspaceDir);
    await page.setViewportSize({ width: 1440, height: 900 });

    const pageErrors: string[] = [];
    page.on("pageerror", (e) => pageErrors.push(e.message));
    page.on("console", (msg) => {
      if (msg.type() === "error" && !msg.text().includes("fonts.googleapis.com")) {
        pageErrors.push(`console.error: ${msg.text()}`);
      }
    });

    await page.addInitScript(
      ({ workspaceDir }: { workspaceDir: string }) => {
        if (window !== window.top) return;
        localStorage.setItem("aetheria_active_folder", workspaceDir);
        localStorage.setItem("aetheria_theme", "dark");
        localStorage.setItem("aetheria_active_provider", "e2e-mock");
        localStorage.setItem("aetheria_active_model", "e2e-vision");
        localStorage.setItem("aetheria_provider_model_e2e-mock", "e2e-vision");
        localStorage.setItem("aetheria_provider_models_e2e-mock", "e2e-vision");
      },
      { workspaceDir: stack.workspaceDir },
    );

    await page.goto(`${stack.webUrl}/?folder=${encodeURIComponent(stack.workspaceDir)}`, {
      waitUntil: "domcontentloaded",
    });

    // Wait for sandboxed HTML stage iframe & canvas to render
    await expect(
      page.frameLocator('iframe[sandbox="allow-scripts"]').locator("canvas#stage"),
    ).toBeVisible({ timeout: 20_000 });

    const playToggle = page.getByTestId("timeline-play-toggle");
    await expect(playToggle).toBeVisible({ timeout: 10_000 });
    await playToggle.click();
    await expect(playToggle).toHaveAttribute("data-state", "playing");

    // Clicking Markup must auto-pause player and show markup overlay across all 3 themes
    await page.getByTestId("studio-markup-toggle").click();
    await expect(playToggle).toHaveAttribute("data-state", "paused");
    await page.getByTestId("studio-markup-surface").waitFor({ state: "visible" });
    await page.getByTestId("markup-sketch-toggle").click();
    const sketchRatio = page.getByTestId("markup-sketch-ratio");
    await expect(sketchRatio).toBeVisible();
    await expect(sketchRatio.locator("option")).toHaveCount(5);
    await sketchRatio.selectOption("1:1");
    await expect(sketchRatio).toHaveValue("1:1");
    await page.getByTestId("markup-sketch-toggle").click();

    for (const theme of ["dark", "light", "neobrutalism"] as const) {
      await applyTheme(page, theme);
      await expect(page.getByTestId("studio-markup-toolbar")).toBeVisible();
    }
    await applyTheme(page, "dark");

    // Draw a red freehand stroke on the stage surface
    const surface = page.getByTestId("studio-markup-surface");
    const box = await surface.boundingBox();
    expect(box).not.toBeNull();
    if (!box) throw new Error("Missing surface box");
    await page.mouse.move(box.x + box.width * 0.25, box.y + box.height * 0.35);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.65, box.y + box.height * 0.45, { steps: 6 });
    await page.mouse.up();

    // Place 2 comment pins with notes
    await page.getByTestId("markup-tool-pin").click();
    await page.mouse.click(box.x + box.width * 0.42, box.y + box.height * 0.68);
    await page.getByTestId("studio-markup-pin-note").fill("Geser judul ke atas");
    await page.getByTestId("studio-markup-pin-note").press("Enter");

    await page.mouse.click(box.x + box.width * 0.78, box.y + box.height * 0.22);
    await page.getByTestId("studio-markup-pin-note").fill("Kurangi glow di pojok kanan");
    await page.getByTestId("studio-markup-pin-note").press("Enter");

    await expect(page.getByTestId("studio-markup-pin-1")).toBeVisible();
    await expect(page.getByTestId("studio-markup-pin-2")).toBeVisible();

    // Send dual PNGs + markdown to agent through live chat -> Rust session/prompt -> Vision LLM
    await page.getByTestId("markup-send-to-agent").click();
    await expect(page.getByTestId("studio-markup-surface")).toBeHidden({ timeout: 8000 });

    await expect.poll(() => mockLlm.requests.length, { timeout: 15_000 }).toBeGreaterThan(0);

    const lastMessages = mockLlm.requests[0].messages;
    const userMsg = [...lastMessages].reverse().find((m) => m.role === "user");
    expect(userMsg).toBeTruthy();
    const content = Array.isArray(userMsg?.content) ? userMsg.content : [];
    const textJoined = content
      .filter((p: { type?: string }) => p.type === "text")
      .map((p: { text?: string }) => p.text || "")
      .join("\n");
    const imageParts = content.filter((p: { type?: string }) => p.type === "image_url");

    expect(imageParts.length).toBe(2);
    for (const imgPart of imageParts) {
      const url = (imgPart as { image_url?: { url?: string } }).image_url?.url || "";
      expect(url.startsWith("data:image/png;base64,")).toBe(true);
    }
    expect(textJoined).toContain("[Studio Visual Markup");
    expect(textJoined).toContain("#1 (42%, 68%");
    expect(textJoined).toContain("Geser judul ke atas");
    expect(textJoined).toContain("#2 (78%, 22%");
    expect(textJoined).toContain("Kurangi glow di pojok kanan");
    expect(pageErrors).toEqual([]);
  });

  test("shows friendly error banner without crashing when sending markup on an empty stage", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const pageErrors: string[] = [];
    page.on("pageerror", (e) => pageErrors.push(e.message));

    await page.goto(stack.webUrl, { waitUntil: "domcontentloaded" });
    await page.getByTestId("studio-markup-toggle").waitFor({ state: "visible", timeout: 15_000 });
    await page.getByTestId("studio-markup-toggle").click();
    await page.getByTestId("studio-markup-surface").waitFor({ state: "visible" });
    await page.getByTestId("markup-send-to-agent").click();

    await expect(page.getByTestId("studio-markup-error")).toBeVisible({ timeout: 5000 });
    expect(pageErrors).toEqual([]);
  });
});
