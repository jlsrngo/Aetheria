#!/usr/bin/env node
/**
 * Prompt 22 M3-LLM (Gerbang K7) Live Benchmark via Local 9Router CLI (`ComboMaut`, $0 cost)
 * against the live debug `aetheria-engine` `/api/studio/rig/qa` endpoint.
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const SCRATCH_DIR = path.join(REPO_ROOT, "scratch", "k7_channel_bench");
const MODEL = process.env.M3_LLM_MODEL || "ComboMaut";
const ROUTER_URL = process.env.NINEROUTER_URL || "http://127.0.0.1:20128/v1/chat/completions";
const MAX_ROUNDS = 4;

const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

function loadRouterApiKey() {
  if (process.env.NINEROUTER_API_KEY) return process.env.NINEROUTER_API_KEY;
  for (const rel of [".config/opencode/opencode.json", ".aetheria/opencode.json"]) {
    try {
      const parsed = JSON.parse(fs.readFileSync(path.join(os.homedir(), rel), "utf8"));
      const k = parsed?.provider?.["9router"]?.options?.apiKey;
      if (typeof k === "string" && k.trim()) return k.trim();
    } catch {}
  }
  return "";
}

function stripJson(raw) {
  let s = String(raw || "").replace(/<think>[\s\S]*?<\/think>/gi, "").trim();
  const m = s.match(/```(?:json)?\s*([\s\S]*?)```/i);
  if (m) s = m[1].trim();
  const f = s.indexOf("{");
  const l = s.lastIndexOf("}");
  return f >= 0 && l > f ? s.slice(f, l + 1) : s;
}

async function callLlm(messages) {
  const apiKey = loadRouterApiKey();
  const res = await fetch(ROUTER_URL, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...(apiKey ? { Authorization: `Bearer ${apiKey}` } : {}) },
    body: JSON.stringify({ model: MODEL, stream: false, temperature: 0.2, max_tokens: 2000, messages }),
  });
  const body = await res.text();
  if (!res.ok) throw new Error(`9Router HTTP ${res.status}: ${body.slice(0, 200)}`);
  const j = JSON.parse(body);
  return {
    content: j.choices?.[0]?.message?.content ?? "",
    model: j.model || MODEL,
    promptTokens: j.usage?.prompt_tokens ?? 0,
    completionTokens: j.usage?.completion_tokens ?? 0,
  };
}

async function evalQa(engineUrl, authHeader, workspaceDir, dur, mode, parsedObj) {
  const spec = {
    version: 1,
    mode: "3d-stickman",
    width: 540,
    height: 960,
    fps: 24,
    stage: { preset: "studio_putih" },
    actors: [
      mode === "channel"
        ? { id: "hero", preset: "aria", inlineChannelMotion: parsedObj }
        : { id: "hero", preset: "aria", controlRigKeys: parsedObj.controlRigKeys || [] },
    ],
    timeline: [{ t: [0.0, dur], actor: "hero", base: "idle" }],
    camera: [{ t: [0.0, dur], mode: "static", eyePos: [0, 0.9, 2.6], targetPos: [0, 0.85, 0], fov: 34 }],
  };
  const r = await fetch(`${engineUrl}/api/studio/rig/qa`, {
    method: "POST",
    headers: { Authorization: authHeader, "Content-Type": "application/json" },
    body: JSON.stringify({ workspaceDir, spec, includeStrip: false }),
  });
  const txt = await r.text();
  if (!r.ok) {
    let errMsg = txt;
    try { errMsg = JSON.parse(txt).error || txt; } catch {}
    return { ok: false, status: "error", issues: [errMsg], qaV2: null };
  }
  const j = JSON.parse(txt);
  const data = j.data ?? j;
  if (mode === "channel") {
    const q2 = data.qaV2;
    return { ok: q2?.status === "pass", status: q2?.status || "unknown", issues: q2?.issues || [], qaV2: q2 };
  }
  const rep = data.report;
  const issues = rep?.actors?.[0]?.issues || [];
  return { ok: rep?.status === "pass", status: rep?.status || "unknown", issues, qaV2: data.qaV2 };
}

const TASKS = [
  { id: "t1_breath", dur: 4.0, prompt: "Smooth 4s looping idle breath: subtle crouch 0.03 +/- 0.02 and bilateral shoulderShrugL/R +/-0.06 at 0.25 Hz." },
  { id: "t2_hip_sway", dur: 4.0, prompt: "Smooth 4s looping hip dance sway: hipSway oscillating +/- 0.55 at 1.5 Hz." },
  { id: "t3_double_spin", dur: 5.0, prompt: "5s turn motion: rotate turnYawDeg smoothly at 90 deg/s for 0..2s, hold 2..3s, then complete 2 full spins (360 deg/s = 720 deg) across 3..5s smoothly without exceeding 720 deg/s joint velocity." },
  { id: "t4_wave", dur: 4.0, prompt: "4s friendly right-hand wave: armR.raise lifts smoothly to 0.9 (0.6s in_out_cubic) and returns; armR.out waves +/-0.28 around 0.3 at 1.8 Hz smoothly enveloped; armR.twist follows armR.out with 0.1s lag and gain 0.5; open right hand pose during wave." },
  { id: "t5_head_follow", dur: 3.0, prompt: "3s torso twist & lagged head look: chestTwist goes 0 -> 0.65 -> 0 over 2.0s; headYaw follows chestTwist with 0.12s lag and gain 20." },
];

async function runBench() {
  fs.mkdirSync(SCRATCH_DIR, { recursive: true });
  const regJson = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, "core", "aetheria-render", "control_channels.json"), "utf8"));
  const compactCatalog = regJson.channels.map((c) => ({ id: c.id, u: c.unit, r: [c.min, c.max], d: c.default, wrap: !!c.wrap }));
  // Provide full RIG_API.md to both comparison arms without truncating at 8000 chars (Prompt 23 M3 H10).
  const rigApi = fs.readFileSync(path.join(REPO_ROOT, ".aetheria", "reference", "RIG_API.md"), "utf8");

  const stack = await startLiveStack({ startWeb: false });
  const results = [];
  try {
    for (const mode of ["channel", "legacy"]) {
      for (const task of TASKS) {
        const sysPrompt = mode === "channel"
          ? `Return ONLY valid raw JSON matching Aetheria ChannelMotionDoc (*.channel.json).\nSchema reference:\n${rigApi}\nChannel bounds:\n${JSON.stringify(compactCatalog)}`
          : `Return ONLY valid raw JSON object { "controlRigKeys": [ ... ] } using ControlRigKeyframe fields (t, ease, turnYawDeg, crouch, hipSway, chestTwist, headYaw, shoulderShrugL, shoulderShrugR, armR:{raise,out,twist}, handRPose).\nSchema reference:\n${rigApi}\nChannel bounds:\n${JSON.stringify(compactCatalog)}`;

        const messages = [
          { role: "system", content: sysPrompt },
          { role: "user", content: `Task (${task.id}, duration=${task.dur}s): ${task.prompt}` },
        ];

        let rounds = 0, passed = false, promptTok = 0, compTok = 0, lastBytes = 0, lastStatus = "fail", lastIssues = [];
        for (let r = 1; r <= MAX_ROUNDS; r++) {
          rounds = r;
          const res = await callLlm(messages);
          promptTok += res.promptTokens;
          compTok += res.completionTokens;
          const cleanStr = stripJson(res.content);
          lastBytes = Buffer.byteLength(cleanStr, "utf8");
          messages.push({ role: "assistant", content: res.content });

          let parsed;
          try { parsed = JSON.parse(cleanStr); } catch (e) {
            lastStatus = "parse_error";
            lastIssues = [e.message];
            messages.push({ role: "user", content: `JSON parse failed: ${e.message}. Fix and output ONLY valid JSON.` });
            continue;
          }
          if (mode === "channel") {
            const qaRes = await evalQa(stack.engineUrl, stack.authHeader, stack.workspaceDir, task.dur, "channel", parsed);
            lastStatus = qaRes.status; lastIssues = qaRes.issues;
            if (qaRes.ok) { passed = true; break; }
            messages.push({ role: "user", content: `QA feedback (${qaRes.status}): ${JSON.stringify(qaRes.issues)}. Fix numbers and output ONLY valid JSON.` });
          } else {
            const qaRes = await evalQa(stack.engineUrl, stack.authHeader, stack.workspaceDir, task.dur, "legacy", parsed);
            lastStatus = qaRes.status; lastIssues = qaRes.issues;
            if (qaRes.ok && (parsed.controlRigKeys?.length ?? 0) >= 2) { passed = true; break; }
            messages.push({ role: "user", content: `QA/validator feedback: status=${qaRes.status}, issues=${JSON.stringify(qaRes.issues)}. Need >= 2 keyframes. Fix and output ONLY valid JSON.` });
          }
        }
        const entry = { mode, task: task.id, rounds, passed, bytes: lastBytes, promptTok, compTok, status: lastStatus, issues: lastIssues };
        results.push(entry);
        console.log(JSON.stringify(entry));
      }
    }
    fs.writeFileSync(path.join(SCRATCH_DIR, "k7_results.json"), JSON.stringify({ model: MODEL, results }, null, 2));
  } finally {
    await stack.stop();
  }
}

runBench().catch((e) => { console.error("K7_FAILED:", e); process.exit(1); });
