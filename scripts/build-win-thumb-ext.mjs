import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

if (process.platform !== "win32") {
  process.exit(0);
}

const repoRoot = process.cwd();
const manifestPath = path.join(repoRoot, "src-tauri", "psd-thumb-ext", "Cargo.toml");
const builtDll = path.join(
  repoRoot,
  "src-tauri",
  "psd-thumb-ext",
  "target",
  "release",
  "prismview_psd_thumb.dll"
);
const outDir = path.join(repoRoot, "src-tauri", "resources");
const outDll = path.join(outDir, "prismview_psd_thumb.dll");

const env = { ...process.env };
const cargoBin = path.join(os.homedir(), ".cargo", "bin");
const currentPath = env.Path || env.PATH || "";
if (fs.existsSync(cargoBin) && !currentPath.toLowerCase().includes(cargoBin.toLowerCase())) {
  const nextPath = `${cargoBin};${currentPath}`;
  env.PATH = nextPath;
  env.Path = nextPath;
}

const cargoExe = fs.existsSync(path.join(cargoBin, "cargo.exe"))
  ? path.join(cargoBin, "cargo.exe")
  : "cargo";

console.log("[prismview] Building Windows Explorer PSD Thumbnail Provider DLL...");
const res = spawnSync(
  cargoExe,
  ["build", "--manifest-path", manifestPath, "--release"],
  { stdio: "inherit", env }
);

if (res.status !== 0) {
  process.exit(res.status ?? 1);
}

fs.mkdirSync(outDir, { recursive: true });
fs.copyFileSync(builtDll, outDll);
console.log("[prismview] Copied prismview_psd_thumb.dll ->", outDll);
