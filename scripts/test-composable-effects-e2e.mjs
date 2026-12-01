#!/usr/bin/env node
/**
 * Repeatable live E2E test for Chickxel Blueprint Topic 6 (Pilar 5: Composable Effects + Prefix Cache):
 *   1. Starts live engine + Vite web server, verifies GET /api/health
 *   2. Loads real /script/aetheria-motion.js & /script/aetheria-stage.js in headless Chromium
 *   3. Renders a Canvas2D layer with MovePivot + HoldEnd + ClipToPrevious + Deferred effects,
 *      verifying rendered pixels move and pin past HoldEnd without clipping/errors
 *   4. Verifies EffectPrefixCache stale generation rejection & unlinked HoldEnd translation-only inheritance
 */
import assert from "node:assert/strict";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { chromium } from "playwright";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

async function main() {
  const stack = await startLiveStack({ startWeb: true });
  const browser = await chromium.launch({ headless: true });
  try {
    const healthRes = await fetch(`${stack.engineUrl}/api/health`, {
      headers: { Authorization: stack.authHeader },
    });
    assert.equal(healthRes.status, 200);
    const health = await healthRes.json();
    assert.equal(health.healthy, true);

    const page = await browser.newPage({ viewport: { width: 640, height: 360 } });
    const consoleErrors = [];
    page.on("pageerror", (e) => consoleErrors.push(e.message));
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await page.setContent(`
      <!doctype html>
      <html>
        <body style="margin:0;background:#101218;">
          <canvas id="stage" width="640" height="360"></canvas>
          <script src="${stack.webUrl}/script/aetheria-motion.js"></script>
          <script src="${stack.webUrl}/script/aetheria-stage.js"></script>
        </body>
      </html>
    `);

    const outcome = await page.evaluate(() => {
      const canvas = document.getElementById("stage");
      const ctx = canvas.getContext("2d");
      const fx = [
        { id: "move1", kind: "translate", t: [0, 1], delta: [140, -60], movePivot: true, holdEnd: true },
        { id: "glow1", kind: "glow", t: [0, 1], delta: [12, 12], clipToPrevious: true, deferred: true, holdEnd: true },
        { id: "tint1", kind: "tint", basePivot: [10, 10] },
      ];
      const stage = window.AetheriaStage.createStage({ width: 640, height: 360 });
      stage.addLayer({
        id: "hero_card",
        x: 160,
        y: 220,
        width: 60,
        height: 60,
        effects: fx,
        draw: (c) => {
          c.fillStyle = "#ef4444";
          c.fillRect(0, 0, 60, 60);
        },
      });

      ctx.clearRect(0, 0, 640, 360);
      const r0 = stage.render(ctx, 0.0);
      const pxStart = Array.from(ctx.getImageData(160, 220, 1, 1).data);

      ctx.clearRect(0, 0, 640, 360);
      const rHold = stage.render(ctx, 1.5);
      const pxMoved = Array.from(ctx.getImageData(300, 160, 1, 1).data);

      const unlinked = window.AM.composeEffects("u", [
        { id: "mv", kind: "translate", t: [0, 1], delta: [50, 0], movePivot: true, holdEnd: true, linkedContent: false },
      ], 1.5);

      const cache = window.AM.createEffectPrefixCache(1024);
      const g1 = cache.getGeneration();
      const firstPut = cache.put(g1, "p0", 256, { frame: 1 });
      cache.clear();
      const stalePut = cache.put(g1, "p0", 256, { frame: 2 });

      return {
        pxStart,
        pxMoved,
        deferredCount: rHold.deferredPasses.length,
        movesMax: rHold.worldMap.hero_card.effectMoves.max,
        unlinkedFactor: unlinked.steps[0].factor,
        unlinkedSum: unlinked.moves.sum,
        firstPut,
        stalePut,
        r0Count: r0.renderedLayers.length,
      };
    });

    assert.equal(outcome.r0Count, 1);
    assert.ok(outcome.pxStart[0] > 200, `Expected red card at initial pos: ${outcome.pxStart}`);
    assert.ok(outcome.pxMoved[0] > 200, `Expected red card shifted+held at t=1.5: ${outcome.pxMoved}`);
    assert.equal(outcome.deferredCount, 1);
    assert.deepEqual(outcome.movesMax, [152, 0]);
    assert.equal(outcome.unlinkedFactor, 0);
    assert.deepEqual(outcome.unlinkedSum, [50, 0]);
    assert.equal(outcome.firstPut, true);
    assert.equal(outcome.stalePut, false);
    assert.deepEqual(consoleErrors, []);

    console.log("[COMPOSABLE_EFFECTS_E2E_PASS]", JSON.stringify(outcome));
  } finally {
    await browser.close();
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[COMPOSABLE_EFFECTS_E2E_FAIL]", err);
  process.exit(1);
});
