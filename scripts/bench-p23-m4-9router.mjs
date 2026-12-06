#!/usr/bin/env node
/**
 * Prompt 23 M4 Live LLM Evaluation (`H11`) via local 9Router (`ComboMaut`).
 * Follows `MAKSUD-GERBANG.md` §4: 2-turn protocol (`pass@1`, `pass@2`, Wilson 95% CI,
 * token counts, byte size, and blind owner review sheet).
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const SUITE_DIR = path.join(REPO_ROOT, "docs", "architecture", "gerak", "qa", "maksud_suite");
const RIG_API_PATH = path.join(REPO_ROOT, ".aetheria", "reference", "RIG_API.md");
const MAKSUD_EVAL_EXE = path.join(REPO_ROOT, "target", "debug", "examples", "maksud_eval.exe");
const SCRATCH_DIR = path.join(REPO_ROOT, "scratch", "p23_m4_9router");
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

function wilson95(k, n) {
  if (n === 0) return [0, 0];
  const z = 1.96;
  const p = k / n;
  const denom = 1 + (z * z) / n;
  const center = (p + (z * z) / (2 * n)) / denom;
  const half = (z * Math.sqrt((p * (1 - p)) / n + (z * z) / (4 * n * n))) / denom;
  return [Math.max(0, center - half), Math.min(1, center + half)];
}

function seededShuffle(arr, seed) {
  let s = seed >>> 0;
  const out = [...arr];
  for (let i = out.length - 1; i > 0; i -= 1) {
    s = (Math.imul(1664525, s) + 1013904223) >>> 0;
    const j = s % (i + 1);
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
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
    body: JSON.stringify({
      model: MODEL,
      stream: false,
      temperature: 0.2,
      max_tokens: 2400,
      messages,
    }),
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

function evalCandidate(briefPath, briefJson, candidateRaw, tag) {
  let parsed;
  try {
    parsed = JSON.parse(extractJson(candidateRaw));
  } catch (e) {
    return { ok: false, errors: [`[PERIKSA] Invalid JSON: ${e.message}`], bytes: 0 };
  }
  const timeline = Array.isArray(parsed.timeline)
    ? parsed.timeline
    : Array.isArray(parsed)
      ? parsed
      : null;
  if (!timeline) {
    return { ok: false, errors: ["[PERIKSA] Output JSON must contain a `timeline` array"], bytes: 0 };
  }
  const fullScene = { ...(briefJson.scene || {}), timeline };
  const candPath = path.join(SCRATCH_DIR, `${tag}.candidate.json`);
  const serialized = JSON.stringify(fullScene, null, 2);
  fs.writeFileSync(candPath, serialized);
  const run = spawnSync(MAKSUD_EVAL_EXE, ["--eval", briefPath, candPath], {
    cwd: REPO_ROOT,
    encoding: "utf8",
  });
  const stdout = (run.stdout || "").trim();
  try {
    const lastLine = stdout.split(/\r?\n/).pop() || "{}";
    const res = JSON.parse(lastLine);
    return { ok: Boolean(res.ok), errors: res.errors || [], bytes: Buffer.byteLength(serialized, "utf8"), timeline };
  } catch {
    return { ok: false, errors: [`maksud_eval failed: ${stdout || run.stderr}`], bytes: Buffer.byteLength(serialized, "utf8") };
  }
}

async function main() {
  if (!fs.existsSync(MAKSUD_EVAL_EXE)) {
    throw new Error(`Missing ${MAKSUD_EVAL_EXE}. Run: cargo build -p aetheria-render --example maksud_eval`);
  }
  fs.mkdirSync(SCRATCH_DIR, { recursive: true });
  const rigApi = fs.readFileSync(RIG_API_PATH, "utf8");
  const limit = Number(process.env.M4_LIMIT || 40);
  const files = [
    ...Array.from({ length: 20 }, (_, i) => `dev-${String(i + 1).padStart(3, "0")}.json`),
    ...Array.from({ length: 20 }, (_, i) => `held-${String(i + 1).padStart(3, "0")}.json`),
  ];
  const ordered = seededShuffle(files, 20261204).slice(0, limit);

  let pass1 = 0;
  let pass2 = 0;
  let totalPromptTok = 0;
  let totalCompTok = 0;
  const results = [];

  for (const file of ordered) {
    const briefPath = path.join(SUITE_DIR, file);
    const brief = JSON.parse(fs.readFileSync(briefPath, "utf8"));
    const sysPrompt =
      `You are authoring Aetheria 3D RigFilmSpec timelines.\n` +
      `Use ONLY documented fields and recipes from RIG_API.md below. Output ONLY valid JSON { "timeline": [...] }.\n\n` +
      rigApi;
    const userPrompt =
      `Brief (${brief.id}, category=${brief.category}): ${brief.brief}\n` +
      `Scene actors & stage context:\n${JSON.stringify(brief.scene, null, 2)}\n\n` +
      `Return ONLY JSON { "timeline": [ ... ] }.`;

    const messages = [
      { role: "system", content: sysPrompt },
      { role: "user", content: userPrompt },
    ];
    const r1 = await call9Router(messages);
    totalPromptTok += r1.promptTokens;
    totalCompTok += r1.completionTokens;
    const ev1 = evalCandidate(briefPath, brief, r1.content, `${brief.id}.t1`);
    let finalOk = ev1.ok;
    let finalEval = ev1;
    let turns = 1;

    if (ev1.ok) {
      pass1 += 1;
      pass2 += 1;
    } else {
      turns = 2;
      messages.push({ role: "assistant", content: r1.content });
      messages.push({
        role: "user",
        content:
          `Your timeline failed validation/assertions:\n${JSON.stringify(ev1.errors)}\n` +
          `Fix the timeline so it satisfies the brief and RIG_API.md. Output ONLY JSON { "timeline": [...] }.`,
      });
      const r2 = await call9Router(messages);
      totalPromptTok += r2.promptTokens;
      totalCompTok += r2.completionTokens;
      finalEval = evalCandidate(briefPath, brief, r2.content, `${brief.id}.t2`);
      finalOk = finalEval.ok;
      if (finalOk) pass2 += 1;
    }

    console.log(`[M4] ${brief.id} (${brief.category}) turns=${turns} ok=${finalOk} err=${finalOk ? "-" : finalEval.errors[0]}`);
    results.push({
      id: brief.id,
      split: brief.split,
      category: brief.category,
      brief: brief.brief,
      passAt1: ev1.ok,
      passAt2: finalOk,
      turns,
      bytes: finalEval.bytes,
      errors: finalEval.errors,
    });
  }

  const n = results.length;
  const [lo1, hi1] = wilson95(pass1, n);
  const [lo2, hi2] = wilson95(pass2, n);
  const summary = {
    model: MODEL,
    n,
    pass1,
    pass1Rate: pass1 / n,
    pass1Wilson95: [Number(lo1.toFixed(3)), Number(hi1.toFixed(3))],
    pass2,
    pass2Rate: pass2 / n,
    pass2Wilson95: [Number(lo2.toFixed(3)), Number(hi2.toFixed(3))],
    totalPromptTokens: totalPromptTok,
    totalCompletionTokens: totalCompTok,
    results,
  };
  fs.writeFileSync(path.join(SCRATCH_DIR, "p23_m4_report.json"), JSON.stringify(summary, null, 2));

  // Generate 20-sample blind owner review sheet + separate key
  const blindSamples = seededShuffle(results, 99123).slice(0, Math.min(20, results.length));
  const sheetLines = ["# Prompt 23 M4 Blind Owner Review Sheet", ""];
  const key = [];
  blindSamples.forEach((s, idx) => {
    sheetLines.push(`## Sample ${idx + 1}`, `- Brief: ${s.brief}`, `- Candidate file: \`${s.id}.t${s.turns}.candidate.json\``, `- Owner verdict: [ ] Sesuai  [ ] Tidak sesuai`, "");
    key.push({ sample: idx + 1, id: s.id, passAt1: s.passAt1, passAt2: s.passAt2 });
  });
  fs.writeFileSync(path.join(SCRATCH_DIR, "p23_m4_blind_sheet.md"), sheetLines.join("\n"));
  fs.writeFileSync(path.join(SCRATCH_DIR, "p23_m4_blind_key.json"), JSON.stringify(key, null, 2));

  console.log(
    `[M4_SUMMARY] n=${n} pass@1=${pass1}/${n} (${(100 * pass1 / n).toFixed(1)}%, CI95=${JSON.stringify(summary.pass1Wilson95)}) pass@2=${pass2}/${n} (${(100 * pass2 / n).toFixed(1)}%, CI95=${JSON.stringify(summary.pass2Wilson95)}) tokens=${totalPromptTok}+${totalCompTok}`,
  );
}

main().catch((err) => {
  console.error("[M4_FAIL]", err);
  process.exit(1);
});
