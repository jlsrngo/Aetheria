import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  REPO_ROOT,
  SCULTA_LOCK_PATH,
  loadJson,
  parseArgs,
  validateManifests,
  parseLsRemoteOutput,
  parseGitHubSlug,
  parseGitHubCompareResponse,
  classifyRelevance,
  mapUpstreamPathToLocal,
  parseGitNameStatus,
  classifyScultaDiff,
  extractRustPublicApi,
  diffRustPublicApi,
  normalizeScultaText,
  checkScultaPatchCompatibility,
} from './upstream-manager.mjs';

test('validateManifests passes on repository manifests and pins', () => {
  const res = validateManifests(REPO_ROOT);
  assert.equal(res.ok, true, `Validation errors: ${res.errors.join('; ')}`);
  assert.ok(res.summary.sourcesCount >= 6);
  assert.deepEqual(res.summary.sourceIds, [
    'sculta',
    'hullyeah',
    'bonedry',
    'jolteon',
    'texturecraft',
    'tinyNeDO',
    'joltphysics',
    'loverocks',
  ]);
});

test('parseLsRemoteOutput extracts branch SHA and latest tag', () => {
  const sample = [
    '48d3a9879a6b3662c47b7647edee0e91d1ef3d6c\trefs/tags/v0.4.6',
    '48d3a9879a6b3662c47b7647edee0e91d1ef3d6c\trefs/tags/v0.4.6^{}',
    'badf9bafecaca4e6afd0f90ede0dd746c71b9022\trefs/heads/main',
  ].join('\n');
  const parsed = parseLsRemoteOutput(sample, 'main');
  assert.equal(parsed.latestSha, 'badf9bafecaca4e6afd0f90ede0dd746c71b9022');
  assert.equal(parsed.latestTag, 'v0.4.6');
  assert.equal(parsed.tagCount, 1);
});

test('classifyRelevance distinguishes vendored vs non-vendored vs other paths', () => {
  const src = {
    relevantUpstreamPrefixes: ['crates/sculta-core/', 'crates/sculta-wasm/'],
    ignoredUpstreamPrefixes: ['crates/sculta-cli/', 'crates/sculta-mcp/'],
  };
  assert.equal(classifyRelevance('crates/sculta-core/src/scene.rs', src), 'relevant');
  assert.equal(classifyRelevance('crates/sculta-cli/src/main.rs', src), 'non-vendored');
  assert.equal(classifyRelevance('README.md', src), 'other');
});

test('mapUpstreamPathToLocal maps both forma-* and renamed sculta-* paths', () => {
  const scultaLock = loadJson(SCULTA_LOCK_PATH);
  assert.deepEqual(mapUpstreamPathToLocal('crates/forma-core/src/scene.rs', scultaLock), {
    crate: 'forma-core',
    relPath: 'src/scene.rs',
  });
  assert.deepEqual(mapUpstreamPathToLocal('crates/sculta-core/src/scene.rs', scultaLock), {
    crate: 'forma-core',
    relPath: 'src/scene.rs',
  });
  assert.deepEqual(mapUpstreamPathToLocal('crates/sculta-wasm/src/lib.rs', scultaLock), {
    crate: 'forma-wasm',
    relPath: 'src/lib.rs',
  });
  assert.equal(mapUpstreamPathToLocal('crates/sculta-mcp/src/main.rs', scultaLock), null);
});

test('classifyScultaDiff detects conflicts, upstream-changed, new, missing, renames, and preserves overlays', () => {
  const scultaLock = loadJson(SCULTA_LOCK_PATH);
  const fakeFormaLock = {
    crates: {
      'forma-core': {
        files: {
          'src/scene.rs': { status: 'patched', reason: 'Local BVH cache' },
          'src/math.rs': { status: 'identical' },
          'src/old.rs': { status: 'identical' },
          'src/enhanced/mod.rs': { status: 'overlay' },
        },
      },
    },
  };

  const diffText = [
    'R082\tcrates/forma-core/src/scene.rs\tcrates/sculta-core/src/scene.rs',
    'M\tcrates/sculta-core/src/math.rs',
    'A\tcrates/sculta-core/src/export_opts.rs',
    'D\tcrates/forma-core/src/old.rs',
    'D\tcrates/forma-core/src/enhanced/mod.rs',
  ].join('\n');

  const parsed = parseGitNameStatus(diffText);
  const result = classifyScultaDiff(parsed, scultaLock, fakeFormaLock);

  assert.equal(result.conflicts.length, 1);
  assert.equal(result.conflicts[0].relPath, 'src/scene.rs');
  assert.equal(result.upstreamChanged.length, 1);
  assert.equal(result.upstreamChanged[0].relPath, 'src/math.rs');
  assert.equal(result.newUpstream.length, 1);
  assert.equal(result.newUpstream[0].relPath, 'src/export_opts.rs');
  assert.equal(result.missingUpstream.length, 1);
  assert.equal(result.missingUpstream[0].relPath, 'src/old.rs');
  assert.equal(result.renames.length, 1);
  assert.equal(result.overlayPreservedCount, 1);
});

test('parseGitHubSlug and parseGitHubCompareResponse format latest commits cleanly', () => {
  assert.equal(parseGitHubSlug('https://github.com/wrong-nebula/sculta.git'), 'wrong-nebula/sculta');
  assert.equal(parseGitHubSlug('https://github.com/storytold/texturecraft'), 'storytold/texturecraft');
  assert.equal(parseGitHubSlug('https://gitlab.com/other/repo.git'), null);

  const parsed = parseGitHubCompareResponse(
    {
      ahead_by: 3,
      commits: [
        { sha: '1111111aaaa', commit: { message: 'first\nbody', author: { date: '2026-12-01T00:00:00Z', name: 'A' } } },
        { sha: '2222222bbbb', commit: { message: 'second', author: { date: '2026-12-02T00:00:00Z', name: 'B' } } },
        { sha: '3333333cccc', commit: { message: 'third', author: { date: '2026-12-03T00:00:00Z', name: 'C' } } },
      ],
    },
    2
  );
  assert.equal(parsed.aheadBy, 3);
  assert.equal(parsed.commits.length, 2);
  assert.deepEqual(parsed.commits[0], {
    sha: '3333333',
    date: '2026-12-03',
    author: 'C',
    subject: 'third',
  });
  assert.equal(parsed.commits[1].sha, '2222222');
});

test('parseLsRemoteOutput orders semver tags numerically rather than ASCII', () => {
  const sample = [
    '1111111111111111111111111111111111111111\trefs/tags/v0.10.0-rc1',
    '2222222222222222222222222222222222222222\trefs/tags/v0.10.0',
    '3333333333333333333333333333333333333333\trefs/tags/v0.9.0',
    '4444444444444444444444444444444444444444\trefs/tags/z-experimental',
    '5555555555555555555555555555555555555555\trefs/heads/main',
  ].join('\n');
  const parsed = parseLsRemoteOutput(sample, 'main');
  assert.equal(parsed.latestTag, 'v0.10.0');
  assert.equal(parsed.tagCount, 4);
});

test('parseArgs rejects missing flag values and --src without --repo', () => {
  assert.throws(() => parseArgs(['--repo']), /Missing value for --repo/);
  assert.throws(() => parseArgs(['--repo', '--watch']), /Missing value for --repo/);
  assert.throws(() => parseArgs(['--out']), /Missing value for --out/);
  assert.throws(() => parseArgs(['--compare', '--src', '.cache/foo']), /--src requires --repo/);
});

test('CLI entrypoint executes main() when invoked via workspace/symlink path', () => {
  const res = spawnSync(process.execPath, ['scripts/upstream-manager.mjs', '--validate'], {
    cwd: process.cwd(),
    encoding: 'utf8',
  });
  assert.equal(res.status, 0, `stderr=${res.stderr}`);
  assert.match(res.stdout, /validate OK: sources=8/);
});

test('extractRustPublicApi and diffRustPublicApi detect added, removed, and changed signatures', () => {
  const oldSrc = `
    // pub fn commented_out() {}
    pub const THREAD_MAX: usize = 128;
    pub struct Mesh { pub verts: Vec<f64> }
    pub fn make_torus(major: f64, minor: f64, segs: usize) -> Mesh { todo!() }
    pub fn legacy_helper() {}
  `;
  const newSrc = `
    pub const THREAD_MAX: usize = 2048;
    pub struct Mesh { pub verts: Vec<f64> }
    pub fn make_torus(
      major: f64,
      minor: f64,
      segs: usize,
      rings: usize,
    ) -> Mesh { todo!() }
    pub fn thread_ring_count(turns: f64) -> usize { 8 }
  `;
  const diff = diffRustPublicApi(oldSrc, newSrc);
  assert.equal(diff.added.length, 1);
  assert.equal(diff.added[0].item, 'fn thread_ring_count');
  assert.equal(diff.removed.length, 1);
  assert.equal(diff.removed[0].item, 'fn legacy_helper');
  assert.equal(diff.signatureChanged.length, 2);
  const changedNames = diff.signatureChanged.map((c) => c.item).sort();
  assert.deepEqual(changedNames, ['const THREAD_MAX', 'fn make_torus']);
});

test('normalizeScultaText rewrites sculta crate and wasm symbols consistently', () => {
  const src = 'use sculta_core::PolyMesh;\n#[no_mangle] pub extern "C" fn sculta_session_eval() {}';
  const out = normalizeScultaText(src, 'forma-wasm', 'src/lib.rs');
  assert.match(out, /use forma_core::PolyMesh;/);
  assert.match(out, /fn forma_session_eval\(\)/);
});

test('checkScultaPatchCompatibility handles empty conflict lists cleanly', () => {
  const res = checkScultaPatchCompatibility(REPO_ROOT, 'HEAD', [], REPO_ROOT);
  assert.equal(res.checked, 0);
  assert.deepEqual(res.cleanApply, []);
  assert.deepEqual(res.patchConflicts, []);
});
