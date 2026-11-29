#!/usr/bin/env node
/**
 * Pulls the separated motion/style skills pack from GitHub into `.aetheria/skills/`
 * without tracking those skills in the main AetheriaNexus repository.
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const DEFAULT_SKILLS_REPO = "https://github.com/jlsrngo/aetheria-skills-apps.git";

const args = process.argv.slice(2);
const repoArgIdx = args.indexOf("--repo");
const repoUrl =
  (repoArgIdx >= 0 && args[repoArgIdx + 1]) ||
  process.env.AETHERIA_SKILLS_REPO ||
  DEFAULT_SKILLS_REPO;
const forceRefresh = args.includes("--force");
const skillsDir = path.join(REPO_ROOT, ".aetheria", "skills");

function runGit(gitArgs, cwd = REPO_ROOT) {
  execFileSync("git", gitArgs, { cwd, stdio: "inherit" });
}

if (fs.existsSync(path.join(skillsDir, ".git"))) {
  console.log(`[skills:pull] Updating existing skills checkout in ${skillsDir}...`);
  runGit(["-C", skillsDir, "pull", "--ff-only", "origin", "main"]);
  process.exit(0);
}

if (fs.existsSync(skillsDir)) {
  const entries = fs.readdirSync(skillsDir);
  if (entries.length > 0 && !forceRefresh) {
    console.error(
      `[skills:pull] '${skillsDir}' already exists and is not a git clone. Pass --force to replace it with ${repoUrl}.`
    );
    process.exit(1);
  }
  fs.rmSync(skillsDir, { recursive: true, force: true });
}

fs.mkdirSync(path.dirname(skillsDir), { recursive: true });
console.log(`[skills:pull] Cloning ${repoUrl} -> ${skillsDir}...`);
runGit(["clone", "--depth", "1", repoUrl, skillsDir]);
console.log("[skills:pull] Done.");
