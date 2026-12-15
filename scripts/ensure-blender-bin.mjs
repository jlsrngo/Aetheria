#!/usr/bin/env node
import crypto from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..");

export const BLENDER_VERSION = "5.3.1";
export const BLENDER_BUILD_HASH = "6dba84d904e6";
export const BLENDER_WIN_ZIP_URL =
  "https://download.blender.org/release/Blender5.3/blender-5.3.1-windows-x64.zip";
export const BLENDER_WIN_ZIP_SHA256 =
  "7545c1e6e505297e8ba63d2cd6939daeba6c90c91946a8f6b7ef741e334b8005";

export const DEFAULT_CACHE_DIR = path.join(REPO_ROOT, ".cache", "blender");
export const DEFAULT_BLENDER_BIN = path.join(
  DEFAULT_CACHE_DIR,
  "blender-5.3.1-windows-x64",
  process.platform === "win32" ? "blender.exe" : "blender"
);

function sha256File(filePath) {
  const hash = crypto.createHash("sha256");
  const fd = fs.openSync(filePath, "r");
  try {
    const buf = Buffer.allocUnsafe(1024 * 1024);
    while (true) {
      const read = fs.readSync(fd, buf, 0, buf.length, null);
      if (read === 0) break;
      hash.update(buf.subarray(0, read));
    }
  } finally {
    fs.closeSync(fd);
  }
  return hash.digest("hex").toLowerCase();
}

export function verifyBlenderBinary(binPath) {
  if (!binPath || !fs.existsSync(binPath)) {
    throw new Error(`BLENDER_BIN does not exist: ${binPath}`);
  }
  const out = execFileSync(binPath, ["--background", "--version"], {
    encoding: "utf8",
    timeout: 30_000,
  });
  const firstLine = out.split(/\r?\n/)[0]?.trim() ?? "";
  if (!out.includes(`Blender ${BLENDER_VERSION}`)) {
    throw new Error(
      `Expected Blender ${BLENDER_VERSION} at ${binPath}, got:\n${out}`
    );
  }
  return { binPath, versionLine: firstLine, fullOutput: out };
}

export function ensureBlenderBinary({ install = false } = {}) {
  const explicit = process.env.BLENDER_BIN?.trim();
  if (explicit) {
    return verifyBlenderBinary(path.resolve(explicit));
  }
  if (fs.existsSync(DEFAULT_BLENDER_BIN)) {
    return verifyBlenderBinary(DEFAULT_BLENDER_BIN);
  }
  if (!install) {
    throw new Error(
      `Pinned Blender ${BLENDER_VERSION} not found at ${DEFAULT_BLENDER_BIN}. ` +
        `Set BLENDER_BIN explicitly or run: node scripts/ensure-blender-bin.mjs --install`
    );
  }
  if (process.platform !== "win32") {
    throw new Error(
      `Automatic download in ensure-blender-bin.mjs targets Windows x64; set BLENDER_BIN on ${process.platform}.`
    );
  }
  fs.mkdirSync(DEFAULT_CACHE_DIR, { recursive: true });
  const zipPath = path.join(DEFAULT_CACHE_DIR, "blender-5.3.1-windows-x64.zip");
  const tempSeedZip = path.join(
    process.env.LOCALAPPDATA || "",
    "Temp",
    "opencode",
    "blender-5.3.1.zip"
  );
  if (
    !fs.existsSync(zipPath) &&
    tempSeedZip &&
    fs.existsSync(tempSeedZip) &&
    sha256File(tempSeedZip) === BLENDER_WIN_ZIP_SHA256
  ) {
    fs.copyFileSync(tempSeedZip, zipPath);
  }
  if (!fs.existsSync(zipPath)) {
    console.log(`Downloading Blender ${BLENDER_VERSION} from ${BLENDER_WIN_ZIP_URL}...`);
    const dl = spawnSync(
      "curl.exe",
      ["-fL", "--retry", "3", "-o", zipPath, BLENDER_WIN_ZIP_URL],
      { stdio: "inherit" }
    );
    if (dl.status !== 0) {
      throw new Error(`curl.exe failed with exit ${dl.status}`);
    }
  }
  const actualSha = sha256File(zipPath);
  if (actualSha !== BLENDER_WIN_ZIP_SHA256) {
    fs.rmSync(zipPath, { force: true });
    throw new Error(
      `SHA256 mismatch for ${zipPath}: expected ${BLENDER_WIN_ZIP_SHA256}, got ${actualSha}`
    );
  }
  console.log(`Extracting ${zipPath} into ${DEFAULT_CACHE_DIR}...`);
  const py = process.env.AETHERIA_PYTHON || "python";
  let ex = spawnSync(py, ["-m", "zipfile", "-e", zipPath, DEFAULT_CACHE_DIR], {
    stdio: "inherit",
  });
  if (ex.status !== 0) {
    ex = spawnSync("tar.exe", ["-xf", zipPath, "-C", DEFAULT_CACHE_DIR], {
      stdio: "inherit",
    });
  }
  if (ex.status !== 0) {
    throw new Error(`Archive extraction failed with exit ${ex.status}`);
  }
  return verifyBlenderBinary(DEFAULT_BLENDER_BIN);
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const install = process.argv.includes("--install");
  const info = ensureBlenderBinary({ install });
  console.log(`BLENDER_BIN=${info.binPath}`);
  console.log(info.versionLine);
}
