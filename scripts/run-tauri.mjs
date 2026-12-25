import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const isWin = process.platform === "win32";
const sep = isWin ? ";" : ":";
const cargoBin = path.join(os.homedir(), ".cargo", "bin");

const env = { ...process.env };
const currentPath = env.Path || env.PATH || "";
if (fs.existsSync(cargoBin) && !currentPath.toLowerCase().includes(cargoBin.toLowerCase())) {
  const nextPath = `${cargoBin}${sep}${currentPath}`;
  env.PATH = nextPath;
  if (isWin) env.Path = nextPath;
}

const args = process.argv.slice(2);
if (isWin && (args[0] === "dev" || args[0] === "build")) {
  const dllPath = path.join(process.cwd(), "src-tauri", "resources", "prismview_psd_thumb.dll");
  if (!fs.existsSync(dllPath)) {
    const buildRes = spawnSync(
      process.execPath,
      [path.join(process.cwd(), "scripts", "build-win-thumb-ext.mjs")],
      { stdio: "inherit", env }
    );
    if (buildRes.status !== 0) {
      process.exit(buildRes.status ?? 1);
    }
  }
}
const tauriBin = path.join(
  process.cwd(),
  "node_modules",
  ".bin",
  isWin ? "tauri.cmd" : "tauri"
);

const child = spawn(tauriBin, args, {
  stdio: "inherit",
  env,
  shell: isWin,
});

child.on("exit", (code) => {
  process.exit(code ?? 0);
});
