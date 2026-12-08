#!/usr/bin/env node
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const REPO_ROOT = path.resolve(__dirname, '..');

export const UPSTREAM_LOCK_PATH = path.join(REPO_ROOT, 'upstream', 'manifests', 'upstream.lock.json');
export const SCULTA_LOCK_PATH = path.join(REPO_ROOT, 'upstream', 'manifests', 'sculta.lock.json');
export const FORMA_LOCK_PATH = path.join(REPO_ROOT, 'core', 'forma-upstream.lock.json');

const SHA_RE = /^[0-9a-f]{40}$/i;

export function parseArgs(argv) {
  const opts = {
    validate: false,
    watch: false,
    compare: false,
    repo: null,
    src: null,
    target: null,
    out: null,
    fetch: false,
    json: false,
    failOnDrift: false,
    skipFormaSync: false,
    onlyNew: false,
    includeCommits: true,
  };
  const nextValue = (flag, idx) => {
    const val = argv[idx + 1];
    if (!val || val.startsWith('--')) {
      throw new Error(`Missing value for ${flag}`);
    }
    return val;
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--validate') opts.validate = true;
    else if (a === '--watch') opts.watch = true;
    else if (a === '--compare') opts.compare = true;
    else if (a === '--fetch') opts.fetch = true;
    else if (a === '--json') opts.json = true;
    else if (a === '--fail-on-drift') opts.failOnDrift = true;
    else if (a === '--skip-forma-sync') opts.skipFormaSync = true;
    else if (a === '--only-new') opts.onlyNew = true;
    else if (a === '--no-commits') opts.includeCommits = false;
    else if (a === '--repo') { opts.repo = nextValue('--repo', i); i++; }
    else if (a === '--src') { opts.src = nextValue('--src', i); i++; }
    else if (a === '--target') { opts.target = nextValue('--target', i); i++; }
    else if (a === '--out') { opts.out = nextValue('--out', i); i++; }
    else if (a === '--help' || a === '-h') {
      printUsage();
      process.exit(0);
    } else {
      throw new Error(`Unknown flag: ${a}`);
    }
  }
  if (opts.src && !opts.repo) {
    throw new Error('--src requires --repo <id> (single source)');
  }
  if (!opts.validate && !opts.watch && !opts.compare) {
    opts.validate = true;
  }
  return opts;
}

function printUsage() {
  console.log(
    `Usage: node scripts/upstream-manager.mjs [--validate] [--watch] [--compare] [options]\n` +
      `  --validate           Validate manifests, local paths, attribution SHAs, and forma-sync --check (default)\n` +
      `  --watch              Dry-run remote HEAD/tag + new commit check across all (or --repo <id>)\n` +
      `  --only-new           With --watch, only print repos that have new commits or errors\n` +
      `  --no-commits         With --watch, skip GitHub compare commit summary lookup\n` +
      `  --compare            Dry-run commit/diff/rename/conflict report using local cache or --fetch\n` +
      `  --repo <id>          Filter to one source id (e.g. sculta, hullyeah, bonedry, jolteon, texturecraft, tinyNeDO, joltphysics, loverocks)\n` +
      `  --src <dir>          Local git clone path for --compare (single --repo)\n` +
      `  --target <ref>       Target git ref for --compare (default: origin/<branch>)\n` +
      `  --fetch              Clone/fetch into .cache/upstream/<id> (read-only cache; never modifies core/ or apps/)\n` +
      `  --out <file>         Write JSON report to file\n` +
      `  --json               Print JSON output to stdout\n` +
      `  --fail-on-drift      Exit non-zero if any watched source is behind upstream`
  );
}

export function loadJson(filePath) {
  return JSON.parse(fs.readFileSync(filePath, 'utf8'));
}

export function validateManifests(rootDir = REPO_ROOT) {
  const errors = [];
  const upstreamPath = path.join(rootDir, 'upstream', 'manifests', 'upstream.lock.json');
  const scultaPath = path.join(rootDir, 'upstream', 'manifests', 'sculta.lock.json');
  const formaLockPath = path.join(rootDir, 'core', 'forma-upstream.lock.json');

  if (!fs.existsSync(upstreamPath)) errors.push(`Missing ${path.relative(rootDir, upstreamPath)}`);
  if (!fs.existsSync(scultaPath)) errors.push(`Missing ${path.relative(rootDir, scultaPath)}`);
  if (!fs.existsSync(formaLockPath)) errors.push(`Missing ${path.relative(rootDir, formaLockPath)}`);
  if (errors.length > 0) return { ok: false, errors, summary: null };

  const upstreamLock = loadJson(upstreamPath);
  const scultaLock = loadJson(scultaPath);
  const formaLock = loadJson(formaLockPath);

  if (!upstreamLock.policy?.dryRunDefault || !upstreamLock.policy?.neverAutoMergeToMain) {
    errors.push('upstream.lock.json policy must enforce dryRunDefault=true and neverAutoMergeToMain=true');
  }
  if (!Array.isArray(upstreamLock.sources) || upstreamLock.sources.length === 0) {
    errors.push('upstream.lock.json must define a non-empty sources array');
    return { ok: false, errors, summary: null };
  }

  const seenIds = new Set();
  for (const src of upstreamLock.sources) {
    if (!src.id || seenIds.has(src.id)) {
      errors.push(`Invalid or duplicate source id: ${src.id}`);
      continue;
    }
    seenIds.add(src.id);

    if (!src.repo || !src.repo.startsWith('https://')) {
      errors.push(`[${src.id}] repo must be an HTTPS URL`);
    }
    if (!src.branch) {
      errors.push(`[${src.id}] missing branch`);
    }
    if (!SHA_RE.test(src.pinnedSha || '')) {
      errors.push(`[${src.id}] pinnedSha must be 40-char hex SHA, got "${src.pinnedSha}"`);
    }
    if (!src.vendoringModel) {
      errors.push(`[${src.id}] missing vendoringModel`);
    }
    if (!Array.isArray(src.localPaths) || src.localPaths.length === 0) {
      errors.push(`[${src.id}] missing localPaths`);
    } else {
      for (const rel of src.localPaths) {
        if (!fs.existsSync(path.join(rootDir, rel))) {
          errors.push(`[${src.id}] missing localPath: ${rel}`);
        }
      }
    }
    if (!Array.isArray(src.attributionFiles) || src.attributionFiles.length === 0) {
      errors.push(`[${src.id}] missing attributionFiles`);
    } else {
      const short7 = String(src.pinnedSha || '').slice(0, 7).toLowerCase();
      let shaMatchedAnywhere = false;
      for (const rel of src.attributionFiles) {
        const full = path.join(rootDir, rel);
        if (!fs.existsSync(full)) {
          errors.push(`[${src.id}] missing attributionFile: ${rel}`);
          continue;
        }
        const text = fs.readFileSync(full, 'utf8').toLowerCase();
        if (text.includes(src.pinnedSha.toLowerCase()) || (short7 && text.includes(short7))) {
          shaMatchedAnywhere = true;
        }
      }
      if (!shaMatchedAnywhere) {
        errors.push(`[${src.id}] pinnedSha (${short7}) not found in any attributionFile`);
      }
    }
  }

  const scultaEntry = upstreamLock.sources.find((s) => s.id === 'sculta');
  if (!scultaEntry) {
    errors.push('upstream.lock.json must contain a "sculta" source');
  } else {
    if (scultaLock.upstream?.pinnedSha !== scultaEntry.pinnedSha) {
      errors.push(`sculta.lock.json pinnedSha (${scultaLock.upstream?.pinnedSha}) != upstream.lock.json (${scultaEntry.pinnedSha})`);
    }
    if (scultaLock.upstream?.pinnedSha !== formaLock.sha) {
      errors.push(`sculta.lock.json pinnedSha (${scultaLock.upstream?.pinnedSha}) != core/forma-upstream.lock.json (${formaLock.sha})`);
    }
    if (scultaLock.upstream?.pinnedVersion !== formaLock.version) {
      errors.push(`sculta.lock.json pinnedVersion (${scultaLock.upstream?.pinnedVersion}) != core/forma-upstream.lock.json (${formaLock.version})`);
    }
    const scultaCrates = Object.keys(scultaLock.crates || {}).sort();
    const formaCrates = Object.keys(formaLock.crates || {}).sort();
    if (JSON.stringify(scultaCrates) !== JSON.stringify(formaCrates)) {
      errors.push(`sculta.lock.json crates [${scultaCrates.join(',')}] != forma-upstream.lock.json [${formaCrates.join(',')}]`);
    }
  }

  return {
    ok: errors.length === 0,
    errors,
    summary: {
      sourcesCount: upstreamLock.sources.length,
      sourceIds: upstreamLock.sources.map((s) => s.id),
      scultaPin: scultaLock.upstream?.pinnedSha || null,
      scultaVersion: scultaLock.upstream?.pinnedVersion || null,
    },
  };
}

const SEMVER_TAG_RE = /^v?(\d+)\.(\d+)(?:\.(\d+))?(?:-([0-9A-Za-z.-]+))?$/;

export function compareSemverTags(a, b) {
  const ma = SEMVER_TAG_RE.exec(a);
  const mb = SEMVER_TAG_RE.exec(b);
  if (ma && mb) {
    for (let k = 1; k <= 3; k++) {
      const na = Number(ma[k] ?? 0);
      const nb = Number(mb[k] ?? 0);
      if (na !== nb) return na - nb;
    }
    const pa = ma[4] || '';
    const pb = mb[4] || '';
    if (pa === pb) return 0;
    if (!pa) return 1; // stable release > prerelease
    if (!pb) return -1;
    return pa.localeCompare(pb);
  }
  if (ma) return 1;
  if (mb) return -1;
  return a.localeCompare(b);
}

export function parseLsRemoteOutput(stdout, branch) {
  let latestSha = null;
  const tags = [];
  const headRef = `refs/heads/${branch}`;
  for (const raw of String(stdout || '').split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    const [sha, ref] = line.split(/\s+/);
    if (!sha || !ref) continue;
    if (ref === headRef) {
      latestSha = sha;
    } else if (ref.startsWith('refs/tags/')) {
      const tag = ref.slice('refs/tags/'.length).replace(/\^\{\}$/, '');
      if (!tags.includes(tag)) tags.push(tag);
    }
  }
  const semverTags = tags.filter((t) => SEMVER_TAG_RE.test(t)).sort(compareSemverTags);
  const latestTag =
    semverTags.length > 0
      ? semverTags[semverTags.length - 1]
      : tags.length > 0
        ? [...tags].sort().at(-1)
        : null;
  return {
    latestSha,
    latestTag,
    tagCount: tags.length,
  };
}

export function classifyRelevance(filePath, source) {
  const norm = String(filePath || '').replace(/\\/g, '/');
  for (const p of source.relevantUpstreamPrefixes || []) {
    if (norm.startsWith(p)) return 'relevant';
  }
  for (const p of source.ignoredUpstreamPrefixes || []) {
    if (norm.startsWith(p)) return 'non-vendored';
  }
  return 'other';
}

export function mapUpstreamPathToLocal(upstreamPath, scultaLock) {
  const norm = String(upstreamPath || '').replace(/\\/g, '/');
  for (const [crateName, meta] of Object.entries(scultaLock.crates || {})) {
    const upPrefix = `${meta.upstreamPath.replace(/\/$/, '')}/`;
    const histPrefix = `${meta.historicalUpstreamPath.replace(/\/$/, '')}/`;
    if (norm.startsWith(upPrefix)) {
      return { crate: crateName, relPath: norm.slice(upPrefix.length) };
    }
    if (norm.startsWith(histPrefix)) {
      return { crate: crateName, relPath: norm.slice(histPrefix.length) };
    }
  }
  return null;
}

export function parseGitNameStatus(stdout) {
  const entries = [];
  for (const raw of String(stdout || '').split(/\r?\n/)) {
    const line = raw.trimEnd();
    if (!line) continue;
    const parts = line.split('\t');
    const statusRaw = parts[0];
    const kind = statusRaw[0];
    if (kind === 'R' || kind === 'C') {
      entries.push({ status: kind, score: statusRaw.slice(1), oldPath: parts[1], path: parts[2] });
    } else {
      entries.push({ status: kind, oldPath: null, path: parts[1] });
    }
  }
  return entries;
}

export function classifyScultaDiff(diffEntries, scultaLock, formaLock) {
  const conflicts = [];
  const upstreamChanged = [];
  const missingUpstream = [];
  const newUpstream = [];
  const renames = [];

  for (const item of diffEntries) {
    const target = mapUpstreamPathToLocal(item.path, scultaLock);
    const oldTarget = item.oldPath ? mapUpstreamPathToLocal(item.oldPath, scultaLock) : null;
    if (item.status === 'R' && (target || oldTarget)) {
      renames.push({ from: item.oldPath, to: item.path, crate: (target || oldTarget).crate });
    }
    if (!target) continue;

    const lockedFile = formaLock.crates?.[target.crate]?.files?.[target.relPath];
    if (item.status === 'A') {
      if (!lockedFile) {
        newUpstream.push({ crate: target.crate, relPath: target.relPath, upstreamPath: item.path });
      }
      continue;
    }
    if (item.status === 'D') {
      if (lockedFile && lockedFile.status !== 'overlay') {
        missingUpstream.push({
          crate: target.crate,
          relPath: target.relPath,
          localStatus: lockedFile.status,
          upstreamPath: item.path,
        });
      }
      continue;
    }

    if (!lockedFile) {
      newUpstream.push({ crate: target.crate, relPath: target.relPath, upstreamPath: item.path });
    } else if (lockedFile.status === 'patched') {
      conflicts.push({
        crate: target.crate,
        relPath: target.relPath,
        upstreamPath: item.path,
        status: item.status,
        renameScore: item.score || null,
        reason: lockedFile.reason || 'Local patch present',
      });
    } else if (lockedFile.status === 'identical') {
      upstreamChanged.push({
        crate: target.crate,
        relPath: target.relPath,
        upstreamPath: item.path,
        status: item.status,
        renameScore: item.score || null,
      });
    }
  }

  let overlayPreservedCount = 0;
  for (const crateInfo of Object.values(formaLock.crates || {})) {
    for (const f of Object.values(crateInfo.files || {})) {
      if (f.status === 'overlay') overlayPreservedCount++;
    }
  }

  return {
    conflicts,
    upstreamChanged,
    missingUpstream,
    newUpstream,
    renames,
    overlayPreservedCount,
  };
}

function isDependencyOrApiSignal(filePath) {
  const norm = String(filePath || '').replace(/\\/g, '/');
  return (
    norm.endsWith('Cargo.toml') ||
    norm.endsWith('Cargo.lock') ||
    norm.endsWith('package.json') ||
    norm.endsWith('/src/lib.rs') ||
    norm.endsWith('/src/mod.rs') ||
    norm.endsWith('.gbnf')
  );
}

const RUST_PUB_ITEM_RE =
  /^\s*pub(?:\([^)]*\))?\s+(?:(?:async|unsafe|const|extern(?:\s+"[^"]*")?)\s+)*(fn|struct|enum|trait|type|const|static|mod)\s+([A-Za-z_][A-Za-z0-9_]*)(.*)$/;

export function extractRustPublicApi(sourceText) {
  const items = new Map();
  const lines = String(sourceText || '').replace(/\r\n/g, '\n').split('\n');
  let inBlockComment = false;
  for (let i = 0; i < lines.length; i++) {
    let line = lines[i];
    if (inBlockComment) {
      const end = line.indexOf('*/');
      if (end === -1) continue;
      line = line.slice(end + 2);
      inBlockComment = false;
    }
    const blockStart = line.indexOf('/*');
    if (blockStart !== -1) {
      const blockEnd = line.indexOf('*/', blockStart + 2);
      if (blockEnd === -1) {
        line = line.slice(0, blockStart);
        inBlockComment = true;
      } else {
        line = line.slice(0, blockStart) + line.slice(blockEnd + 2);
      }
    }
    const slash = line.indexOf('//');
    if (slash !== -1) line = line.slice(0, slash);
    const m = RUST_PUB_ITEM_RE.exec(line);
    if (!m) continue;
    const kind = m[1];
    const name = m[2];
    let sig = `${kind} ${name}${(m[3] || '').trim()}`;
    // Collect multi-line fn signatures up to '{' or ';' (bounded to 8 lines)
    if (kind === 'fn' && !sig.includes('{') && !sig.includes(';')) {
      for (let j = i + 1; j < Math.min(lines.length, i + 9); j++) {
        const cont = lines[j].replace(/\/\/.*$/, '').trim();
        if (!cont) continue;
        sig += ` ${cont}`;
        if (cont.includes('{') || cont.includes(';')) break;
      }
    }
    sig = sig.replace(/\{[\s\S]*$/, '').replace(/\s+/g, ' ').trim();
    const key = `${kind} ${name}`;
    if (!items.has(key)) items.set(key, sig);
  }
  return items;
}

export function diffRustPublicApi(oldText, newText) {
  const oldMap = extractRustPublicApi(oldText);
  const newMap = extractRustPublicApi(newText);
  const added = [];
  const removed = [];
  const signatureChanged = [];
  for (const [key, newSig] of newMap.entries()) {
    if (!oldMap.has(key)) {
      added.push({ item: key, signature: newSig });
    } else if (oldMap.get(key) !== newSig) {
      signatureChanged.push({ item: key, before: oldMap.get(key), after: newSig });
    }
  }
  for (const [key, oldSig] of oldMap.entries()) {
    if (!newMap.has(key)) {
      removed.push({ item: key, signature: oldSig });
    }
  }
  return { added, removed, signatureChanged };
}

export function normalizeScultaText(text, crateName, relPath) {
  let out = String(text || '')
    .replace(/\r\n/g, '\n')
    .replace(/\bsculta_core\b/g, 'forma_core')
    .replace(/\bsculta_lang\b/g, 'forma_lang')
    .replace(/\bsculta_print\b/g, 'forma_print')
    .replace(/\bsculta_wasm\b/g, 'forma_wasm');
  if (relPath === 'Cargo.toml') {
    out = out
      .replace(/\bsculta-core\b/g, 'forma-core')
      .replace(/\bsculta-lang\b/g, 'forma-lang')
      .replace(/\bsculta-print\b/g, 'forma-print')
      .replace(/\bsculta-wasm\b/g, 'forma-wasm');
  }
  if (crateName === 'forma-wasm' && relPath === 'src/lib.rs') {
    out = out.replace(
      /\bsculta_(alloc|dealloc|result_ptr|result_len|result_is_err|spec|spec_topic|session_[a-z0-9_]+)\b/g,
      'forma_$1'
    );
  }
  return out;
}

function readGitFileAtRef(cloneDir, ref, filePath) {
  const res = spawnSync('git', ['-C', cloneDir, 'show', `${ref}:${filePath}`], {
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
  return res.status === 0 ? res.stdout : null;
}

export function checkScultaPatchCompatibility(cloneDir, targetSha, conflicts, rootDir = REPO_ROOT) {
  const cleanApply = [];
  const patchConflicts = [];
  const missingPatch = [];
  if (!Array.isArray(conflicts) || conflicts.length === 0) {
    return { checked: 0, cleanApply, patchConflicts, missingPatch };
  }
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'aetheria-patch-check-'));
  try {
    for (const c of conflicts) {
      const patchFile = path.join(rootDir, 'core', 'forma-patches', c.crate, `${c.relPath}.patch`);
      if (!fs.existsSync(patchFile)) {
        missingPatch.push({ crate: c.crate, relPath: c.relPath, patchFile });
        continue;
      }
      const rawUpstream = readGitFileAtRef(cloneDir, targetSha, c.upstreamPath);
      if (rawUpstream === null) {
        patchConflicts.push({
          crate: c.crate,
          relPath: c.relPath,
          reason: `Could not read ${c.upstreamPath} at ${targetSha.slice(0, 7)}`,
        });
        continue;
      }
      const normalized = normalizeScultaText(rawUpstream, c.crate, c.relPath);
      const targetFile = path.join(tmpDir, 'crates', c.crate, c.relPath);
      fs.mkdirSync(path.dirname(targetFile), { recursive: true });
      fs.writeFileSync(targetFile, normalized, 'utf8');
      const applyRes = spawnSync('git', ['apply', '--check', '--whitespace=nowarn', patchFile], {
        cwd: tmpDir,
        encoding: 'utf8',
      });
      if (applyRes.status === 0) {
        cleanApply.push({ crate: c.crate, relPath: c.relPath });
      } else {
        patchConflicts.push({
          crate: c.crate,
          relPath: c.relPath,
          reason: (applyRes.stderr || `git apply exited ${applyRes.status}`).trim().split(/\r?\n/).slice(0, 4).join(' | '),
        });
      }
    }
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
  return {
    checked: conflicts.length,
    cleanApply,
    patchConflicts,
    missingPatch,
  };
}

export function parseGitHubSlug(repoUrl) {
  const m = /^https:\/\/github\.com\/([^/]+\/[^/#?]+?)(?:\.git)?\/?$/i.exec(String(repoUrl || '').trim());
  return m ? m[1] : null;
}

export function parseGitHubCompareResponse(data, limit = 5) {
  const rawCommits = Array.isArray(data?.commits) ? data.commits : [];
  const aheadBy = typeof data?.ahead_by === 'number' ? data.ahead_by : rawCommits.length;
  const commits = rawCommits
    .slice(-limit)
    .reverse()
    .map((c) => ({
      sha: String(c?.sha || '').slice(0, 7),
      date: String(c?.commit?.author?.date || '').slice(0, 10),
      author: String(c?.commit?.author?.name || c?.author?.login || ''),
      subject: String(c?.commit?.message || '').split(/\r?\n/)[0].trim(),
    }));
  return { aheadBy, commits };
}

async function fetchGitHubCompare(repoUrl, pinnedSha, latestSha, limit = 5) {
  const slug = parseGitHubSlug(repoUrl);
  if (!slug || !pinnedSha || !latestSha) return null;
  const compareUrl = `https://github.com/${slug}/compare/${pinnedSha.slice(0, 7)}...${latestSha.slice(0, 7)}`;
  if (typeof fetch !== 'function') {
    return { aheadBy: null, commits: [], compareUrl };
  }
  const headers = {
    Accept: 'application/vnd.github+json',
    'User-Agent': 'Aetheria-Upstream-Watch',
  };
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (token) headers.Authorization = `Bearer ${token}`;
  try {
    const res = await fetch(
      `https://api.github.com/repos/${slug}/compare/${pinnedSha}...${latestSha}`,
      { headers, signal: AbortSignal.timeout(10000) }
    );
    if (!res.ok) {
      return { aheadBy: null, commits: [], compareUrl, commitFetchError: `HTTP ${res.status}` };
    }
    const parsed = parseGitHubCompareResponse(await res.json(), limit);
    return { ...parsed, compareUrl };
  } catch (err) {
    return {
      aheadBy: null,
      commits: [],
      compareUrl,
      commitFetchError: err instanceof Error ? err.message : String(err),
    };
  }
}

async function runWatch(sources, { includeCommits = true } = {}) {
  const results = [];
  for (const src of sources) {
    const res = spawnSync(
      'git',
      ['ls-remote', '--heads', '--tags', src.repo, `refs/heads/${src.branch}`, 'refs/tags/*'],
      { cwd: REPO_ROOT, encoding: 'utf8', timeout: 30000 }
    );
    if (res.status !== 0) {
      results.push({
        id: src.id,
        repo: src.repo,
        branch: src.branch,
        pinnedSha: src.pinnedSha,
        latestSha: null,
        latestTag: null,
        status: 'error',
        error: (res.stderr || `exit ${res.status}`).trim(),
      });
      continue;
    }
    const parsed = parseLsRemoteOutput(res.stdout, src.branch);
    const upToDate = parsed.latestSha === src.pinnedSha;
    results.push({
      id: src.id,
      repo: src.repo,
      branch: src.branch,
      pinnedSha: src.pinnedSha,
      latestSha: parsed.latestSha,
      latestTag: parsed.latestTag,
      status: !parsed.latestSha ? 'branch-missing' : upToDate ? 'up-to-date' : 'behind',
    });
  }

  if (includeCommits) {
    await Promise.all(
      results
        .filter((r) => r.status === 'behind' && r.latestSha)
        .map(async (r) => {
          const info = await fetchGitHubCompare(r.repo, r.pinnedSha, r.latestSha);
          if (!info) return;
          r.aheadBy = info.aheadBy;
          r.newCommits = info.commits;
          r.compareUrl = info.compareUrl;
          if (info.commitFetchError) r.commitFetchError = info.commitFetchError;
        })
    );
  }
  return results;
}

function resolveSourceClone(src, opts) {
  if (opts.src) {
    const resolved = path.resolve(REPO_ROOT, opts.src);
    if (!fs.existsSync(path.join(resolved, '.git'))) {
      throw new Error(`--src is not a git repo: ${resolved}`);
    }
    return resolved;
  }
  const preferred = src.cacheDir
    ? path.join(REPO_ROOT, src.cacheDir)
    : path.join(REPO_ROOT, '.cache', 'upstream', src.id);
  const alt = path.join(REPO_ROOT, '.cache', 'upstream', src.id);
  const repoDir = fs.existsSync(path.join(preferred, '.git')) ? preferred : alt;

  if (opts.fetch) {
    if (!fs.existsSync(path.join(repoDir, '.git'))) {
      fs.mkdirSync(path.dirname(repoDir), { recursive: true });
      execFileSync('git', ['clone', '--no-checkout', src.repo, repoDir], { stdio: 'inherit' });
    } else {
      execFileSync('git', ['-C', repoDir, 'remote', 'set-url', 'origin', src.repo], { stdio: 'pipe' });
      execFileSync('git', ['-C', repoDir, 'fetch', 'origin', '--tags', '--prune'], { stdio: 'inherit' });
    }
    return repoDir;
  }
  return fs.existsSync(path.join(repoDir, '.git')) ? repoDir : null;
}

function runCompare(sources, opts, scultaLock, formaLock) {
  const reports = [];
  for (const src of sources) {
    const cloneDir = resolveSourceClone(src, opts);
    if (!cloneDir) {
      reports.push({
        id: src.id,
        status: 'no-local-cache',
        hint: `Run with --fetch or pass --src <clone> for ${src.id}`,
      });
      continue;
    }

    const targetRef = opts.target || `origin/${src.branch}`;
    const targetShaRes = spawnSync('git', ['-C', cloneDir, 'rev-parse', targetRef], { encoding: 'utf8' });
    if (targetShaRes.status !== 0) {
      reports.push({
        id: src.id,
        status: 'ref-missing',
        targetRef,
        error: targetShaRes.stderr.trim(),
      });
      continue;
    }
    const targetSha = targetShaRes.stdout.trim();
    if (targetSha === src.pinnedSha) {
      reports.push({
        id: src.id,
        pinnedSha: src.pinnedSha,
        targetSha,
        commitsBehind: 0,
        status: 'up-to-date',
      });
      continue;
    }

    const logOut = execFileSync(
      'git',
      ['-C', cloneDir, 'log', '--format=%h\t%s', `${src.pinnedSha}..${targetSha}`],
      { encoding: 'utf8' }
    );
    const commits = logOut
      .split(/\r?\n/)
      .filter(Boolean)
      .map((l) => {
        const idx = l.indexOf('\t');
        return { sha: l.slice(0, idx), subject: l.slice(idx + 1) };
      });

    const diffOut = execFileSync(
      'git',
      ['-C', cloneDir, 'diff', '--name-status', '--find-renames', `${src.pinnedSha}..${targetSha}`],
      { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 }
    );
    const diffEntries = parseGitNameStatus(diffOut);

    const relevanceCounts = { relevant: 0, 'non-vendored': 0, other: 0 };
    const apiOrDepSignals = [];
    for (const d of diffEntries) {
      const rel = classifyRelevance(d.path, src);
      relevanceCounts[rel]++;
      if (rel === 'relevant' && isDependencyOrApiSignal(d.path)) {
        apiOrDepSignals.push(d.path);
      }
    }

    const entry = {
      id: src.id,
      repo: src.repo,
      pinnedSha: src.pinnedSha,
      targetSha,
      commitsBehind: commits.length,
      recentCommits: commits.slice(0, 15),
      diffFilesTotal: diffEntries.length,
      relevanceCounts,
      apiOrDepSignals: Array.from(new Set(apiOrDepSignals)),
      status: 'behind',
    };

    // Semantic Rust public API diff across changed relevant .rs files (capped to 40 files)
    const semanticSummary = { filesChecked: 0, added: [], removed: [], signatureChanged: [] };
    const relevantRs = diffEntries
      .filter((d) => classifyRelevance(d.path, src) === 'relevant' && d.path.endsWith('.rs'))
      .slice(0, 40);
    for (const d of relevantRs) {
      const oldPath = d.oldPath || d.path;
      const oldText = d.status === 'A' ? '' : (readGitFileAtRef(cloneDir, src.pinnedSha, oldPath) || '');
      const newText = d.status === 'D' ? '' : (readGitFileAtRef(cloneDir, targetSha, d.path) || '');
      const diff = diffRustPublicApi(oldText, newText);
      semanticSummary.filesChecked++;
      for (const a of diff.added) semanticSummary.added.push({ file: d.path, ...a });
      for (const r of diff.removed) semanticSummary.removed.push({ file: d.path, ...r });
      for (const sc of diff.signatureChanged) semanticSummary.signatureChanged.push({ file: d.path, ...sc });
    }
    entry.semanticApiDiff = {
      filesChecked: semanticSummary.filesChecked,
      addedCount: semanticSummary.added.length,
      removedCount: semanticSummary.removed.length,
      signatureChangedCount: semanticSummary.signatureChanged.length,
      added: semanticSummary.added.slice(0, 25),
      removed: semanticSummary.removed.slice(0, 25),
      signatureChanged: semanticSummary.signatureChanged.slice(0, 25),
    };

    if (src.id === 'sculta') {
      entry.scultaClassification = classifyScultaDiff(diffEntries, scultaLock, formaLock);
      entry.patchCompatibility = checkScultaPatchCompatibility(
        cloneDir,
        targetSha,
        entry.scultaClassification.conflicts,
        REPO_ROOT
      );
    }

    reports.push(entry);
  }
  return reports;
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const output = {
    mode: 'dry-run',
    generatedAt: new Date().toISOString(),
  };

  let exitCode = 0;

  if (opts.validate) {
    const val = validateManifests(REPO_ROOT);
    let formaSyncOk = true;
    let formaSyncOut = '';
    if (!opts.skipFormaSync) {
      const res = spawnSync(process.execPath, [path.join(REPO_ROOT, 'scripts', 'forma-sync.mjs'), '--check'], {
        cwd: REPO_ROOT,
        encoding: 'utf8',
      });
      formaSyncOk = res.status === 0;
      formaSyncOut = (res.stdout || res.stderr || '').trim();
      if (!formaSyncOk) {
        val.ok = false;
        val.errors.push(`forma-sync --check failed: ${formaSyncOut}`);
      }
    }
    output.validate = { ...val, formaSyncOk, formaSyncOut };
    if (!val.ok) exitCode = 1;
  }

  const upstreamLock = loadJson(UPSTREAM_LOCK_PATH);
  const scultaLock = loadJson(SCULTA_LOCK_PATH);
  const formaLock = loadJson(FORMA_LOCK_PATH);

  const selectedSources = opts.repo
    ? upstreamLock.sources.filter((s) => s.id === opts.repo)
    : upstreamLock.sources;

  if (opts.repo && selectedSources.length === 0) {
    throw new Error(`Unknown --repo "${opts.repo}". Known: ${upstreamLock.sources.map((s) => s.id).join(', ')}`);
  }

  if (opts.watch) {
    const watchResults = await runWatch(selectedSources, { includeCommits: opts.includeCommits });
    output.watch = watchResults;
    if (watchResults.some((r) => r.status === 'error' || r.status === 'branch-missing')) {
      exitCode = 1;
    }
    if (opts.failOnDrift && watchResults.some((r) => r.status === 'behind')) {
      exitCode = 1;
    }
  }

  if (opts.compare) {
    output.compare = runCompare(selectedSources, opts, scultaLock, formaLock);
  }

  if (opts.out) {
    const outPath = path.resolve(REPO_ROOT, opts.out);
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(output, null, 2) + '\n', 'utf8');
  }

  if (opts.json) {
    console.log(JSON.stringify(output, null, 2));
  } else {
    if (output.validate) {
      if (output.validate.ok) {
        console.log(
          `validate OK: sources=${output.validate.summary.sourcesCount} (${output.validate.summary.sourceIds.join(', ')}) | ${output.validate.formaSyncOut || 'forma-sync skipped'}`
        );
      } else {
        console.error(`validate FAILED (${output.validate.errors.length}):`);
        for (const e of output.validate.errors) console.error(`  - ${e}`);
      }
    }
    if (output.watch) {
      for (const w of output.watch) {
        if (opts.onlyNew && w.status === 'up-to-date') continue;
        const pin7 = w.pinnedSha.slice(0, 7);
        const lat7 = w.latestSha ? w.latestSha.slice(0, 7) : 'n/a';
        const tag = w.latestTag ? ` tag=${w.latestTag}` : '';
        if (w.status === 'behind') {
          const countLabel = typeof w.aheadBy === 'number' ? `+${w.aheadBy} commit` : 'commit baru';
          console.log(
            `watch [${w.id}] NEW (${countLabel}): ${pin7} -> ${lat7} (${w.branch})${tag}`
          );
          if (w.compareUrl) console.log(`  compare: ${w.compareUrl}`);
          for (const c of w.newCommits || []) {
            const who = c.author ? ` [@${c.author}]` : '';
            console.log(`  - ${c.sha} (${c.date || 'n/a'}) ${c.subject}${who}`);
          }
          if (typeof w.aheadBy === 'number' && Array.isArray(w.newCommits) && w.aheadBy > w.newCommits.length) {
            console.log(`  ... (+${w.aheadBy - w.newCommits.length} commit lainnya)`);
          }
          if (w.commitFetchError) {
            console.log(`  (info commit API: ${w.commitFetchError})`);
          }
        } else {
          console.log(`watch [${w.id}] ${w.status}: pin=${pin7} latest=${lat7}${tag}${w.error ? ` err=${w.error}` : ''}`);
        }
      }
      if (opts.onlyNew) {
        const upToDateCount = output.watch.filter((w) => w.status === 'up-to-date').length;
        if (upToDateCount > 0) {
          console.log(`watch: ${upToDateCount} repo lainnya up-to-date.`);
        }
      }
    }
    if (output.compare) {
      for (const c of output.compare) {
        if (c.status === 'behind') {
          const sc = c.scultaClassification
            ? ` conflicts=${c.scultaClassification.conflicts.length} changed=${c.scultaClassification.upstreamChanged.length} new=${c.scultaClassification.newUpstream.length} missing=${c.scultaClassification.missingUpstream.length} overlays=${c.scultaClassification.overlayPreservedCount} renames=${c.scultaClassification.renames.length}`
            : '';
          const sem = c.semanticApiDiff
            ? ` api(+${c.semanticApiDiff.addedCount}/-${c.semanticApiDiff.removedCount}/~${c.semanticApiDiff.signatureChangedCount})`
            : '';
          const pc = c.patchCompatibility
            ? ` patchDryRun(clean=${c.patchCompatibility.cleanApply.length}/conflict=${c.patchCompatibility.patchConflicts.length})`
            : '';
          console.log(
            `compare [${c.id}] behind=${c.commitsBehind} files=${c.diffFilesTotal} relevant=${c.relevanceCounts.relevant} ignored=${c.relevanceCounts['non-vendored']}${sc}${sem}${pc}`
          );
        } else {
          console.log(`compare [${c.id}] ${c.status}${c.hint ? `: ${c.hint}` : ''}`);
        }
      }
    }
  }

  process.exit(exitCode);
}

function normalizePathForCompare(p) {
  let resolved = path.resolve(p);
  try {
    resolved = fs.realpathSync.native(resolved);
  } catch {
    // Keep path.resolve fallback if path cannot be realpath'd
  }
  return process.platform === 'win32' ? resolved.toLowerCase() : resolved;
}

const isEntry = Boolean(
  process.argv[1] && normalizePathForCompare(process.argv[1]) === normalizePathForCompare(__filename)
);
if (isEntry) {
  main().catch((err) => {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  });
}
