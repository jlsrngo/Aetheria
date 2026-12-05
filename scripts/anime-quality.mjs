import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const phase = process.argv.includes("--after") ? "after" : "before";
const repoRoot = path.resolve(import.meta.dirname, "..");

execFileSync(
  "cargo",
  ["run", "-p", "aetheria-engine", "--example", "anime_quality", "--", "--phase", phase],
  { cwd: repoRoot, stdio: "inherit" },
);

const reportPath = path.join(
  repoRoot,
  "benchmarks",
  "anime-quality",
  phase === "before" ? "baseline.json" : "report.json",
);
if (fs.existsSync(reportPath)) {
  const r = JSON.parse(fs.readFileSync(reportPath, "utf8"));
  console.log(`\n=== ANIME QUALITY SUMMARY (${phase}) | GPU=${r.gpuAvailable} ===`);
  for (const [k, v] of Object.entries(r.fixtures || {})) {
    console.log(
      `  ${k.padEnd(13)} | glb=${(v.glbBytes / 1024).toFixed(0)}KB | parts=${v.partCount} | mtoon=${v.mtoonExtensionMaterials}/${v.materialCount} | faceDecal=${v.hasFaceDecal} | jaw=${v.headJawRatio15?.toFixed(3) ?? "n/a"} | neck=${v.hasNeck} | ears=${v.hasEars} | previewMs=${v.preview3PanelMs.toFixed(0)}`,
    );
  }
}
