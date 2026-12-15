# Merge Queue / Auto-Merge Setup

This repo is set up so agent PRs can be queued and merged automatically once CI is green, without agents pushing directly to `main`.

## What is already in the repo

- `.github/workflows/ci.yml` triggers on `push`, `pull_request`, and `merge_group` (required for GitHub Merge Queue / merge_group-based queues).
- `.github/workflows/ci.yml` exposes a single required check: **`CI Final Gate`**. This is the check to gate merges on.
- `.mergify.yml` defines queue/automation rules (optional, for Mergify users).

## Option A — GitHub Merge Queue (native, but NOT available for this repo)

> Verified against GitHub Docs (Managing a merge queue): pull request merge queues are available only in public repositories owned by an **organization**, or private repositories owned by organizations using GitHub Enterprise Cloud. This repository is owned by a personal account (`jlsrngo`), so the "Require merge queue" option does not appear in either the ruleset or classic branch-protection UI (verified 2026-12-15). Upgrading a personal plan does not change this; the only native path would be transferring the repo to an organization. For this repo, use auto-merge + Option B (Mergify) instead.

### One-time GitHub setup (repo admin)

1. Go to **Settings → Branches → Branch protection rules** (or **Settings → Rules → Rulesets**) for `main`.
2. Enable:
   - **Require a pull request before merging** (recommended).
   - **Require status checks to pass before merging** and select **`CI Final Gate`**.
   - **Require branches to be up to date before merging** (or rely on merge queue's update behavior).
   - **Require merge queue** (this turns on GitHub Merge Queue).
3. (Recommended) Allow **Squash merge** only, to match the repo's linear history preference.
4. (Recommended) Enable **Allow auto-merge** in **Settings → General → Pull Requests**.

### Agent workflow

1. Push a branch and open a PR targeting `main`.
2. Mark the PR **Auto-merge** (squash). In the GitHub UI: PR page → "Enable auto-merge". Via CLI: `gh pr merge --auto --squash <PR>`.
3. GitHub adds the PR to the merge queue, tests it against the latest `main` (the `merge_group` CI run), and merges automatically when `CI Final Gate` passes.

That's it — no agent needs to coordinate manually.

## Option B — Mergify (richer automation)

Use this if you want label-driven queues, priorities (hotfix first), or auto-actions.

### One-time setup

1. Install the **Mergify GitHub App** on `jlsrngo/Aetheria`.
2. In GitHub branch protection/rulesets, require the **`CI Final Gate`** check (same as above).
3. Keep `.mergify.yml` at the repo root (already added).

### Agent workflow

- Open a PR targeting `main` and add the label **`agent-ready`** → Mergify queues it in the `default` queue.
- For urgent fixes, add the label **`hotfix`** → Mergify queues it in the high-priority `hotfix` queue.
- Add **`do-not-merge`** or **`work-in-progress`** to hold a PR back.

### Labels to create in GitHub

Create these labels once (Settings → Labels): `agent-ready`, `hotfix`, `do-not-merge`, `work-in-progress`, `ci-failing`.

## Option C — Bors-NG

Bors-NG is a self-hosted/hosted bot alternative. If you choose it:

1. Host or use a Bors-NG instance and add `bors.toml` with `status = ["CI Final Gate"]` and `timeout_sec`.
2. Require the `bors` check in branch protection.
3. Trigger with `bors r+` comments.

For this repo, native merge queue (Option A) is unavailable because it is personal-account-owned (see note above). The practical path is **Option B (Mergify)** plus GitHub auto-merge, gated on the existing `CI Final Gate` check. Revisit Option A only if the repo is transferred to an organization.

## Notes

- The only merge gate should be **`CI Final Gate`** (it already aggregates frontend, rust-tests, engine-build, browser-e2e, visual-regression, grease-pencil-blender-parity). Do not gate on individual jobs directly or the queue will become brittle when jobs are renamed.
- `cancel-in-progress: true` is scoped by ref (`ci-${{ github.ref }}`), so a merge-queue run (`gh-readonly-queue/...`) won't cancel a normal PR run and vice versa.
- Agents should never push directly to `main`; always go through a PR + the queue.
