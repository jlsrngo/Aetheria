#!/usr/bin/env node
/**
 * External test script: converts a character image to textured 3D `.glb` / `.obj`
 * using free public Hugging Face Spaces (`tencentarc-instantmesh.hf.space` or
 * `tencent-hunyuan3d-2.hf.space` with optional `HF_TOKEN`).
 *
 * Usage: node scripts/test-hf-image-to-3d.mjs [input_png] [out_glb]
 */
import fs from "node:fs";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const DEFAULT_IN = path.join(REPO_ROOT, "scratch", "street_girl_tpose_ingest", "panels", "panel_01.png");
const DEFAULT_OUT = path.join(REPO_ROOT, "scratch", "street_girl_hf", "street_girl_hf.glb");
const SPACE = (process.env.HF_SPACE || "instantmesh").toLowerCase();
const SPACE_URL =
  process.env.HF_SPACE_URL ||
  (SPACE === "hunyuan"
    ? "https://tencent-hunyuan3d-2.hf.space"
    : "https://tencentarc-instantmesh.hf.space");
const API_PREFIX = process.env.HF_API_PREFIX ?? (SPACE === "hunyuan" ? "" : "/gradio_api");
const HUNYUAN_ENDPOINT = process.env.HF_ENDPOINT || "/generation_all";
const HF_TOKEN = process.env.HF_TOKEN || process.env.HUGGINGFACE_TOKEN || "";

function authHeaders(extra = {}) {
  return HF_TOKEN ? { ...extra, Authorization: `Bearer ${HF_TOKEN}` } : extra;
}

async function uploadToGradio(filePath) {
  const bytes = fs.readFileSync(filePath);
  const form = new FormData();
  const ext = path.extname(filePath).toLowerCase();
  const mime = ext === ".jpg" || ext === ".jpeg" ? "image/jpeg" : "image/png";
  form.append("files", new Blob([bytes], { type: mime }), path.basename(filePath));

  const res = await fetch(`${SPACE_URL}${API_PREFIX}/upload`, {
    method: "POST",
    headers: authHeaders(),
    body: form,
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`Gradio upload failed (${res.status}): ${text.slice(0, 200)}`);
  const paths = JSON.parse(text);
  return {
    path: paths[0],
    url: `${SPACE_URL}${API_PREFIX}/file=${paths[0]}`,
    orig_name: path.basename(filePath),
    mime_type: mime,
    meta: { _type: "gradio.FileData" },
  };
}

async function callGradioEndpoint(endpoint, data) {
  const callRes = await fetch(`${SPACE_URL}${API_PREFIX}/call${endpoint}`, {
    method: "POST",
    headers: authHeaders({ "Content-Type": "application/json" }),
    body: JSON.stringify({ data }),
  });
  const callText = await callRes.text();
  if (!callRes.ok) throw new Error(`Gradio ${endpoint} /call failed (${callRes.status}): ${callText.slice(0, 300)}`);
  const { event_id } = JSON.parse(callText);
  console.log(`[HF_3D] ${endpoint} queued event_id=${event_id}...`);

  const sseRes = await fetch(`${SPACE_URL}${API_PREFIX}/call${endpoint}/${event_id}`, {
    headers: authHeaders(),
  });
  if (!sseRes.ok) throw new Error(`Gradio ${endpoint} SSE failed (${sseRes.status})`);
  const sseText = await sseRes.text();

  let lastEvent = "";
  let completeData = null;
  for (const line of sseText.split(/\r?\n/)) {
    if (line.startsWith("event:")) lastEvent = line.slice(6).trim();
    if (line.startsWith("data:")) {
      const payloadStr = line.slice(5).trim();
      if (lastEvent === "error") {
        throw new Error(`HF Space ${endpoint} returned error: ${payloadStr}`);
      }
      if (lastEvent === "complete") {
        completeData = JSON.parse(payloadStr);
      }
    }
  }
  return completeData;
}

function findModelUrl(obj) {
  if (!obj) return null;
  if (typeof obj === "string" && /\.(glb|obj)$/i.test(obj)) {
    return obj.startsWith("http") ? obj : `${SPACE_URL}${API_PREFIX}/file=${obj}`;
  }
  if (Array.isArray(obj)) {
    for (const item of obj) {
      const found = findModelUrl(item);
      if (found) return found;
    }
  } else if (typeof obj === "object") {
    if (typeof obj.url === "string" && /\.(glb|obj)$/i.test(obj.url)) return obj.url;
    if (typeof obj.path === "string" && /\.(glb|obj)$/i.test(obj.path)) {
      return `${SPACE_URL}${API_PREFIX}/file=${obj.path}`;
    }
    for (const v of Object.values(obj)) {
      const found = findModelUrl(v);
      if (found) return found;
    }
  }
  return null;
}

async function main() {
  const inputPath = path.resolve(process.argv[2] || DEFAULT_IN);
  const outPath = path.resolve(process.argv[3] || DEFAULT_OUT);
  fs.mkdirSync(path.dirname(outPath), { recursive: true });

  console.log(`[HF_3D] Uploading ${inputPath} to ${SPACE_URL} ...`);
  const uploaded = await uploadToGradio(inputPath);

  let result;
  if (SPACE === "hunyuan") {
    result = await callGradioEndpoint(HUNYUAN_ENDPOINT, [
      null, uploaded, null, null, null, null, 25, 5.0, 1234, 256, true, 8000, false,
    ]);
  } else {
    const pre = await callGradioEndpoint("/preprocess", [uploaded, true]);
    const preImg = pre?.[0] ?? uploaded;
    await callGradioEndpoint("/generate_mvs", [preImg, 50, 42]);
    result = await callGradioEndpoint("/make3d", []);
  }

  const modelUrl = findModelUrl(result);
  if (!modelUrl) {
    throw new Error(`No .glb/.obj found in Gradio response: ${JSON.stringify(result).slice(0, 400)}`);
  }
  console.log(`[HF_3D] Downloading ${modelUrl} ...`);
  const dlRes = await fetch(modelUrl, { headers: authHeaders() });
  if (!dlRes.ok) throw new Error(`Model download failed (${dlRes.status})`);
  const buf = Buffer.from(await dlRes.arrayBuffer());
  fs.writeFileSync(outPath, buf);
  console.log(`[HF_3D_PASS] Saved ${outPath} (${buf.length} bytes)`);
}

main().catch((err) => {
  console.error("[HF_3D_FAIL]", err.message || err);
  process.exit(1);
});
