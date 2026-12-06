#!/usr/bin/env node
/**
 * Prompt 21 M3.5 & PART-SPIKE-VOCAB §3 Live LLM Authoring Benchmark Harness.
 *
 * Uses local 9Router HTTP endpoint (http://127.0.0.1:20128/v1/chat/completions) with
 * model `ComboMaut` (never logs or stores API keys/secrets).
 *
 * Runs:
 *  A) PART-SPIKE-VOCAB §3 (N = 3 tasks x 2 conditions = 6 runs):
 *     1. satchel (leather crossbody bag + patterned flap decal)
 *     2. boots (tall leather left/right boots + cuff trim decal)
 *     3. cloak (rigid shoulder cape + embroidered border decal + brooch)
 *     - Condition A (0-round): vocab doc + task prompt -> part_spike validate-render
 *     - Condition B (1-round feedback): feeds [PERIKSA] error or 4-angle validate_sheet.png -> 1 revision -> validate-render
 *  B) Prompt 21 RIG_API.md Open Authoring (N = 2 tasks x 2 conditions = 4 runs):
 *     1. char_def: custom CharacterDef JSON (<= 6 KiB) validated via live engine /api/studio/rig/qa
 *     2. motion_clip: custom 4s *.motion.json clip (<= 4 KiB) validated + QA via live engine /api/studio/rig/qa
 *
 * Outputs (all visual artifacts & JSONs go to gitignored `scratch/m3_llm_bench/`):
 *  - `scratch/m3_llm_bench/benchmark_results.json`
 *  - `scratch/m3_llm_bench/blind_ab_satchel_1.png`, `_2.png`, etc. + `blind_ab_key.txt`
 */

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.resolve(import.meta.dirname, '..');
const SCRATCH_DIR = path.join(REPO_ROOT, 'scratch', 'm3_llm_bench');
const MODEL = process.env.M3_LLM_MODEL || 'ComboMaut';
const ROUTER_URL = process.env.NINEROUTER_URL || 'http://127.0.0.1:20128/v1/chat/completions';

function loadRouterApiKey() {
  if (process.env.NINEROUTER_API_KEY) return process.env.NINEROUTER_API_KEY;
  for (const rel of ['.config/opencode/opencode.json', '.aetheria/opencode.json']) {
    try {
      const parsed = JSON.parse(fs.readFileSync(path.join(os.homedir(), rel), 'utf8'));
      const k = parsed?.provider?.['9router']?.options?.apiKey;
      if (typeof k === 'string' && k.trim()) return k.trim();
    } catch {
      // ignore missing local config
    }
  }
  return '';
}

function findPartSpikeExe() {
  const candidates = [
    path.join(REPO_ROOT, 'target', 'debug', 'examples', 'part_spike.exe'),
    path.join(REPO_ROOT, 'target', 'debug', 'examples', 'part_spike'),
  ];
  for (const p of candidates) {
    if (fs.existsSync(p)) return p;
  }
  throw new Error('Missing target/debug/examples/part_spike.exe — run: cargo build -p aetheria-render --example part_spike');
}

function stripJsonFences(raw) {
  let s = raw.trim();
  // Remove optional <think>...</think> reasoning blocks if a model emits them
  s = s.replace(/<think>[\s\S]*?<\/think>/gi, '').trim();
  const fence = s.match(/```(?:json)?\s*([\s\S]*?)```/i);
  if (fence) s = fence[1].trim();
  const first = s.indexOf('{');
  const last = s.lastIndexOf('}');
  if (first >= 0 && last > first) {
    s = s.slice(first, last + 1);
  }
  return s;
}

async function call9Router(messages, maxTokens = 3200) {
  const apiKey = loadRouterApiKey();
  const t0 = Date.now();
  const res = await fetch(ROUTER_URL, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      ...(apiKey ? { Authorization: `Bearer ${apiKey}` } : {}),
    },
    body: JSON.stringify({
      model: MODEL,
      stream: false,
      temperature: 0.2,
      max_tokens: maxTokens,
      messages,
    }),
  });
  const elapsedMs = Date.now() - t0;
  const rawBody = await res.text();
  if (!res.ok) {
    throw new Error(`9Router HTTP ${res.status}: ${rawBody.slice(0, 300)}`);
  }

  let content = '';
  let resolvedModel = MODEL;
  let usage = null;

  if (rawBody.trimStart().startsWith('{')) {
    const j = JSON.parse(rawBody);
    resolvedModel = j.model || resolvedModel;
    usage = j.usage || null;
    content = j.choices?.[0]?.message?.content ?? '';
  } else {
    for (const line of rawBody.split(/\r?\n/)) {
      if (!line.startsWith('data:')) continue;
      const d = line.slice(5).trim();
      if (!d || d === '[DONE]') continue;
      try {
        const chunk = JSON.parse(d);
        if (chunk.model) resolvedModel = chunk.model;
        if (chunk.usage) usage = chunk.usage;
        const delta = chunk.choices?.[0]?.delta?.content ?? chunk.choices?.[0]?.message?.content;
        if (typeof delta === 'string') content += delta;
      } catch {
        // ignore keepalive/partial lines
      }
    }
  }

  return { content, resolvedModel, usage, elapsedMs };
}

function safeDecalFilename(name) {
  const base = path.basename(String(name || 'decal.json').trim());
  if (!base || base.includes('..') || !base.endsWith('.json')) {
    throw new Error(`Unsafe decal filename: ${name}`);
  }
  return base;
}

function runPartSpikeValidate(partSpikeExe, runDir, payloadObj) {
  fs.mkdirSync(runDir, { recursive: true });
  const outDir = path.join(runDir, 'out');
  fs.mkdirSync(outDir, { recursive: true });

  const partSet = payloadObj.partSet ?? payloadObj;
  const decals = payloadObj.decals && typeof payloadObj.decals === 'object' ? payloadObj.decals : {};
  for (const [k, v] of Object.entries(decals)) {
    const safeName = safeDecalFilename(k);
    fs.writeFileSync(path.join(runDir, safeName), JSON.stringify(v, null, 2));
  }
  const specPath = path.join(runDir, 'part_set.json');
  const specTxt = JSON.stringify(partSet, null, 2);
  fs.writeFileSync(specPath, specTxt);

  try {
    const stdout = execFileSync(
      partSpikeExe,
      ['validate-render', '--spec', specPath, '--out', outDir],
      { cwd: REPO_ROOT, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
    );
    const metrics = JSON.parse(fs.readFileSync(path.join(outDir, 'validate_metrics.json'), 'utf8'));
    return {
      ok: true,
      specBytes: Buffer.byteLength(specTxt, 'utf8'),
      metrics,
      sheetPath: path.join(outDir, 'validate_sheet.png'),
      stdout,
    };
  } catch (err) {
    const stderr = (err.stderr || err.message || '').toString().trim();
    return {
      ok: false,
      specBytes: Buffer.byteLength(specTxt, 'utf8'),
      error: stderr || 'part_spike validate-render failed',
      sheetPath: null,
    };
  }
}

async function runPartSpikeTask(task, vocabDoc, partSpikeExe) {
  const taskDir = path.join(SCRATCH_DIR, task.id);
  fs.mkdirSync(taskDir, { recursive: true });

  const sysPrompt =
    'You are a deterministic 3D accessory & decal author for aetheria-render. ' +
    'Follow the schema and limits strictly. Output ONLY a single valid JSON object with NO markdown prose outside JSON: ' +
    '{ "partSet": { "version": 1, "parts": [...] }, "decals": { "<filename>.json": { "version": 1, "size": [...], "ops": [...] } } }. ' +
    'Every `decal.paint` path in `partSet.parts` MUST match an exact key in `decals` (filename only, e.g. "trim.json").';

  const userPromptA =
    `=== CONTRACT ===\n${vocabDoc}\n\n=== TASK ===\n${task.prompt}\n` +
    'Ensure all dimensions are realistic meters in [0.005, 2.0], total vertices <= 20000, decal.paint is a relative filename in `decals`, and output strictly raw JSON.';

  // Condition A (0-round)
  const resA = await call9Router([
    { role: 'system', content: sysPrompt },
    { role: 'user', content: userPromptA },
  ]);

  let valA;
  let parsedA = null;
  try {
    parsedA = JSON.parse(stripJsonFences(resA.content));
    valA = runPartSpikeValidate(partSpikeExe, path.join(taskDir, 'cond_a'), parsedA);
  } catch (e) {
    valA = { ok: false, specBytes: Buffer.byteLength(resA.content, 'utf8'), error: `[JSON_PARSE] ${e.message}`, sheetPath: null };
  }

  // Condition B (1-round feedback: [PERIKSA] if failed, or validate_sheet.png visual review if passed)
  let userContentB;
  if (!valA.ok) {
    userContentB =
      `Round-0 failed validation with exact engine message:\n${valA.error}\n\n` +
      'Fix ALL errors strictly and output ONLY the corrected JSON object `{ "partSet": ..., "decals": ... }`.';
  } else {
    const imgB64 = fs.readFileSync(valA.sheetPath).toString('base64');
    userContentB = [
      {
        type: 'text',
        text:
          `Round-0 PASSED validation and rendered cleanly:\n${JSON.stringify({
            partCount: valA.metrics.partCount,
            totalVertices: valA.metrics.totalVertices,
            g4Walk120f: valA.metrics.g4Walk120f,
          })}\n\n` +
          'Attached is `validate_sheet.png` (0°, 45°, 90°, 180°). Inspect proportions, bone alignment, clipping, and decal readability, then output ONE improved revision JSON `{ "partSet": ..., "decals": ... }`.',
      },
      {
        type: 'image_url',
        image_url: { url: `data:image/png;base64,${imgB64}` },
      },
    ];
  }

  const resB = await call9Router([
    { role: 'system', content: sysPrompt },
    { role: 'user', content: userPromptA },
    { role: 'assistant', content: resA.content },
    { role: 'user', content: userContentB },
  ]);

  let valB;
  try {
    const parsedB = JSON.parse(stripJsonFences(resB.content));
    valB = runPartSpikeValidate(partSpikeExe, path.join(taskDir, 'cond_b'), parsedB);
  } catch (e) {
    valB = { ok: false, specBytes: Buffer.byteLength(resB.content, 'utf8'), error: `[JSON_PARSE] ${e.message}`, sheetPath: null };
  }

  return {
    id: task.id,
    title: task.title,
    conditionA: {
      ok: valA.ok,
      g4Passed: Boolean(valA.metrics?.g4Walk120f?.passed),
      g4ErrM: valA.metrics?.g4Walk120f?.maxAnchorErrorM ?? null,
      vertices: valA.metrics?.totalVertices ?? null,
      specBytes: valA.specBytes,
      elapsedMs: resA.elapsedMs,
      resolvedModel: resA.resolvedModel,
      usage: resA.usage,
      error: valA.error ?? null,
      sheetPath: valA.sheetPath,
    },
    conditionB: {
      feedbackKind: valA.ok ? 'visual_sheet_4angle' : 'periksa_error',
      ok: valB.ok,
      g4Passed: Boolean(valB.metrics?.g4Walk120f?.passed),
      g4ErrM: valB.metrics?.g4Walk120f?.maxAnchorErrorM ?? null,
      vertices: valB.metrics?.totalVertices ?? null,
      specBytes: valB.specBytes,
      elapsedMs: resB.elapsedMs,
      resolvedModel: resB.resolvedModel,
      usage: resB.usage,
      error: valB.error ?? null,
      sheetPath: valB.sheetPath,
    },
  };
}

async function runRigApiTask(task, rigApiDoc, stack) {
  const { engineUrl, authHeader, workspaceDir } = stack;
  const sysPrompt =
    'You are authoring open-authoring declarative JSON for aetheria-render (`RIG_API.md`). ' +
    'Output ONLY raw JSON matching the exact schema requested with no surrounding markdown commentary.';

  const callQa = async (specObj, clipObj, tag) => {
    let payloadSpec = specObj;
    if (clipObj) {
      fs.mkdirSync(path.join(workspaceDir, 'clips'), { recursive: true });
      const clipTxt = JSON.stringify(clipObj, null, 2);
      const clipBytes = Buffer.byteLength(clipTxt, 'utf8');
      if (clipBytes > 4096) {
        return { ok: false, error: `[PERIKSA] clip ${clipBytes} bytes > 4096`, payloadBytes: clipBytes };
      }
      fs.writeFileSync(path.join(workspaceDir, 'clips', `${tag}.motion.json`), clipTxt);
      payloadSpec = {
        version: 1,
        mode: '3d-stickman',
        width: 540,
        height: 960,
        fps: 30,
        stage: { preset: 'studio_putih' },
        actors: [{ id: 'hero', preset: 'aria' }],
        timeline: [{ t: [0.0, clipObj.durationSec || 4.0], actor: 'hero', base: 'idle', motionClip: `clips/${tag}.motion.json` }],
        camera: [{ t: [0.0, clipObj.durationSec || 4.0], mode: 'static', eyePos: [0, 0.9, 2.6], targetPos: [0, 0.85, 0], fov: 34 }],
      };
    }
    const specTxt = JSON.stringify(payloadSpec, null, 2);
    const payloadBytes = Buffer.byteLength(specTxt, 'utf8');
    if (!clipObj && payloadBytes > 6144) {
      return { ok: false, error: `[PERIKSA] character spec ${payloadBytes} bytes > 6144`, payloadBytes };
    }
    const res = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: 'POST',
      headers: { Authorization: authHeader, 'Content-Type': 'application/json' },
      body: JSON.stringify({ workspaceDir, spec: payloadSpec, includeStrip: false }),
    });
    const txt = await res.text();
    return {
      ok: res.ok,
      payloadBytes,
      respBytes: Buffer.byteLength(txt, 'utf8'),
      body: txt,
      error: res.ok ? null : txt,
    };
  };

  const fullUserPrompt = `=== RIG_API.md ===\n${rigApiDoc}\n\n=== TASK ===\n${task.prompt}`;
  const resA = await call9Router([
    { role: 'system', content: sysPrompt },
    { role: 'user', content: fullUserPrompt },
  ]);

  let valA;
  try {
    const objA = JSON.parse(stripJsonFences(resA.content));
    valA = task.kind === 'motion_clip'
      ? await callQa(null, objA, `${task.id}_a`)
      : await callQa(objA, null, `${task.id}_a`);
    fs.mkdirSync(path.join(SCRATCH_DIR, task.id), { recursive: true });
    fs.writeFileSync(path.join(SCRATCH_DIR, task.id, 'round_0.json'), JSON.stringify(objA, null, 2));
  } catch (e) {
    valA = { ok: false, payloadBytes: Buffer.byteLength(resA.content, 'utf8'), error: `[JSON_PARSE] ${e.message}` };
  }

  let resB = null;
  let valB = null;
  if (!valA.ok) {
    resB = await call9Router([
      { role: 'system', content: sysPrompt },
      { role: 'user', content: fullUserPrompt },
      { role: 'assistant', content: resA.content },
      { role: 'user', content: `Validation failed with:\n${valA.error}\n\nFix cleanly and output ONLY raw JSON.` },
    ]);
    try {
      const objB = JSON.parse(stripJsonFences(resB.content));
      valB = task.kind === 'motion_clip'
        ? await callQa(null, objB, `${task.id}_b`)
        : await callQa(objB, null, `${task.id}_b`);
      fs.writeFileSync(path.join(SCRATCH_DIR, task.id, 'round_1.json'), JSON.stringify(objB, null, 2));
    } catch (e) {
      valB = { ok: false, payloadBytes: Buffer.byteLength(resB.content, 'utf8'), error: `[JSON_PARSE] ${e.message}` };
    }
  }

  return {
    id: task.id,
    title: task.title,
    round0: { ...valA, elapsedMs: resA.elapsedMs, resolvedModel: resA.resolvedModel, usage: resA.usage },
    round1: resB ? { ...valB, elapsedMs: resB.elapsedMs, resolvedModel: resB.resolvedModel, usage: resB.usage } : null,
  };
}

function buildBlindAbSheets(partResults) {
  const keys = [];
  for (const r of partResults) {
    const aPath = r.conditionA.sheetPath;
    const bPath = r.conditionB.sheetPath;
    if (!aPath || !bPath || !fs.existsSync(aPath) || !fs.existsSync(bPath)) continue;
    // Deterministic shuffle per task id length parity
    const swap = r.id.length % 2 === 1;
    const sheet1 = swap ? bPath : aPath;
    const sheet2 = swap ? aPath : bPath;
    const dst1 = path.join(SCRATCH_DIR, `blind_ab_${r.id}_1.png`);
    const dst2 = path.join(SCRATCH_DIR, `blind_ab_${r.id}_2.png`);
    fs.copyFileSync(sheet1, dst1);
    fs.copyFileSync(sheet2, dst2);
    keys.push(
      `${r.id}: 1 => ${swap ? 'Condition B (1-round feedback)' : 'Condition A (0-round)'} | 2 => ${swap ? 'Condition A (0-round)' : 'Condition B (1-round feedback)'}`,
    );
  }
  fs.writeFileSync(path.join(SCRATCH_DIR, 'blind_ab_key.txt'), keys.join('\n') + '\n');
  return keys;
}

async function main() {
  fs.mkdirSync(SCRATCH_DIR, { recursive: true });
  const partSpikeExe = findPartSpikeExe();
  const vocabDoc = fs.readFileSync(path.join(REPO_ROOT, 'docs', 'qa', 'PART-SPIKE-VOCAB.md'), 'utf8');
  const rigApiDoc = fs.readFileSync(path.join(REPO_ROOT, '.aetheria', 'reference', 'RIG_API.md'), 'utf8');

  const partTasks = [
    {
      id: 'task1_satchel',
      title: 'Leather crossbody satchel bag + patterned flap decal',
      prompt:
        'Design a stylized leather crossbody satchel worn on the right hip (`Pelvis`) with a strap across the chest (`SpineUpper`), body, and a hinged flap with a patterned decal JSON (`PaintSpec` using `fill`, `rect`, and an `ellipse` gold clasp). Use relational `rel.placeOn` where helpful.',
    },
    {
      id: 'task2_boots',
      title: 'Tall leather left/right boots + cuff trim decal',
      prompt:
        'Design tall stylized leather boots for BOTH legs (`FootL` with `"mirrorBone": "FootR"` — use `lathe` + cuff collar with a `PaintSpec` border trim decal). Keep proportions crisp around shin/ankle.',
    },
    {
      id: 'task3_cloak',
      title: 'Rigid shoulder cloak/cape + embroidered border decal + brooch',
      prompt:
        'Design a superhero/fantasy shoulder cloak attached to `SpineUpper` using a `sweep` ribbon flowing backward (`-Z`), topped by a metallic spherical brooch (`sphere`) on the collar and an embroidered trim `PaintSpec` decal on the cloak.',
    },
  ];

  console.log(`[M3.5] Running PART-SPIKE-VOCAB §3 (3 tasks x 2 conditions = 6 LLM calls) on ${MODEL}...`);
  const partResults = [];
  for (const t of partTasks) {
    console.log(`  -> ${t.id}...`);
    const r = await runPartSpikeTask(t, vocabDoc, partSpikeExe);
    partResults.push(r);
    console.log(
      `     CondA: ok=${r.conditionA.ok} verts=${r.conditionA.vertices} tok=${r.conditionA.usage?.total_tokens ?? '?'} | CondB: ok=${r.conditionB.ok} verts=${r.conditionB.vertices} tok=${r.conditionB.usage?.total_tokens ?? '?'}`,
    );
  }
  const blindKeys = buildBlindAbSheets(partResults);

  // Also run Prompt 21 RIG_API.md open-authoring benchmark against live engine QA
  const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, 'e2e', 'live-stack.mjs')).href);
  const stack = await startLiveStack({ startWeb: false });
  const rigApiResults = [];
  try {
    const descRes = await fetch(`${stack.engineUrl}/api/studio/rig/describe`, {
      headers: { Authorization: stack.authHeader },
    });
    const descJson = await descRes.json();
    const validCatalogHint = `Valid modules by category from describe(): ${JSON.stringify(descJson.data?.modules ?? descJson.modules ?? {})}`;

    const rigTasks = [
      {
        id: 'p21_chardef',
        kind: 'char_def',
        title: 'Custom RigFilmSpec with inlineCharacterDef + controlRigKeys (<= 6 KiB)',
        prompt:
          `Write a complete valid \`rig-film.json\` featuring a custom \`inlineCharacterDef\` (id: "sora_chemist", reuse valid module IDs like "ponytail" & "bowtie", custom palette hexes, plus custom primitive badge) and 3 smooth \`controlRigKeys\` keyframes.\n${validCatalogHint}`,
      },
      {
        id: 'p21_motion',
        kind: 'motion_clip',
        title: 'Custom 4s MotionClipDef (*.motion.json, <= 4 KiB)',
        prompt:
          'Write a standalone 4.0-second celebratory wave-and-hop `MotionClipDef` JSON (`version: 1`, `id: "cheer_hop"`, `durationSec: 4.0`, `looping: false`, 6 keyframes within anatomical limits so `evaluate_motion_clip_qa` passes with 0 joint limit violations and smooth angular velocity <= 14 rad/s).',
      },
    ];
    console.log(`[M3.5] Running Prompt 21 RIG_API.md authoring benchmark (2 tasks) on ${MODEL}...`);
    for (const t of rigTasks) {
      console.log(`  -> ${t.id}...`);
      const r = await runRigApiTask(t, rigApiDoc, stack);
      rigApiResults.push(r);
      console.log(
        `     Round0: ok=${r.round0.ok} bytes=${r.round0.payloadBytes} tok=${r.round0.usage?.total_tokens ?? '?'}` +
          (r.round1 ? ` | Round1: ok=${r.round1.ok} tok=${r.round1.usage?.total_tokens ?? '?'}` : ''),
      );
    }
  } finally {
    await stack.stop();
  }

  const summary = {
    timestamp: new Date().toISOString(),
    requestedModel: MODEL,
    routerEndpoint: ROUTER_URL,
    partSpikeTasks: partResults,
    rigApiTasks: rigApiResults,
    blindKeysCount: blindKeys.length,
  };
  const outJsonPath = path.join(SCRATCH_DIR, 'benchmark_results.json');
  fs.writeFileSync(outJsonPath, JSON.stringify(summary, null, 2));
  console.log(`[M3.5] Saved full telemetry to ${outJsonPath}`);
}

main().catch((err) => {
  console.error('[M3.5 FAILED]', err);
  process.exit(1);
});
