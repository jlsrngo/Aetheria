#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..');

const UPSTREAM_REPO = 'https://github.com/wrong-nebula/sculta.git';
const ALL_UPSTREAM_CRATES = [
  'forma-core',
  'forma-lang',
  'forma-print',
  'forma-wasm',
];

function resolveUpstreamCrateDir(upstreamDir, localCrateName) {
  const scultaName = localCrateName.replace(/^forma-/, 'sculta-');
  const scultaDir = path.join(upstreamDir, 'crates', scultaName);
  if (fs.existsSync(scultaDir)) {
    return { dir: scultaDir, upstreamName: scultaName, renamed: scultaName !== localCrateName };
  }
  const legacyDir = path.join(upstreamDir, 'crates', localCrateName);
  return { dir: legacyDir, upstreamName: localCrateName, renamed: false };
}

function normalizeUpstreamForLocal(crateName, relPath, buf, renamed) {
  const normalized = normalizeBuffer(buf);
  if (!renamed || isBinaryBuffer(normalized)) return normalized;
  let text = normalized.toString('utf8');
  // Rewrite renamed upstream crate identifiers back to Aetheria's vendored forma-* crate names
  // so lockfile hashes and patches track only real behavioral divergence, not crate rename noise.
  text = text
    .replace(/\bsculta_core\b/g, 'forma_core')
    .replace(/\bsculta_lang\b/g, 'forma_lang')
    .replace(/\bsculta_print\b/g, 'forma_print')
    .replace(/\bsculta_wasm\b/g, 'forma_wasm');
  if (relPath === 'Cargo.toml') {
    text = text
      .replace(/\bsculta-core\b/g, 'forma-core')
      .replace(/\bsculta-lang\b/g, 'forma-lang')
      .replace(/\bsculta-print\b/g, 'forma-print')
      .replace(/\bsculta-wasm\b/g, 'forma-wasm');
  }
  if (crateName === 'forma-wasm' && relPath === 'src/lib.rs') {
    text = text.replace(/\bsculta_(alloc|dealloc|result_ptr|result_len|result_is_err|spec|spec_topic|session_[a-z0-9_]+)\b/g, 'forma_$1');
  }
  return Buffer.from(text, 'utf8');
}

const REGISTERED_OVERLAYS = {
  'forma-core': {
    'src/verify.rs': 'Pure-Rust geometric verification (Chamfer, IoU, sliceability, UV overlap) ported from Forma bench scripts for native/WASM without Python.',
    'src/enhanced/mod.rs': 'Prompt 31 M1: KernelProfile (Upstream/Enhanced), adaptive face budget, and deterministic mesh hash.',
    'src/enhanced/loft.rs': 'Prompt 31 M2: Chord-length C2 cubic spline loft refinement with minimax dihedral allocation.',
    'src/enhanced/sheet.rs': 'Prompt 31 M3: Separable bicubic Catmull-Rom sheet refinement with periodic wrap_u.',
    'src/enhanced/remesh.rs': 'Prompt 31 M4: Dual-Contouring 3x3 QEF vertex placement with outward normal filter and Surface Nets fallback.',
    'src/enhanced/boolean.rs': 'Prompt 31 M5: Deterministic SoS micro-perturbation recovery for overlapping coplanar booleans.',
    'src/enhanced/sweep.rs': 'Universal Geometry Engine: Variable multi-profile 3D rail sweep and non-linear tapered curve sweep.',
    'src/enhanced/quality.rs': 'Universal Geometry Engine: Unified deterministic GeometryQualityReport and assembly contact verification.',
    'src/enhanced/repair.rs': 'Forma Ecosystem Stage 2A (adapted from Hullyeah MIT/Apache-2.0): Non-manifold fin pruning, pinch-vertex split, Newell ear-clip hole filling, debris pruning, and SPD cotangent-Laplacian fairing.',
    'src/enhanced/sdf.rs': 'Forma Ecosystem Stage 2A (adapted from Loverocks MIT): Generic analytic/procedural f64 SDF field extraction and smooth half-space algebra.',
    'src/enhanced/surfaces.rs': 'Universal Geometry Unification Phase 1: Generic watertight capsule, tapered capsule, open surface sheet, conformal spherical patch, topology-frozen dynamic ribbon, analytical UVs, and radial/cavity/halfspace deformers.',
    'src/enhanced/surface_signals.rs': 'Prompt 33 M1: Deterministic per-vertex geometry surface signals (cotangent curvature, Hammersley BVH AO, bent_normals, thickness, geodesic boundary_dist, axis_height, convex edge_wear).',
    'src/enhanced/surface_view.rs': 'TextureCraft integration Batch 2A: Pure-CPU read-only triangulated SurfaceTriMeshView for UvGBuffer & baking.',
    'src/enhanced/tangents.rs': 'TextureCraft integration Batch 2A (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): Quad-aware corner tangents and opposing-shell welded smooth normals.',
    'src/enhanced/bvh.rs': 'TextureCraft integration P1 (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): Unified 12-bin SAH MeshBvh with closest/any/occluded/nearest/aabb/spatial queries.',
    'src/enhanced/uv_gbuffer.rs': 'TextureCraft integration P1 (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): Canonical per-corner tangents, UvGBuffer, UV seams, island partition, ID colors.',
    'src/enhanced/transfer.rs': 'TextureCraft integration P1 (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): High-to-low surface transfer, fitted cage reach, and hemisphere occlusion/bent-normal/thickness.',
    'examples/kernel_quality.rs': 'Prompt 31 M0/D9: Forma kernel quality & baseline measurement probe.',
    'tests/enhanced_loft_tests.rs': 'Prompt 31 M2: E1a-E1g enhanced loft verification tests.',
    'tests/enhanced_sheet_tests.rs': 'Prompt 31 M3: E2a-E2c enhanced sheet verification tests.',
    'tests/enhanced_remesh_tests.rs': 'Prompt 31 M4: E3a-E3c enhanced dual-contouring remesh verification tests.',
    'tests/enhanced_boolean_tests.rs': 'Prompt 31 M5: E4 coplanar boolean classification and verification tests.',
    'tests/surface_signals_tests.rs': 'Prompt 33 M1: G1a AO, G1b edge wear, and G1d curvature verification tests.',
    'ATTRIBUTION.md': 'Generated upstream provenance and divergence ledger notice.',
    'LICENSE': 'Upstream GPL-3.0-or-later LICENSE copied from upstream repository root.',
  },
  'forma-lang': {
    'src/session.rs': 'Pure-CPU renderer-independent sandboxed FormaSession extracted from aetheria-render.',
    'src/workflow.rs': 'Pure-Rust in-process workflow adapters (eval_with_critique, inspect_route, tx_dispatch, export/process/inspect) verified against forma-cli/mcp/server.',
    'tests/canonical_tasks_and_cegar.rs': 'Aetheria integration tests verifying canonical Forma-Pipe tasks and CEGAR workflow loops.',
    'tests/kernel_evolution_benchmarks.rs': 'Aetheria Forma Kernel Evolution 8-category complex 3D modeling benchmarks.',
    'tests/prompt31_guards.rs': 'Prompt 31 B1/B2 language lock and Upstream determinism guard tests.',
  },
};

const PATCH_REASONS = {
  'forma-core/src/lib.rs': 'Expose pub mod verify and pub mod enhanced overlays in forma-core crate root.',
  'forma-core/src/scene.rs': 'Add Scene.kernel_profile, OnceLock part BVH/surface_signals cache, and reuse cached BVHs in clearance/features/lint.',
  'forma-core/src/spatial.rs': 'Unify spatial clearance & contact queries onto enhanced::bvh::MeshBvh with cached BVH entrypoints.',
  'forma-core/src/features.rs': 'Delegate symmetry point-on-surface and wall-thickness raycasts onto enhanced::bvh::MeshBvh.',
  'forma-core/src/selector.rs': 'Add additive FaceSelector (MatId, MaterialName, Lineage, UvIsland, SpatialSphere, SpatialBox) and EdgeSelector::UvSeam.',
  'forma-core/src/boolean.rs': 'Add boolean_op_profiled dispatching Enhanced profile to enhanced::boolean.',
  'forma-core/src/deform.rs': 'Add declarative sculpt (inflate/grab/pinch/flatten/crease/smooth), 3D Perlin FBM noise, and 3D Worley cellular noise deformers (Loverocks MIT).',
  'forma-core/src/ops.rs': 'Add repair_mesh, Taubin smooth, and bridge_face_loops topology operators.',
  'forma-core/src/primitives.rs': 'Add make_loft_smooth, make_sheet_smooth, and profiled loft/sheet entrypoints (Prompt 31 D2/D4/D5).',
  'forma-core/src/remesh.rs': 'Add sdf_boolean_blend and remesh_voxel_ext_profiled dispatching Enhanced QEF placement (Prompt 31 D6).',
  'forma-core/tests/fuzz_invariants.rs': 'Align debug-mode per-chain timeout/limit to 60s so unoptimized Windows cargo test runs all 300 extreme-argument chains including seed 253 (~30s) without false hang.',
  'forma-lang/src/lib.rs': 'Expose pub mod session, pub mod workflow overlays, keep forma-pipe/forma-dsl dialect aliases, point SPEC_PIPE_GBNF to grammar/forma_pipe.gbnf, and add progressive topic hints for Forma evolution ops.',
  'forma-lang/src/pipeline.rs': 'Wire Scene.kernel_profile to profiled loft/sheet/remesh entrypoints, evolution ops, and variable-profile/tapered sweep keywords.',
  'forma-print/Cargo.toml': 'Drop [[bin]] forma-print entry because Aetheria vendors forma-print as library-only.',
  'forma-print/src/lib.rs': 'Drop pub mod mcp and gate wasm32-incompatible IO/render/export helpers under cfg(not(target_arch = "wasm32")).',
  'forma-wasm/Cargo.toml': 'Keep local Forma description on vendored forma-wasm crate.',
  'forma-wasm/src/lib.rs': 'Preserve forma_* C-ABI export names and add forma_session_verify_quality, forma_session_verify_against, and forma_session_set_profile exports on top of upstream WASM FFI.',
};

const LOCK_PATH = path.join(REPO_ROOT, 'core', 'forma-upstream.lock.json');
const PATCHES_ROOT = path.join(REPO_ROOT, 'core', 'forma-patches');
const ATTRIBUTION_PATH = path.join(REPO_ROOT, 'core', 'forma-core', 'ATTRIBUTION.md');

function parseArgs(argv) {
  const opts = {
    pin: null,
    src: null,
    fetchRef: false,
    update: false,
    check: false,
    requireAll7: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--pin') opts.pin = argv[++i];
    else if (a === '--src') opts.src = argv[++i];
    else if (a === '--fetch-ref') opts.fetchRef = true;
    else if (a === '--update') opts.update = true;
    else if (a === '--check') opts.check = true;
    else if (a === '--require-all-7') opts.requireAll7 = true;
    else throw new Error(`Unknown flag: ${a}`);
  }
  if (!opts.update && !opts.check) {
    opts.check = true;
  }
  return opts;
}

function isBinaryBuffer(buf) {
  const limit = Math.min(buf.length, 8192);
  for (let i = 0; i < limit; i++) {
    if (buf[i] === 0) return true;
  }
  return false;
}

function normalizeBuffer(buf) {
  if (isBinaryBuffer(buf)) return buf;
  const text = buf.toString('utf8').replace(/\r\n/g, '\n');
  return Buffer.from(text, 'utf8');
}

function sha256Normalized(buf) {
  return crypto.createHash('sha256').update(normalizeBuffer(buf)).digest('hex');
}

function walkFiles(dir, baseDir = dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  for (const ent of entries) {
    if (ent.name === 'target' || ent.name === '.git' || ent.name === 'node_modules' || ent.name === 'Cargo.lock') {
      continue;
    }
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      out.push(...walkFiles(full, baseDir));
    } else if (ent.isFile()) {
      const rel = path.relative(baseDir, full).split(path.sep).join('/');
      out.push(rel);
    }
  }
  out.sort();
  return out;
}

function ensureUpstreamRef(pin, srcArg, fetchRef) {
  if (srcArg) {
    const resolved = path.resolve(REPO_ROOT, srcArg);
    if (!fs.existsSync(resolved)) {
      throw new Error(`--src directory does not exist: ${resolved}`);
    }
    const head = execFileSync('git', ['-C', resolved, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
    if (pin && !head.startsWith(pin) && !pin.startsWith(head.slice(0, 7))) {
      throw new Error(`--src HEAD (${head}) does not match --pin (${pin})`);
    }
    return { dir: resolved, sha: head };
  }

  if (pin) {
    const refDir = path.join(REPO_ROOT, '.cache', 'forma-ref', pin);
    if (fs.existsSync(path.join(refDir, '.git'))) {
      const head = execFileSync('git', ['-C', refDir, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
      if (head.startsWith(pin) || pin.startsWith(head.slice(0, 7))) {
        return { dir: refDir, sha: head };
      }
    }
    const upstreamCache = path.join(REPO_ROOT, '.cache', 'forma-upstream');
    if (fs.existsSync(path.join(upstreamCache, '.git'))) {
      const head = execFileSync('git', ['-C', upstreamCache, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
      if (head.startsWith(pin) || pin.startsWith(head.slice(0, 7))) {
        return { dir: upstreamCache, sha: head };
      }
    }
    if (fetchRef) {
      fs.mkdirSync(path.dirname(refDir), { recursive: true });
      if (!fs.existsSync(refDir)) {
        execFileSync('git', ['clone', UPSTREAM_REPO, refDir], { stdio: 'inherit' });
      } else {
        execFileSync('git', ['-C', refDir, 'fetch', 'origin'], { stdio: 'inherit' });
      }
      execFileSync('git', ['-C', refDir, 'checkout', pin], { stdio: 'inherit' });
      const head = execFileSync('git', ['-C', refDir, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
      return { dir: refDir, sha: head };
    }
  }
  return null;
}

function generatePatch(crateName, relPath, upBuf, locBuf) {
  const tmpDir = path.join(REPO_ROOT, '.cache', 'forma-sync-tmp');
  fs.mkdirSync(tmpDir, { recursive: true });
  const upTmp = path.join(tmpDir, 'upstream.tmp');
  const locTmp = path.join(tmpDir, 'local.tmp');
  fs.writeFileSync(upTmp, normalizeBuffer(upBuf));
  fs.writeFileSync(locTmp, normalizeBuffer(locBuf));
  const res = spawnSync(
    'git',
    ['diff', '--no-index', '--no-prefix', '-u', upTmp, locTmp],
    { encoding: 'utf8' }
  );
  try { fs.unlinkSync(upTmp); } catch {}
  try { fs.unlinkSync(locTmp); } catch {}
  if (res.status !== 0 && res.status !== 1) {
    throw new Error(`git diff failed for ${crateName}/${relPath}: ${res.stderr}`);
  }
  const lines = res.stdout.replace(/\r\n/g, '\n').split('\n');
  const rewritten = [];
  for (const line of lines) {
    if (line.startsWith('diff --git ')) {
      rewritten.push(`diff --git a/crates/${crateName}/${relPath} b/crates/${crateName}/${relPath}`);
    } else if (line.startsWith('--- ')) {
      rewritten.push(`--- a/crates/${crateName}/${relPath}`);
    } else if (line.startsWith('+++ ')) {
      rewritten.push(`+++ b/crates/${crateName}/${relPath}`);
    } else {
      rewritten.push(line);
    }
  }
  return rewritten.join('\n');
}

function readCrateVersion(crateDir) {
  const tomlPath = path.join(crateDir, 'Cargo.toml');
  if (!fs.existsSync(tomlPath)) return 'unknown';
  const text = fs.readFileSync(tomlPath, 'utf8');
  const m = text.match(/^\s*version\s*=\s*"([^"]+)"/m);
  return m ? m[1] : 'unknown';
}

function readUpstreamWorkspaceVersion(upstreamDir) {
  const rootToml = path.join(upstreamDir, 'Cargo.toml');
  if (!fs.existsSync(rootToml)) return 'unknown';
  const text = fs.readFileSync(rootToml, 'utf8');
  const sec = text.match(/\[workspace\.package\][\s\S]*?(?=\n\[|$)/);
  if (!sec) return 'unknown';
  const m = sec[0].match(/^\s*version\s*=\s*"([^"]+)"/m);
  return m ? m[1] : 'unknown';
}

function renderAttribution(lock) {
  const crateRows = Object.entries(lock.crates)
    .map(([name, info]) => {
      const files = Object.values(info.files);
      const identical = files.filter((f) => f.status === 'identical').length;
      const patched = files.filter((f) => f.status === 'patched').length;
      const overlay = files.filter((f) => f.status === 'overlay').length;
      return `| \`${name}\` | ${files.length} | ${identical} | ${patched} | ${overlay} |`;
    })
    .join('\n');

  const patchLines = [];
  const overlayLines = [];
  for (const [name, info] of Object.entries(lock.crates)) {
    for (const [rel, meta] of Object.entries(info.files)) {
      if (meta.status === 'patched') {
        patchLines.push(`- \`core/forma-patches/${name}/${rel}.patch\`: ${meta.reason || 'Local patch'}`);
      } else if (meta.status === 'overlay') {
        overlayLines.push(`- \`core/${name}/${rel}\`: ${meta.reason || 'Aetheria overlay'}`);
      }
    }
  }

  return `# Attribution & License Notice — Forma

Generated automatically by \`scripts/forma-sync.mjs\` from \`core/forma-upstream.lock.json\`.

- **Upstream Repository:** ${lock.repo}
- **Pinned Commit SHA:** \`${lock.sha}\`
- **Crate Version:** \`${lock.version}\`
- **License:** GNU General Public License v3.0 or later (\`GPL-3.0-or-later\`, see [\`LICENSE\`](./LICENSE))

## Vendored Crates

| Crate | Total Files | Identical | Patched | Overlay |
|---|---:|---:|---:|---:|
${crateRows}

## Saved Patches (\`core/forma-patches/\`)

${patchLines.length ? patchLines.join('\n') : '_None._'}

## Registered Aetheria Overlays

${overlayLines.length ? overlayLines.join('\n') : '_None._'}
`;
}

function runUpdate(opts) {
  let existingPin = opts.pin;
  if (!existingPin && fs.existsSync(LOCK_PATH)) {
    const prev = JSON.parse(fs.readFileSync(LOCK_PATH, 'utf8'));
    existingPin = prev.sha;
  }
  const upstream = ensureUpstreamRef(existingPin, opts.src, opts.fetchRef);
  if (!upstream) {
    throw new Error('--update requires --src <dir> or --fetch-ref with --pin <sha>');
  }

  if (fs.existsSync(PATCHES_ROOT)) {
    fs.rmSync(PATCHES_ROOT, { recursive: true, force: true });
  }
  fs.mkdirSync(PATCHES_ROOT, { recursive: true });

  const crates = {};
  let version = readUpstreamWorkspaceVersion(upstream.dir);

  for (const crateName of ALL_UPSTREAM_CRATES) {
    const localCrateDir = path.join(REPO_ROOT, 'core', crateName);
    if (!fs.existsSync(localCrateDir)) continue;
    if (version === 'unknown') {
      version = readCrateVersion(localCrateDir);
    }
    const { dir: upCrateDir, renamed } = resolveUpstreamCrateDir(upstream.dir, crateName);
    const localFiles = walkFiles(localCrateDir);
    const filesMap = {};

    for (const rel of localFiles) {
      const localFile = path.join(localCrateDir, rel);
      const locBuf = fs.readFileSync(localFile);
      const sha256 = sha256Normalized(locBuf);
      const overlayReason = REGISTERED_OVERLAYS[crateName]?.[rel];
      const upFile = path.join(upCrateDir, rel);

      if (overlayReason) {
        filesMap[rel] = { status: 'overlay', sha256, reason: overlayReason };
      } else if (!fs.existsSync(upFile)) {
        throw new Error(`Unregistered extra file in core/${crateName}/${rel} (not in upstream and not in REGISTERED_OVERLAYS)`);
      } else {
        const upBuf = normalizeUpstreamForLocal(crateName, rel, fs.readFileSync(upFile), renamed);
        const upSha = sha256Normalized(upBuf);
        if (sha256 === upSha) {
          filesMap[rel] = { status: 'identical', sha256 };
        } else {
          const patchContent = generatePatch(crateName, rel, upBuf, locBuf);
          const patchOut = path.join(PATCHES_ROOT, crateName, `${rel}.patch`);
          fs.mkdirSync(path.dirname(patchOut), { recursive: true });
          fs.writeFileSync(patchOut, patchContent, 'utf8');
          const key = `${crateName}/${rel}`;
          filesMap[rel] = {
            status: 'patched',
            sha256,
            upstreamSha256: upSha,
            patch: `core/forma-patches/${crateName}/${rel}.patch`,
            reason: PATCH_REASONS[key] || `Local patch on ${key}`,
          };
        }
      }
    }
    crates[crateName] = { files: filesMap };
  }

  const lock = {
    repo: UPSTREAM_REPO,
    sha: upstream.sha,
    version,
    crates,
  };

  // Write ATTRIBUTION.md first, then record its updated sha256 in lock
  const attrText = renderAttribution(lock);
  fs.writeFileSync(ATTRIBUTION_PATH, attrText.replace(/\r\n/g, '\n'), 'utf8');
  if (lock.crates['forma-core']?.files?.['ATTRIBUTION.md']) {
    lock.crates['forma-core'].files['ATTRIBUTION.md'].sha256 = sha256Normalized(Buffer.from(attrText, 'utf8'));
  }

  fs.writeFileSync(LOCK_PATH, JSON.stringify(lock, null, 2) + '\n', 'utf8');
  console.log(`Updated ${path.relative(REPO_ROOT, LOCK_PATH)} at pin ${upstream.sha} (${Object.keys(crates).length} crates).`);
}

function runCheck(opts) {
  if (!fs.existsSync(LOCK_PATH)) {
    throw new Error(`Missing lockfile: ${LOCK_PATH}`);
  }
  const lock = JSON.parse(fs.readFileSync(LOCK_PATH, 'utf8'));
  const targetPin = opts.pin || lock.sha;
  const upstream = ensureUpstreamRef(targetPin, opts.src, opts.fetchRef);
  const errors = [];

  if (opts.requireAll7) {
    for (const c of ALL_UPSTREAM_CRATES) {
      if (!lock.crates[c]) {
        errors.push(`Missing crate in lockfile: ${c}`);
      }
    }
  }

  for (const [crateName, info] of Object.entries(lock.crates)) {
    const localCrateDir = path.join(REPO_ROOT, 'core', crateName);
    if (!fs.existsSync(localCrateDir)) {
      errors.push(`Missing crate directory: core/${crateName}`);
      continue;
    }
    const diskFiles = walkFiles(localCrateDir);
    const lockFiles = Object.keys(info.files).sort();

    for (const f of diskFiles) {
      if (!info.files[f]) {
        errors.push(`Untracked file in core/${crateName}/${f} (not in lockfile)`);
      }
    }
    for (const f of lockFiles) {
      const full = path.join(localCrateDir, f);
      if (!fs.existsSync(full)) {
        errors.push(`Missing locked file: core/${crateName}/${f}`);
        continue;
      }
      const meta = info.files[f];
      const diskSha = sha256Normalized(fs.readFileSync(full));
      if (diskSha !== meta.sha256) {
        errors.push(`Hash mismatch in core/${crateName}/${f}: disk=${diskSha} lock=${meta.sha256}`);
      }
      if (meta.status === 'overlay') {
        if (!REGISTERED_OVERLAYS[crateName]?.[f]) {
          errors.push(`Unregistered overlay: core/${crateName}/${f}`);
        }
      } else if (meta.status === 'patched') {
        const patchFile = path.join(REPO_ROOT, meta.patch || `core/forma-patches/${crateName}/${f}.patch`);
        if (!fs.existsSync(patchFile)) {
          errors.push(`Missing patch file for core/${crateName}/${f}: ${patchFile}`);
        }
      } else if (meta.status !== 'identical') {
        errors.push(`Unknown status "${meta.status}" for core/${crateName}/${f}`);
      }

      if (upstream && meta.status !== 'overlay') {
        const { dir: upCrateDir, upstreamName, renamed } = resolveUpstreamCrateDir(upstream.dir, crateName);
        const upFile = path.join(upCrateDir, f);
        if (!fs.existsSync(upFile)) {
          errors.push(`File missing in upstream@${upstream.sha.slice(0, 7)}: crates/${upstreamName}/${f}`);
        } else {
          const upBuf = normalizeUpstreamForLocal(crateName, f, fs.readFileSync(upFile), renamed);
          const upSha = sha256Normalized(upBuf);
          if (meta.status === 'identical' && upSha !== diskSha) {
            errors.push(`Identical file diverges from upstream@${upstream.sha.slice(0, 7)}: core/${crateName}/${f}`);
          } else if (meta.status === 'patched' && meta.upstreamSha256 && upSha !== meta.upstreamSha256) {
            errors.push(`Patched base SHA mismatch with upstream@${upstream.sha.slice(0, 7)}: core/${crateName}/${f}`);
          }
        }
      }
    }
  }

  if (errors.length > 0) {
    console.error(`forma-sync --check FAILED (${errors.length} error(s)):`);
    for (const e of errors) console.error(`  - ${e}`);
    process.exit(1);
  }

  const crateCount = Object.keys(lock.crates).length;
  let totalFiles = 0;
  let patchedCount = 0;
  let overlayCount = 0;
  for (const info of Object.values(lock.crates)) {
    for (const meta of Object.values(info.files)) {
      totalFiles++;
      if (meta.status === 'patched') patchedCount++;
      if (meta.status === 'overlay') overlayCount++;
    }
  }
  console.log(
    `forma-sync --check OK: pin=${lock.sha.slice(0, 7)} crates=${crateCount} files=${totalFiles} patched=${patchedCount} overlays=${overlayCount}${upstream ? ` (verified against ${upstream.dir})` : ''}`
  );
}

const opts = parseArgs(process.argv.slice(2));
if (opts.update) runUpdate(opts);
if (opts.check) runCheck(opts);
