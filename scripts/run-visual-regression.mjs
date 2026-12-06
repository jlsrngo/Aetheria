#!/usr/bin/env node
/**
 * Stage 5 / Area 8 — Unified Visual Quality Regression Runner (11 Permanent Benchmark Scenes).
 *
 * Covers:
 *  - Core motion runtime tests (`aetheria-motion`)
 *  - Rust GPU / Rig / Kinematics / Shader / Effects / Cross-domain regression (`m6_visual_regression`, scenes 01..05, 09..11)
 *  - Headless Chromium DOM / 2D / SVG / Text / Shape / Effects / Multi-domain visual regression
 *    compiled via live `aetheria-engine` (`/api/studio/universal-motion/compile`, scenes 06..11)
 *  - Per-commit Markdown + JSON report written to `scratch/visual-regression-report.{md,json}`.
 *
 * Usage:
 *   node scripts/run-visual-regression.mjs [--update-baselines]
 */

import { execSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import { resolveEngineBinary, startLiveStack } from "../e2e/live-stack.mjs";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..");
const SUITE_DIR = path.join(REPO_ROOT, "benchmarks", "universal-motion-suite");
const SCENES_DIR = path.join(SUITE_DIR, "scenes");
const WEB_BASELINE_DIR = path.join(SUITE_DIR, "baselines", "web");
const SCRATCH_DIR = path.join(REPO_ROOT, "scratch");

const updateBaselines =
  process.argv.includes("--update-baselines") ||
  process.env.AETHERIA_UPDATE_BASELINES === "1";

function runCmd(cmd, args, extraEnv = {}) {
  const actualCmd =
    process.platform === "win32" && cmd === "npm" ? "npm.cmd" : cmd;
  const r = spawnSync(actualCmd, args, {
    cwd: REPO_ROOT,
    stdio: "inherit",
    shell: false,
    env: { ...process.env, ...extraEnv },
  });
  if (r.status !== 0) {
    process.exit(r.status ?? 1);
  }
}

function paethPredictor(a, b, c) {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  if (pb <= pc) return b;
  return c;
}

/** Pure-Node 8-bit PNG -> RGBA8 decoder for headless Chromium screenshot diffing. */
function decodePngRgba(buf) {
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  if (buf.subarray(0, 8).compare(sig) !== 0) {
    throw new Error("Invalid PNG signature");
  }
  let offset = 8;
  let width = 0;
  let height = 0;
  let colorType = 6;
  const idats = [];

  while (offset < buf.length) {
    const len = buf.readUInt32BE(offset);
    const type = buf.subarray(offset + 4, offset + 8).toString("ascii");
    const data = buf.subarray(offset + 8, offset + 8 + len);
    offset += 12 + len;
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      const bitDepth = data[8];
      colorType = data[9];
      if (bitDepth !== 8 || (colorType !== 6 && colorType !== 2)) {
        throw new Error(`Unsupported PNG format bitDepth=${bitDepth} colorType=${colorType}`);
      }
    } else if (type === "IDAT") {
      idats.push(data);
    } else if (type === "IEND") {
      break;
    }
  }

  const raw = zlib.inflateSync(Buffer.concat(idats));
  const bpp = colorType === 6 ? 4 : 3;
  const stride = width * bpp;
  const recon = new Uint8Array(height * stride);
  let pos = 0;

  for (let y = 0; y < height; y++) {
    const filter = raw[pos++];
    const rowOff = y * stride;
    for (let x = 0; x < stride; x++) {
      const xVal = raw[pos++];
      const a = x >= bpp ? recon[rowOff + x - bpp] : 0;
      const b = y > 0 ? recon[rowOff - stride + x] : 0;
      const c = y > 0 && x >= bpp ? recon[rowOff - stride + x - bpp] : 0;
      let val = xVal;
      if (filter === 1) val = (xVal + a) & 0xff;
      else if (filter === 2) val = (xVal + b) & 0xff;
      else if (filter === 3) val = (xVal + ((a + b) >> 1)) & 0xff;
      else if (filter === 4) val = (xVal + paethPredictor(a, b, c)) & 0xff;
      recon[rowOff + x] = val;
    }
  }

  if (bpp === 4) {
    return { width, height, rgba: recon };
  }
  const rgba = new Uint8Array(width * height * 4);
  for (let i = 0, j = 0; i < recon.length; i += 3, j += 4) {
    rgba[j] = recon[i];
    rgba[j + 1] = recon[i + 1];
    rgba[j + 2] = recon[i + 2];
    rgba[j + 3] = 255;
  }
  return { width, height, rgba };
}

function compareRgba(a, b, ignoreDelta) {
  if (a.length !== b.length || a.length === 0) return { maeRatio: 1, changedRatio: 1 };
  let absSum = 0;
  let changed = 0;
  const pxCount = a.length / 4;
  for (let i = 0; i < a.length; i += 4) {
    let maxCh = 0;
    for (let c = 0; c < 4; c++) {
      const d = Math.abs(a[i + c] - b[i + c]);
      absSum += d;
      if (d > maxCh) maxCh = d;
    }
    if (maxCh > ignoreDelta) changed++;
  }
  return {
    maeRatio: absSum / (a.length * 255),
    changedRatio: changed / Math.max(1, pxCount),
  };
}

function startCompiledProjectStaticServer(getCurrentDir) {
  const runtimeDir = path.join(REPO_ROOT, "apps", "public", "script");
  const server = http.createServer((req, res) => {
    const reqPath = (req.url || "/").split("?")[0];
    let filePath = null;
    if (reqPath.startsWith("/script/")) {
      const name = path.basename(reqPath);
      const projScript = path.join(getCurrentDir(), "script", name);
      const pubScript = path.join(runtimeDir, name);
      filePath = fs.existsSync(projScript) ? projScript : pubScript;
    } else {
      const clean = reqPath === "/" ? "index.html" : reqPath.replace(/^\/+/, "");
      filePath = path.join(getCurrentDir(), clean);
    }
    if (!filePath || !fs.existsSync(filePath)) {
      res.writeHead(404);
      res.end("Not found");
      return;
    }
    const ext = path.extname(filePath).toLowerCase();
    const mime =
      ext === ".html"
        ? "text/html; charset=utf-8"
        : ext === ".js"
          ? "application/javascript; charset=utf-8"
          : ext === ".json"
            ? "application/json"
            : "application/octet-stream";
    let body = fs.readFileSync(filePath);
    if (ext === ".html") {
      const str = body.toString("utf8");
      if (!str.includes("/script/aetheria-motion.js")) {
        body = Buffer.from(
          str.replace(
            `<script src="script/scene1.js">`,
            `<script src="/script/aetheria-motion.js"></script>\n<script src="script/scene1.js">`,
          ),
          "utf8",
        );
      }
    }
    res.writeHead(200, { "Content-Type": mime });
    res.end(body);
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({
        server,
        url: `http://127.0.0.1:${typeof addr === "object" && addr ? addr.port : 0}`,
      });
    });
  });
}

async function runWebVisualRegression(tolerance) {
  try {
    resolveEngineBinary(REPO_ROOT);
  } catch {
    console.log("[visual-regression] Engine binary not found; building dev aetheria-engine...");
    runCmd("npm", ["run", "build:engine"]);
  }

  const stack = await startLiveStack({ startWeb: false });
  const browser = await chromium.launch({ headless: true });
  let currentProjectDir = stack.workspaceDir;
  const { server: staticSrv, url: staticUrl } = await startCompiledProjectStaticServer(
    () => currentProjectDir,
  );
  const webScenes = [
    "06_motion_graphics_2d",
    "07_svg_animation",
    "08_html_animation",
    "09_effects",
    "10_multi_domain",
    "11_complex_composition",
  ];
  const results = [];

  try {
    const context = await browser.newContext({ viewport: { width: 320, height: 320 } });
    const page = await context.newPage();

    // Negative path check on universal-motion/validate (invalid doc rejects cleanly without crashing engine)
    const badRes = await fetch(`${stack.engineUrl}/api/studio/universal-motion/validate`, {
      method: "POST",
      headers: {
        Authorization: stack.authHeader,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ doc: { schema: "bad", duration: -1 } }),
    });
    if (badRes.ok) {
      throw new Error("Expected invalid universal-motion doc to be rejected cleanly");
    }

    fs.mkdirSync(WEB_BASELINE_DIR, { recursive: true });
    const times = [0.2, 0.6, 1.0, 1.4, 1.8];

    for (const sceneId of webScenes) {
      const docPath = path.join(SCENES_DIR, `${sceneId}.json`);
      const doc = JSON.parse(fs.readFileSync(docPath, "utf8"));

      const compileRes = await fetch(`${stack.engineUrl}/api/studio/universal-motion/compile`, {
        method: "POST",
        headers: {
          Authorization: stack.authHeader,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          workspaceDir: stack.workspaceDir,
          project: `vis_${sceneId}`,
          doc,
          width: 320,
          height: 320,
        }),
      });
      if (!compileRes.ok) {
        const errTxt = await compileRes.text();
        throw new Error(`Compile failed for ${sceneId}: ${compileRes.status} ${errTxt}`);
      }
      const compileJson = await compileRes.json();
      const projDir = compileJson.compiled?.projectDir ?? compileJson.projectDir;
      if (!projDir || !fs.existsSync(projDir)) {
        throw new Error(`Invalid compiled projectDir for ${sceneId}: ${JSON.stringify(compileJson)}`);
      }
      currentProjectDir = projDir;

      await page.goto(`${staticUrl}/index.html`, { waitUntil: "domcontentloaded" });
      await page.waitForFunction(() => typeof window.renderAt === "function");

      const decodedFrames = [];
      const tStart = performance.now();
      for (const t of times) {
        await page.evaluate((sec) => window.renderAt(sec), t);
        const pngBuf = await page.screenshot({ type: "png" });
        decodedFrames.push({ t, pngBuf, decoded: decodePngRgba(pngBuf) });
      }
      const msPerFrame = (performance.now() - tStart) / times.length;
      if (msPerFrame > tolerance.performance.maxWebRenderMsPerFrame) {
        throw new Error(
          `Web scene ${sceneId} render ${msPerFrame.toFixed(1)} ms/frame exceeded budget ${tolerance.performance.maxWebRenderMsPerFrame}`,
        );
      }

      let maxStepL1 = 0;
      let anyMotion = false;
      for (let i = 1; i < decodedFrames.length; i++) {
        const diff = compareRgba(decodedFrames[i - 1].decoded.rgba, decodedFrames[i].decoded.rgba, 0);
        if (diff.maeRatio > maxStepL1) maxStepL1 = diff.maeRatio;
        if (diff.changedRatio > 0.0005) anyMotion = true;
      }
      if (!anyMotion) {
        throw new Error(`Web scene ${sceneId} showed zero visual pixel motion across timestamps`);
      }
      if (maxStepL1 > tolerance.smoothness.maxFrameToFrameL1Ratio) {
        throw new Error(
          `Web scene ${sceneId} frame jump ${maxStepL1.toFixed(4)} > tolerance ${tolerance.smoothness.maxFrameToFrameL1Ratio}`,
        );
      }

      // Determinism at t = 1.0 (index 2)
      const midIdx = 2;
      await page.evaluate((sec) => window.renderAt(sec), times[midIdx]);
      const repeatPng = await page.screenshot({ type: "png" });
      const deterministic = Buffer.compare(repeatPng, decodedFrames[midIdx].pngBuf) === 0;
      if (!deterministic) {
        throw new Error(`Web scene ${sceneId} Chromium screenshot is non-deterministic at t=${times[midIdx]}`);
      }

      const baselinePath = path.join(WEB_BASELINE_DIR, `${sceneId}.png`);
      let maeRatio = 0;
      let changedRatio = 0;
      if (updateBaselines) {
        fs.writeFileSync(baselinePath, decodedFrames[midIdx].pngBuf);
      } else {
        if (!fs.existsSync(baselinePath)) {
          throw new Error(
            `Missing web baseline ${baselinePath}. Run with AETHERIA_UPDATE_BASELINES=1 to create baselines.`,
          );
        }
        const ref = decodePngRgba(fs.readFileSync(baselinePath));
        const cmp = compareRgba(
          decodedFrames[midIdx].decoded.rgba,
          ref.rgba,
          tolerance.pixelDiff.perChannelDeltaIgnore,
        );
        maeRatio = cmp.maeRatio;
        changedRatio = cmp.changedRatio;
        if (maeRatio > tolerance.pixelDiff.maxMeanAbsErrorRatio) {
          throw new Error(
            `Web scene ${sceneId} MAE ${maeRatio.toFixed(5)} > tolerance ${tolerance.pixelDiff.maxMeanAbsErrorRatio}`,
          );
        }
        if (changedRatio > tolerance.pixelDiff.maxChangedPixelRatio) {
          throw new Error(
            `Web scene ${sceneId} changed ratio ${changedRatio.toFixed(4)} > tolerance ${tolerance.pixelDiff.maxChangedPixelRatio}`,
          );
        }
      }

      results.push({
        scene: sceneId,
        engine: "chromium-web+universal_interpreter",
        status: "pass",
        renderMsPerFrame: Number(msPerFrame.toFixed(2)),
        frameToFrameL1: Number(maxStepL1.toFixed(5)),
        baselineMaeRatio: Number(maeRatio.toFixed(5)),
        baselineChangedRatio: Number(changedRatio.toFixed(5)),
        deterministic,
      });
    }
  } finally {
    staticSrv.closeAllConnections?.();
    await new Promise((r) => staticSrv.close(() => r()));
    await browser.close();
    await stack.stop();
  }

  return results;
}

function writePerCommitReport(tolerance, rustMetrics, webResults) {
  fs.mkdirSync(SCRATCH_DIR, { recursive: true });
  let commit = "unknown";
  let branch = "unknown";
  try {
    commit = execSync("git rev-parse --short HEAD", { cwd: REPO_ROOT, encoding: "utf8" }).trim();
    branch = execSync("git rev-parse --abbrev-ref HEAD", { cwd: REPO_ROOT, encoding: "utf8" }).trim();
  } catch {}

  const report = {
    schema: "aetheria.visual-regression-report/v1",
    commit,
    branch,
    updateBaselines,
    timestampIso: new Date().toISOString(),
    tolerance: tolerance.pixelDiff,
    rustScenes: rustMetrics.scenes || [],
    webScenes: webResults,
  };

  fs.writeFileSync(
    path.join(SCRATCH_DIR, "visual-regression-report.json"),
    JSON.stringify(report, null, 2),
  );

  const lines = [
    `# Visual Quality Regression Report (${commit} @ ${branch})`,
    "",
    `- Generated: \`${report.timestampIso}\``,
    `- Mode: \`${updateBaselines ? "update-baselines" : "verify-against-baselines"}\``,
    `- Pixel tolerance: MAE <= \`${tolerance.pixelDiff.maxMeanAbsErrorRatio}\`, Changed <= \`${tolerance.pixelDiff.maxChangedPixelRatio}\`, Silhouette IoU >= \`${tolerance.silhouette.minIou}\``,
    "",
    "## Rust / wgpu / Kinematics Benchmarks",
    "",
    "| Scene | Engine | Status | ms/frame | Step L1 | Baseline MAE | IoU | Deterministic |",
    "|---|---|---|---|---|---|---|---|",
  ];
  for (const s of report.rustScenes) {
    lines.push(
      `| \`${s.scene}\` | \`${s.engine}\` | ${s.status} | ${Number(s.renderMsPerFrame).toFixed(1)} | ${Number(s.frameToFrameL1).toFixed(4)} | ${Number(s.baselineMaeRatio).toFixed(5)} | ${Number(s.silhouetteIou).toFixed(4)} | ${s.deterministic} |`,
    );
  }
  lines.push(
    "",
    "## Chromium / DOM / SVG / Effects Benchmarks",
    "",
    "| Scene | Engine | Status | ms/frame | Step L1 | Baseline MAE | Changed | Deterministic |",
    "|---|---|---|---|---|---|---|---|",
  );
  for (const s of report.webScenes) {
    lines.push(
      `| \`${s.scene}\` | \`${s.engine}\` | ${s.status} | ${Number(s.renderMsPerFrame).toFixed(1)} | ${Number(s.frameToFrameL1).toFixed(4)} | ${Number(s.baselineMaeRatio).toFixed(5)} | ${Number(s.baselineChangedRatio).toFixed(4)} | ${s.deterministic} |`,
    );
  }
  fs.writeFileSync(path.join(SCRATCH_DIR, "visual-regression-report.md"), lines.join("\n"));
  return report;
}

async function main() {
  const tolerance = JSON.parse(
    fs.readFileSync(path.join(SUITE_DIR, "tolerance.json"), "utf8"),
  );
  const envPatch = updateBaselines ? { AETHERIA_UPDATE_BASELINES: "1" } : {};

  if (process.env.AETHERIA_VISUAL_SKIP_MOTION === "1") {
    console.log("[visual-regression] 1/3 Skipping aetheria-motion (already covered by workspace test)...");
  } else {
    console.log("[visual-regression] 1/3 Running aetheria-motion core determinism & cross-domain tests...");
    runCmd("cargo", ["test", "-p", "aetheria-motion"], envPatch);
  }

  console.log("[visual-regression] 2/3 Running Rust m6_visual_regression suite (scenes 01..05, 09..11)...");
  runCmd("cargo", ["test", "-p", "aetheria-render", "--test", "m6_visual_regression", "--", "--nocapture"], envPatch);

  console.log("[visual-regression] 3/3 Running headless Chromium DOM/2D/SVG/Effects regression (scenes 06..11)...");
  const webResults = await runWebVisualRegression(tolerance);

  const rustMetricsPath = path.join(SCRATCH_DIR, "rust-visual-metrics.json");
  const rustMetrics = fs.existsSync(rustMetricsPath)
    ? JSON.parse(fs.readFileSync(rustMetricsPath, "utf8"))
    : { scenes: [] };
  const report = writePerCommitReport(tolerance, rustMetrics, webResults);

  console.log(
    JSON.stringify({
      ok: true,
      suite: "universal_motion_visual_regression",
      commit: report.commit,
      rustBenchmarks: report.rustScenes.length,
      webBenchmarks: report.webScenes.length,
      updateBaselines,
      reportPath: "scratch/visual-regression-report.md",
    }),
  );
}

main().catch((err) => {
  console.error("[visual-regression] FAILED:", err);
  process.exit(1);
});
