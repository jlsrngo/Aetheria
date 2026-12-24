import fs from "node:fs";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const MAX_LINES = 2000;

const ALLOWLIST = {};

function walkRs(dir, out) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "target" || entry.name === "node_modules") continue;
      walkRs(full, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      out.push(full);
    }
  }
}

function countLines(filePath) {
  const text = fs.readFileSync(filePath, "utf8");
  if (text.length === 0) return 0;
  const parts = text.split(/\r?\n/);
  if (parts.length > 0 && parts[parts.length - 1] === "") {
    parts.pop();
  }
  return parts.length;
}

const files = [];
walkRs(path.join(REPO_ROOT, "core"), files);
walkRs(path.join(REPO_ROOT, "ui"), files);

const errors = [];
const shrunk = [];

for (const abs of files) {
  const rel = path.relative(REPO_ROOT, abs).replace(/\\/g, "/");
  const lines = countLines(abs);
  const allowed = ALLOWLIST[rel];
  if (allowed !== undefined) {
    if (lines > allowed) {
      errors.push(`GREW: ${rel} (${lines} lines > allowlist cap ${allowed})`);
    } else if (lines < allowed) {
      shrunk.push(`SHRUNK: ${rel} (${lines} < cap ${allowed} — tighten ALLOWLIST)`);
    }
  } else if (lines >= MAX_LINES) {
    errors.push(`NEW OVERSIZED: ${rel} (${lines} lines >= limit ${MAX_LINES})`);
  }
}

for (const [rel, cap] of Object.entries(ALLOWLIST)) {
  const abs = path.join(REPO_ROOT, rel);
  if (!fs.existsSync(abs)) {
    shrunk.push(`REMOVED: ${rel} (cap ${cap} — remove from ALLOWLIST)`);
  }
}

if (shrunk.length > 0) {
  console.log("[check-file-size] Allowlist entries ready to shrink:");
  for (const s of shrunk) console.log(`  ${s}`);
}

if (errors.length > 0) {
  console.error(`[check-file-size] FAILED (${errors.length} violation(s)):`);
  for (const e of errors) console.error(`  ${e}`);
  process.exit(1);
}

console.log(`[check-file-size] OK — checked ${files.length} .rs files (limit=${MAX_LINES}, allowlisted=${Object.keys(ALLOWLIST).length}).`);
