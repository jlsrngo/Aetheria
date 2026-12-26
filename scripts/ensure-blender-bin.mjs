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

export const BLENDER_ARCHIVES = {
  win32: {
    folder: "blender-5.3.1-windows-x64",
    archiveName: "blender-5.3.1-windows-x64.zip",
    url: "https://download.blender.org/release/Blender5.3/blender-5.3.1-windows-x64.zip",
    sha256: "7545c1e6e505297e8ba63d2cd6939daeba6c90c91946a8f6b7ef741e334b8005",
    binaryName: "blender.exe",
  },
  linux: {
    folder: "blender-5.3.1-linux-x64",
    archiveName: "blender-5.3.1-linux-x64.tar.xz",
    url: "https://download.blender.org/release/Blender5.3/blender-5.3.1-linux-x64.tar.xz",
    sha256: "32949925325bb85ee4273ea4c05841aa7abad81c5549c1543409f6824bc182fe",
    binaryName: "blender",
  },
};

export const BLENDER_WIN_ZIP_URL = BLENDER_ARCHIVES.win32.url;
export const BLENDER_WIN_ZIP_SHA256 = BLENDER_ARCHIVES.win32.sha256;

const CURRENT_ARCHIVE = BLENDER_ARCHIVES[process.platform] || BLENDER_ARCHIVES.linux;
export const DEFAULT_CACHE_DIR = path.join(REPO_ROOT, ".cache", "blender");
export const DEFAULT_BLENDER_BIN = path.join(
  DEFAULT_CACHE_DIR,
  CURRENT_ARCHIVE.folder,
  CURRENT_ARCHIVE.binaryName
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
  if (!out.includes(BLENDER_BUILD_HASH)) {
    throw new Error(
      `Expected Blender build hash ${BLENDER_BUILD_HASH} at ${binPath}, got:\n${out}`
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
  const spec = BLENDER_ARCHIVES[process.platform];
  if (!spec) {
    throw new Error(
      `Automatic download in ensure-blender-bin.mjs supports win32 and linux x64; set BLENDER_BIN on ${process.platform}.`
    );
  }
  fs.mkdirSync(DEFAULT_CACHE_DIR, { recursive: true });
  const archivePath = path.join(DEFAULT_CACHE_DIR, spec.archiveName);
  if (process.platform === "win32") {
    const tempSeedZip = path.join(
      process.env.LOCALAPPDATA || "",
      "Temp",
      "opencode",
      "blender-5.3.1.zip"
    );
    if (
      !fs.existsSync(archivePath) &&
      tempSeedZip &&
      fs.existsSync(tempSeedZip) &&
      sha256File(tempSeedZip) === spec.sha256
    ) {
      fs.copyFileSync(tempSeedZip, archivePath);
    }
  }
  if (!fs.existsSync(archivePath)) {
    console.log(`Downloading Blender ${BLENDER_VERSION} from ${spec.url}...`);
    const curlBin = process.platform === "win32" ? "curl.exe" : "curl";
    const dl = spawnSync(
      curlBin,
      ["-fL", "--retry", "3", "-o", archivePath, spec.url],
      { stdio: "inherit" }
    );
    if (dl.status !== 0) {
      throw new Error(`${curlBin} failed with exit ${dl.status}`);
    }
  }
  const actualSha = sha256File(archivePath);
  if (actualSha !== spec.sha256) {
    fs.rmSync(archivePath, { force: true });
    throw new Error(
      `SHA256 mismatch for ${archivePath}: expected ${spec.sha256}, got ${actualSha}`
    );
  }
  console.log(`Extracting ${archivePath} into ${DEFAULT_CACHE_DIR}...`);
  let ex;
  if (process.platform === "win32") {
    const py = process.env.AETHERIA_PYTHON || "python";
    ex = spawnSync(py, ["-m", "zipfile", "-e", archivePath, DEFAULT_CACHE_DIR], {
      stdio: "inherit",
    });
    if (ex.status !== 0) {
      ex = spawnSync("tar.exe", ["-xf", archivePath, "-C", DEFAULT_CACHE_DIR], {
        stdio: "inherit",
      });
    }
  } else {
    ex = spawnSync("tar", ["-xf", archivePath, "-C", DEFAULT_CACHE_DIR], {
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
