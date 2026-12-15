# HEAD Audit Methodology & Gate Verification Guide

**Document type:** Governance & read-only engineering audit methodology  
**Status:** Active  
**Owner:** Core Architecture, QA & Subsystem Maintainers  

---

## 1. Purpose

This document defines Aetheria’s canonical **read-only HEAD audit methodology** for catching defects that slip past a "green build": behavioral regressions, silently vacated source-scanning guards, ignored parameters (stubbed or pseudo-features), disconnected modules, unverifiable parity claims, and CI/local gates that fail to fail when invariants break.

An audit executed under this guide targets the latest `HEAD` and produces **exactly one report file** at:

```text
docs/audit/AUDIT-HEAD-<sha>.md
```

**Read-only guarantee:** Do not modify repository source code, existing `docs/*.md` contracts, test fixtures, or configuration files during an audit. Only the single report file `docs/audit/AUDIT-HEAD-<sha>.md` may be created in the workspace.

---

## 2. General Rules & Isolation Constraints

1. **Evidence labels (mandatory on every claim):**
   - `[observed]` (`[terukur]`) — directly executed with recorded command and numerical/console output.
   - `[read]` (`[dibaca]`) — directly inspected in code (`<path>:<line>`).
   - `[estimated]` (`[perkiraan]`) — reasoned estimate when direct measurement is not possible.
   - `unverified` (`tidak terverifikasi`) — explicitly declared when skipped or blocked; never guess results that can be executed.
2. **Scratch-copy experimentation only:** Run all destructive probes, module-disconnection checks, and "gate-can-fail" mutation tests inside an isolated scratch export (`git archive HEAD | tar -x -C <scratch-dir>`), never in the active working tree.
3. **Cargo execution hygiene (aligned with [AGENTS.md](../AGENTS.md)):**
   - Never run two Cargo commands concurrently.
   - Use an isolated `CARGO_TARGET_DIR` inside the scratch workspace for scratch experiments.
   - Never use `--release` for audit or gate verification.
   - Always begin Rust verification with `cargo check --workspace --tests`.
4. **Failure classification:** Separate every test or check failure into **environment** (missing GPU adapter, Windows-specific path on Linux, external unbundled fixture) vs **real defect**:
   - **GPU failures:** Re-run on an available GPU adapter (Windows hardware GPU, or Vulkan software `lavapipe` on Linux).
   - **Real failures:** Reproduce with a single deterministic command and trace root cause in Stage 9.
5. **Incremental reporting:** Append verified findings to `docs/audit/AUDIT-HEAD-<sha>.md` at the completion of each stage rather than buffering everything until the end.

---

## 3. Ten-Stage Audit Procedure

### Stage 1 — Change Map & Codebase Footprint

1. Sync and record commit range without rewriting history:
   ```bash
   git fetch && git pull --ff-only
   ```
   Record previous baseline `HEAD` → current `HEAD`, `git rev-list --count A..B`, `git diff --shortstat A..B`, and the list of non-merge commits.
2. Measure Rust LOC per crate (`core/<crate>`), workspace total, and list all `.rs` files `>= 1,500` lines and `>= 2,000` lines (per the module decomposition threshold in [ARCHITECTURE.md](ARCHITECTURE.md)). Compare against the previous audit baseline.
3. List all modified non-Rust files (`Cargo.toml`, `scripts/*`, `docs/*`, root audit/status reports).

---

### Stage 2 — Pure-Move Refactor Verification

For every commit classified as a refactor or module split:

1. Extract pre- and post-commit contents of all touched `.rs` files without rename detection:
   ```bash
   git diff-tree --no-renames --name-status -r <commit>
   git show <commit>^:<path>
   git show <commit>:<path>
   ```
2. Strip `use` imports, `mod <name>;` declarations, comments, and trailing/separator commas, then compare the **token multiset** (identifiers, literals, punctuation) before vs. after.
   - **Expected structural deltas:** visibility adjustments (`pub(crate)` / `pub(super)`), `impl X { ... }` wrappers, and path qualification (`super::` → `crate::...`).
   - **Unexpected deltas:** indicate silent logic changes hidden inside a split — inspect the exact diff. (Line-based diffs alone are insufficient because `cargo fmt` reflows lines; token comparison catches logic drift across reformatted splits.)
   - Handle delete-and-recreate moves explicitly by avoiding rename heuristics.
3. Run structural split hygiene checks:
   - Exact `#[test]` / `#[tokio::test]` count per crate before vs. after (`git grep -hI -E '^\s*#\[(test|tokio::test)'`).
   - Zero orphan `.rs` files (files not wired via `mod` or `include!`).
   - Count newly introduced wildcard imports (`use ...::*;`).
   - Flag any newly created dump files (`util.rs`, `helpers.rs`, `common.rs`, `prelude.rs`) violating [ARCHITECTURE.md](ARCHITECTURE.md) §3.

---

### Stage 3 — Workspace Build, Crate Test Runs & Environment Triage

1. Run `cargo check --workspace --tests` and record all errors plus **every unique compiler warning**.
2. Run `cargo test -p <crate> --no-fail-fast` **sequentially, one crate at a time**, saving per-crate logs and summarizing `passed / failed / ignored`.
   - **Linux headless prerequisites:** GTK/WebKit system packages for `studio-host` / `src-tauri` (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`, `libjavascriptcoregtk-4.1-dev`, `libxdo-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`) and Vulkan software fallback (`mesa-vulkan-drivers`, `libvulkan1`) for GPU tests.
3. Classify every failure (`environment` vs `real`) and preserve full panic messages and backtraces.
4. Inventory ignored and environment-gated tests per crate:
   ```bash
   git grep -nI 'AETHERIA_[A-Z_]*\(FIXTURE\|GOLDEN\)'
   ```
   Tests that remain `#[ignore]` or skipped when an env var is unset **enforce nothing in CI** — explicitly report what invariant or parity claim is unguarded (e.g., golden Blender tests without committed fixtures).

---

### Stage 4 — Compiler Warnings as Defect Signals

From Stage 3 warnings, inspect code around:
- `field X is never read`
- `unused variable` in `match` arms or destructuring
- `function is never used`
- `type is more private than the item`
- `comparison is useless due to type limits`

For each site, verify whether an API accepts configuration parameters that it silently drops (a "pseudo-feature"). Also scan for ignored variant fields missed by rustc:

```bash
git grep -nE '\b(model|mode|kind|method|space|samples|quality|filter|interp\w*): _[ ,}]'
```

Cross-check every match against parity documentation and claims ("option A/B/C accepted, but always computes A").

---

### Stage 5 — Source-Scanning Guards & Architecture Invariants

Locate all tests and scripts that read or scan `.rs` sources:

```bash
git grep -nE "read_to_string\(.*\.rs|read_dir|include_str!\(.*\.rs"
```

Verify whether each guard still genuinely guards:
1. Does the target path still exist?
2. Is `read_dir` recursive, or did a concern-folder refactor leave the guard scanning only top-level `src/*.rs` (passing vacuously on zero files)?
3. Do negative assertions (`!content.contains(...)`) pass trivially because a monolithic file was split into a facade? Ensure guards walk the entire module directory.
4. Do guards that slice source text at the first `#[cfg(test)]` break when `#[cfg(test)] mod tests;` appears mid-file?
5. Execute every guard and record red failures with root cause (architecture violation vs. stale/overly rigid guard).

Also grep enforceable rules from [AGENTS.md](../AGENTS.md) and [ARCHITECTURE.md](ARCHITECTURE.md) (e.g., `Scene::new()` restricted to `core/scene-core/src/bridges/forma_bridge.rs`; `scene-core` free of `llm-runtime` or `axum` dependencies) and report violations.

---

### Stage 6 — Disconnected Code & Cross-Backend Consistency

1. **Module reachability lower-bound check (in scratch):** For large candidate modules, comment out `mod X;` and `pub use ...X...;` and run `cargo check -p <crate>` (library target), restoring modules demanded by the compiler until green, then repeat with `--tests`. Any candidate module whose removal compiles cleanly is disconnected from production (and/or tests). Test one candidate per crate at a time.
2. **Four-entrypoint wiring audit:** Verify that every major user-facing feature connects through all four authoritative layers described in [RUNTIME-AUTHORITY.md](RUNTIME-AUTHORITY.md):
   - Runtime evaluation/export (`UnifiedScene` in `core/scene-core`)
   - LLM tool catalog (`core/llm-runtime/src/tool/catalog.rs`)
   - Host HTTP/IPC routes (`core/studio-host`)
   - Studio frontend (`apps/src`)
   Flag capabilities that exist only in unit tests without production callers.
3. **Cross-backend consistency:** Identify features implemented in `core/render-cpu` where `core/render-gpu` silently ignores them or diverges (e.g., shader nodes, GP styles, compositor FX), and vice versa. Confirm mismatches surface as explicit errors rather than silent divergence.
4. **Dead-code & stub census:** Count newly added `#[allow(dead_code)]` / `#[expect(dead_code)]` attributes and runtime stubs (`todo!`, `unimplemented!`, `"not implemented"`) in production paths; distinguish honest explicit errors from silent fallbacks.

---

### Stage 7 — Reproducibility of Blender Parity Claims

1. For every test suite or status document claiming Blender parity:
   - Identify fixture provenance: generated by real Blender (`scripts/generate-blender-golden.py`, `benchmarks/gp_parity/generate_blender_gp_fixtures.py` with pinned Blender version recorded) vs. circular self-generated Aetheria expectations.
   - Verify whether golden assets exist in the repository.
   - Verify whether the parity test executes in the required gate or is `#[ignore]`.
2. Sample at least 3 headline percentage or `"N/N parity"` claims in root reports and cross-check directly against code (count enum variants, test cases, and inspect for silent fallbacks). Report all discrepancies.

---

### Stage 8 — File Hygiene, Documentation Links & Assertion Quality

1. **Encoding hygiene:**
   - UTF-8 BOM in Rust files: `git grep -lI $'\xef\xbb\xbf' -- '*.rs'`
   - Mojibake across all text files: `git grep -nI -E 'Â[²³°·×±µ§¼½¾]|â€|Ã[ƒ¶¼©¨§]'` (pay particular attention to strings emitted to logs, UI, or exports).
2. **Documentation path validity:** Extract all explicit `core/<crate>/src/...` paths from `docs/*.md`, [AGENTS.md](../AGENTS.md), and `README.md`, and check existence on disk (verify crate-relative paths manually).
3. **Vacuous assertions & testless checks:** Flag `#[test]` functions whose body lacks `assert*`, `unwrap`, `expect`, `?`, or `#[should_panic]`, or uses vacuous checks (e.g., `unsigned >= 0`, `assert!(true)`).

---

### Stage 9 — Root-Cause Tracing for Real Failures

For every real failure identified in Stage 3:
1. Write a minimal single-file probe test in the **scratch copy** that logs intermediate state values per step (for example, per-substep `y` trajectory revealing a `+6.6 m/s` jump on step 1).
2. Use `git log -S` or `git bisect` when needed to isolate the introducing commit.
3. Classify the root cause strictly as: **wrong implementation**, **stale test**, or **conflicting spec/rule**. Do not fix in place; document the root cause and fix direction.

---

### Stage 10 — Audit of `npm run test:fast` Gate Integrity

Verify that the pre-merge gate genuinely rejects regressions rather than merely reporting green:

1. **Inspect gate definitions:** Read `package.json` (`test:fast`, `test:changed`, `test:unit`, `test:engine`, `check:rs`), `scripts/fast-gate.mjs`, `scripts/gate-plan.mjs`, and `scripts/gate-plan.test.mjs`. Document each execution phase (Phase 1: `cargo test --workspace` ‖ `vite build`; Phase 2: `tsc -b` ‖ `vitest` ‖ `build:engine` → 2× social E2E ‖ visual regression) and explicitly list what is excluded.
2. **Dry-run routing checks:** Run:
   ```bash
   node scripts/fast-gate.mjs --dry-run
   node scripts/fast-gate.mjs --changed --dry-run --base <previous-sha>
   ```
   Confirm newly added crates/modules (e.g., `grease_pencil`, `compositor`, `sequencer`) map to their corresponding tests in `scripts/gate-plan.mjs`, and flag stale deleted/moved paths in `scripts/gate-plan.test.mjs`.
3. **Double full execution (clean working tree):** Run `npm ci` followed by `npm run test:fast` **twice**. Record duration, pass/fail status, and exit code per phase across both runs to detect flakiness.
4. **Mutation ("gate-can-fail") test (in scratch):** Inject one failing `assert!(false)` in a gated Rust crate, one TypeScript type error, and one Vitest failure. Verify `npm run test:fast` exits non-zero and identifies the failing phase. A gate that stays green is a **Critical** finding.
5. **Gap & bypass census:** Quantify live tests vs. `#[ignore]` tests, env-var-gated suites, workspace exclusions, E2E specs skipped when the native engine binary is absent, and OS-restricted tests.
6. **Staleness audit:** Check commit/report history for when the full gate last passed green on `main` and how many commits/lines `HEAD` has diverged since.
7. **Timing profile:** Record total runtime, slowest phase, and verify whether `--changed` measurably reduces cycle time without dropping relevant test coverage.

---

## 4. Standard Audit Report Format

Write all output to `docs/audit/AUDIT-HEAD-<sha>.md` using these four sections:

1. **Executive Summary:** Audited `HEAD` SHA and branch, per-crate test result table (`passed / failed / ignored`), and finding counts by severity (`Critical`, `High`, `Medium`, `Low`).
2. **Findings (ordered `Critical` → `Low`):** Each item uses the structured header **`ID | Title | Severity | Evidence Label`**, followed by:
   - What happens + exact reproduction evidence (command + output or `<path>:<line>`)
   - Root cause (`wrong code` / `stale test` / `conflicting rule` / `environment`)
   - Impact on core production flow (`assets -> animation -> SFX -> render`)
   - Recommended fix direction (without implementing it) + effort estimate (`S` / `M` / `L`)
3. **Audit of `npm run test:fast`:** Phase timing/status table, flakiness results across dual runs, mutation ("gate-can-fail") verification outcome, and coverage blind spots.
4. **Appendix:** Exact commands run with concise raw outputs, explicit list of `unverified` checks, and full source of any helper scripts used in scratch probes.

---

## 5. Mandatory Closing Report

Every audit run must end with the repository's closing summary format ([AGENTS.md](../AGENTS.md) §4):

```text
Status: Complete | Partially Complete | Blocked
Changed: <must be only docs/audit/AUDIT-HEAD-<sha>.md>
Verified: <commands run -> observed results>
E2E: <fast-gate / E2E status and commit> | not applicable — <reason>
Not verified: <what + reason> | none
Out-of-scope findings: <if any>
```
