#!/usr/bin/env node
/**
 * Prompt 24 Real Sheet M0 -> M2 -> M3 -> M4 Pipeline via local 9Router (`ComboMaut`).
 * Runs on `scratch/refs/street_girl-sheet.jpg` using `p24_sheet_eval.exe`.
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const EVAL_EXE = path.join(REPO_ROOT, "target", "debug", "examples", "p24_sheet_eval.exe");
const SHEET_IMG = path.join(REPO_ROOT, "scratch", "refs", "street_girl-sheet.jpg");
const INGEST_DIR = path.join(REPO_ROOT, "scratch", "street_girl_ingest");
const EVAL_DIR = path.join(REPO_ROOT, "scratch", "street_girl_eval");
const ROUTER_URL = process.env.NINEROUTER_URL || "http://127.0.0.1:20128/v1/chat/completions";
const MODEL = process.env.M4_LLM_MODEL || "ComboMaut";

function loadApiKey() {
  if (process.env.NINEROUTER_API_KEY) return process.env.NINEROUTER_API_KEY;
  for (const rel of [".config/opencode/opencode.json", ".aetheria/opencode.json"]) {
    try {
      const p = JSON.parse(fs.readFileSync(path.join(os.homedir(), rel), "utf8"));
      const k = p?.provider?.["9router"]?.options?.apiKey;
      if (typeof k === "string" && k.trim()) return k.trim();
    } catch {}
  }
  return "";
}

function extractJson(raw) {
  let s = String(raw || "").replace(/<think>[\s\S]*?<\/think>/gi, "").trim();
  const m = s.match(/```(?:json)?\s*([\s\S]*?)```/i);
  if (m) s = m[1].trim();
  const f = s.indexOf("{");
  const l = s.lastIndexOf("}");
  return f >= 0 && l > f ? s.slice(f, l + 1) : s;
}

async function call9Router(messages) {
  const apiKey = loadApiKey();
  const res = await fetch(ROUTER_URL, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      ...(apiKey ? { Authorization: `Bearer ${apiKey}` } : {}),
    },
    body: JSON.stringify({ model: MODEL, stream: false, temperature: 0.2, max_tokens: 6000, messages }),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`9Router HTTP ${res.status}: ${text.slice(0, 240)}`);
  const j = JSON.parse(text);
  return {
    content: j.choices?.[0]?.message?.content ?? "",
    promptTokens: j.usage?.prompt_tokens ?? 0,
    completionTokens: j.usage?.completion_tokens ?? 0,
  };
}

function runExe(args) {
  const r = spawnSync(EVAL_EXE, args, { cwd: REPO_ROOT, encoding: "utf8" });
  return { status: r.status, stdout: (r.stdout || "").trim(), stderr: (r.stderr || "").trim() };
}

async function main() {
  fs.mkdirSync(EVAL_DIR, { recursive: true });
  // 1. Update sidecar panel kinds/yaws (4 views: front, 3/4, side, back) and re-ingest
  const sidecarPath = path.join(INGEST_DIR, "sheet.json");
  const sidecar = JSON.parse(fs.readFileSync(sidecarPath, "utf8"));
  const meta = [
    { kind: "front", yawDeg: 0, authoritative: true },
    { kind: "34front", yawDeg: 45, authoritative: true },
    { kind: "side", yawDeg: 90, authoritative: true },
    { kind: "back", yawDeg: 180, authoritative: true },
  ];
  sidecar.panels.forEach((p, idx) => {
    if (meta[idx]) Object.assign(p, meta[idx]);
  });
  fs.writeFileSync(sidecarPath, JSON.stringify(sidecar, null, 2));
  const ingestRes = runExe(["ingest", SHEET_IMG, "street_girl", INGEST_DIR]);
  if (ingestRes.status !== 0) throw new Error(`ingest failed: ${ingestRes.stderr}`);
  const ingestJson = JSON.parse(ingestRes.stdout);
  console.log("[P24_INGEST]", JSON.stringify({ panels: ingestJson.panelCount, ceiling: ingestJson.consistencyCeiling }));

  // 2. Ask ComboMaut to author a stylized aetheria.character-blueprint/v1 JSON
  const rigApi = fs.readFileSync(path.join(REPO_ROOT, ".aetheria", "reference", "RIG_API.md"), "utf8");
  const bpSchemaHint = {
    schema: "aetheria.character-blueprint/v1",
    name: "street_girl",
    skeleton: {
      mode: "humanoid22",
      proportions: "anime",
      customChains: [
        { name: "hair_back_L", attach: "Head", offset: [-0.08, 0.05, -0.06], dir: [-0.2, -1.0, -0.3], segments: 2, length: 0.32, spring: "cloth", mirrorX: "hair_back_R" }
      ]
    },
    base: {
      unifiedAnime: true,
      morphs: { headRatio: 1.25, shoulderWidth: 0.92, limbSlimness: 0.95, cheekFullness: 0.35 }
    },
    parts: [
      {
        id: "cap_crown",
        geometry: { type: "revolve", points: [[0.0, 0.14], [0.11, 0.12], [0.13, 0.04], [0.0, 0.04]], radialSegments: 14 },
        attachBone: "Head",
        offset: [0.0, 0.08, 0.0],
        skin: { bones: ["Head"], autoWeight: "heat" },
        color: "#3c2a31"
      }
    ]
  };

  const messages = [
    {
      role: "system",
      content:
        `You are authoring a stylized 3D anime character blueprint in \`aetheria.character-blueprint/v1\` JSON format.\n` +
        `STRICT RULES:\n` +
        `- \`tubeLathe\` MUST ALWAYS include \`"chain": "<boneOrCustomChainName>"\` and \`"radii": [r0, r1, ...]\`.\n` +
        `- \`revolve\` uses \`"points": [[r, y], ...]\` and \`"radialSegments": 12\`.\n` +
        `- \`extrude\` uses \`"points": [[x, y], ...]\` and \`"depth": 0.04\`.\n` +
        `- \`skin\` uses \`"bones": ["BoneName"]\`, \`"autoWeight": "heat"\`.\n` +
        `- Keep parts <= 14 (compact, clean, no huge vertex arrays). Output ONLY valid JSON, no markdown or reasoning.\n\n` +
        `Minimal schema example:\n${JSON.stringify(bpSchemaHint, null, 2)}\n\n` +
        `Reference:\n${rigApi.slice(0, 6000)}`
    },
    {
      role: "user",
      content:
        `Create \`street_girl\` blueprint matching this 4-view chibi-anime turnaround sheet:\n` +
        `- Proportions: compact chibi/anime (~4.2 heads tall, large headRatio ~1.28, slim limbs)\n` +
        `- Black baseball cap with visor on Head (#3c2a31 / #231016)\n` +
        `- Blonde bob hair reaching shoulders (#efe0be / #b2aeaa)\n` +
        `- Puffy red bomber jacket covering torso & arms (#d73f4e, shadow #852d44)\n` +
        `- Black high-waist shorts & chunky black boots (#231016 / #3c2a31)\n` +
        `- Extracted OKLab palette from sheet:\n${JSON.stringify(ingestJson.palette, null, 2)}\n` +
        `Output ONLY valid \`aetheria.character-blueprint/v1\` JSON.`
    }
  ];

  let bestReport = null;
  for (let iter = 1; iter <= 4; iter += 1) {
    const r = await call9Router(messages);
    const bpPath = path.join(EVAL_DIR, `street_girl.iter${iter}.json`);
    const cleaned = extractJson(r.content);
    fs.writeFileSync(bpPath, cleaned);
    const ev = runExe(["eval", INGEST_DIR, bpPath, EVAL_DIR]);
    if (ev.status !== 0) {
      console.log(`[P24_ITER_${iter}] EVAL_ERR: ${ev.stderr.slice(0, 300)}`);
      messages.push({ role: "assistant", content: r.content });
      messages.push({
        role: "user",
        content: `Blueprint compile/eval failed with:\n${ev.stderr.slice(0, 600)}\nFix the JSON and output ONLY valid JSON.`
      });
      continue;
    }
    const parsed = JSON.parse(ev.stdout);
    bestReport = { iter, bpPath, ...parsed, promptTokens: r.promptTokens, completionTokens: r.completionTokens };
    console.log(
      `[P24_ITER_${iter}] verts=${parsed.vertexCount} parts=${parsed.partCount} bytes=${parsed.blueprintBytes} meanIoU=${parsed.report?.meanIou?.toFixed?.(3)} minIoU=${parsed.report?.minIou?.toFixed?.(3)} deformPass=${parsed.deformPass} maxStretch=${parsed.maxEdgeStretch?.toFixed?.(3)}`
    );
    if ((parsed.report?.meanIou ?? 0) >= 0.80 && parsed.deformPass) break;
    messages.push({ role: "assistant", content: r.content });
    messages.push({
      role: "user",
      content: `Multi-view silhouette comparison & deform QA report:\n${JSON.stringify({ report: parsed.report, deformPass: parsed.deformPass, maxEdgeStretch: parsed.maxEdgeStretch })}\nRefine morphs/part proportions (especially headRatio, jacket volume, cap visor, bob hair) to improve silhouette IoU while keeping deformPass=true. Output ONLY valid JSON.`
    });
  }

  fs.writeFileSync(path.join(EVAL_DIR, "p24_street_girl_summary.json"), JSON.stringify({ ingest: ingestJson, bestReport }, null, 2));
  console.log("[P24_DONE]", JSON.stringify({ ok: Boolean(bestReport), blindSheet: path.join(EVAL_DIR, "blind_sheet.png") }));
}

main().catch((err) => {
  console.error("[P24_FAIL]", err);
  process.exit(1);
});
