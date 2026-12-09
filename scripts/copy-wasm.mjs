import { copyFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const src = resolve(
  root,
  "target/wasm32-unknown-unknown/wasm-release/geometry_wasm.wasm",
);
const outDir = resolve(root, "apps/public/wasm");
const out = resolve(outDir, "geometry.wasm");
const legacyOut = resolve(outDir, "forma.wasm");

if (!existsSync(src)) {
  console.error(
    `[wasm] missing build artifact: ${src}\n` +
      `[wasm] run: cargo build -p geometry-wasm --target wasm32-unknown-unknown --profile wasm-release`,
  );
  process.exit(1);
}

mkdirSync(outDir, { recursive: true });
copyFileSync(src, out);
if (existsSync(legacyOut)) {
  rmSync(legacyOut, { force: true });
}
console.log(`[wasm] copied ${src} -> ${out}`);
