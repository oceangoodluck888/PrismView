import { execFile, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const projectRoot = path.resolve(__dirname, "..");
const parentRoot = path.resolve(projectRoot, "..");

const dirArgIdx = process.argv.indexOf("--dir");
const psdDir =
  dirArgIdx >= 0 && process.argv[dirArgIdx + 1]
    ? path.resolve(process.argv[dirArgIdx + 1])
    : process.env.BENCH_PSD_DIR
      ? path.resolve(process.env.BENCH_PSD_DIR)
      : path.join(projectRoot, ".local-bench", "benchmark-100-psd");
const regen = process.argv.includes("--regen");
const psdCount = 100;
const psdWidth = 4000;
const psdHeight = 3000;
const layerPadMb = 4;

function locateOldDecoder() {
  const candidates = [
    path.join(parentRoot, "dist-electron", "psd-preview", "psd-decoder.exe"),
    path.join(parentRoot, "native", "psd-decoder", "bin", "x64", "Release", "psd-decoder.exe"),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

function runExeAsync(exe, args) {
  return new Promise((resolve, reject) => {
    execFile(exe, args, { windowsHide: true, maxBuffer: 4 * 1024 * 1024 }, (err, stdout, stderr) => {
      if (err) {
        reject(new Error(stderr || stdout || err.message));
      } else {
        resolve(stdout.trim());
      }
    });
  });
}

async function runPool(items, concurrency, worker) {
  let idx = 0;
  let ok = 0;
  let errCount = 0;
  const runners = Array.from({ length: concurrency }, async () => {
    while (idx < items.length) {
      const current = items[idx++];
      try {
        await worker(current, idx);
        ok++;
      } catch {
        errCount++;
      }
    }
  });
  await Promise.all(runners);
  return { ok, errCount };
}

async function benchOldDecoder(decoderPath, files, mode, concurrency) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), `old-imagetool-${mode}-c${concurrency}-`));
  const started = performance.now();
  const res = await runPool(files, concurrency, async (filePath, i) => {
    const outPath = path.join(tmpDir, `out_${i}.bmp`);
    if (mode === "thumb") {
      // Mirrors old electron/psd-preview-service.ts: info -> thumbnail (if 1036) else preview 256x256
      const infoRaw = await runExeAsync(decoderPath, ["info", filePath]);
      const info = JSON.parse(infoRaw);
      if (info?.thumbnail?.present) {
        await runExeAsync(decoderPath, ["thumbnail", filePath, outPath]);
      } else {
        await runExeAsync(decoderPath, ["preview", filePath, outPath, "256", "256"]);
      }
    } else {
      await runExeAsync(decoderPath, ["preview", filePath, outPath, "1920", "1920"]);
    }
  });
  const elapsedMs = Math.round(performance.now() - started);
  fs.rmSync(tmpDir, { recursive: true, force: true });
  return { elapsedMs, ...res };
}

function fmtSpeedup(oldMs, newMs) {
  if (!newMs || newMs <= 0) return "-";
  return `${(oldMs / newMs).toFixed(2)}x`;
}

function fmtAvg(ms, n) {
  return `${(ms / Math.max(1, n)).toFixed(1)} ms`;
}

function fmtThroughput(ms, n) {
  if (!ms || ms <= 0) return "-";
  return `${((n * 1000) / ms).toFixed(1)} 张/秒`;
}

async function main() {
  console.log("=== ImageTool (旧版 Electron + C++ 子进程) vs ImageTools (新版 Rust 原生流式解码) 100张大图 PSD 效率对比 ===\n");

  // 1. Build Release bench_psd
  console.log("[1/4] 编译新版 Rust 压测工具 (release 模式)...");
  execFileSync("cargo", ["build", "--release", "--bin", "bench_psd"], {
    cwd: path.join(projectRoot, "src-tauri"),
    stdio: "inherit",
  });
  const benchExe = path.join(projectRoot, "src-tauri", "target", "release", "bench_psd.exe");

  // 2. Generate 100 large PSDs
  const existingPsds = fs.existsSync(psdDir)
    ? fs.readdirSync(psdDir).filter((f) => f.toLowerCase().endsWith(".psd"))
    : [];

  if (regen || existingPsds.length < psdCount) {
    if (regen && fs.existsSync(psdDir)) {
      fs.rmSync(psdDir, { recursive: true, force: true });
    }
    console.log(`\n[2/4] 正在生成 ${psdCount} 张 ${psdWidth}x${psdHeight} 大图 PSD 到 ${psdDir} ...`);
    const genOut = execFileSync(
      benchExe,
      ["generate", psdDir, String(psdCount), String(psdWidth), String(psdHeight), String(layerPadMb)],
      { encoding: "utf8" }
    );
    const genInfo = JSON.parse(genOut.trim());
    const totalGb = (genInfo.total_bytes / (1024 ** 3)).toFixed(2);
    console.log(
      `      生成完成：${genInfo.count} 张 PSD（50张含1036内嵌缩略图 + 50张无内嵌缩略图），单张平均 ${genInfo.avg_mb.toFixed(1)} MB，总计 ${totalGb} GB，耗时 ${(genInfo.elapsed_ms / 1000).toFixed(2)}s`
    );
  } else {
    console.log(`\n[2/4] 复用已有测试目录 ${psdDir}（${existingPsds.length} 张 PSD，如需重新生成请加 --regen）`);
  }

  const files = fs
    .readdirSync(psdDir)
    .filter((f) => f.toLowerCase().endsWith(".psd"))
    .sort()
    .map((f) => path.join(psdDir, f));

  // 3. Benchmark New Rust Engine
  console.log(`\n[3/4] 测试新版 ImageTools (Rust 流式解码 + Rayon 多核并行 + 磁盘缓存)...`);
  const newOut = execFileSync(benchExe, ["bench-new", psdDir], { encoding: "utf8" });
  const newRes = JSON.parse(newOut.trim());

  // 4. Benchmark Old ImageTool Decoder
  const oldDecoder = locateOldDecoder();
  let oldThumbSerial = null;
  let oldThumbParallel = null;
  let oldPrevSerial = null;
  let oldPrevParallel = null;

  if (oldDecoder) {
    console.log(`\n[4/4] 测试旧版 ImageTool (${oldDecoder})...`);
    console.log("      - 旧版缩略图（真实串行队列，模拟旧版单实例 PsdPreviewService）...");
    oldThumbSerial = await benchOldDecoder(oldDecoder, files, "thumb", 1);
    console.log("      - 旧版缩略图（4 进程并发）...");
    oldThumbParallel = await benchOldDecoder(oldDecoder, files, "thumb", 4);
    console.log("      - 旧版 1920px 预览（真实串行队列）...");
    oldPrevSerial = await benchOldDecoder(oldDecoder, files, "preview", 1);
    console.log("      - 旧版 1920px 预览（4 进程并发）...");
    oldPrevParallel = await benchOldDecoder(oldDecoder, files, "preview", 4);
  } else {
    console.log("\n[4/4] 未找到旧版 psd-decoder.exe，跳过旧版实测，仅展示新版数据。");
  }

  const totalGb = (newRes.total_bytes / (1024 ** 3)).toFixed(2);
  console.log(`\n================ 100 张大图 PSD (${psdWidth}x${psdHeight}, 共 ${totalGb} GB) 效率对比结果 ================\n`);

  const rows = [
    {
      测试场景: "目录扫描 + 读取100张PSD尺寸头",
      版本: "新版 ImageTools (Rust)",
      总耗时: `${newRes.scan_meta_ms} ms`,
      单张平均: fmtAvg(newRes.scan_meta_ms, newRes.file_count),
      吞吐量: fmtThroughput(newRes.scan_meta_ms, newRes.file_count),
      成功数: `${newRes.file_count}/${newRes.file_count}`,
      加速比: "-",
    },
    {
      测试场景: "冷启动缩略图 (360px, 50含1036+50无)",
      版本: "新版 ImageTools (Rust并行)",
      总耗时: `${(newRes.cold_thumb_360_ms / 1000).toFixed(2)} s`,
      单张平均: fmtAvg(newRes.cold_thumb_360_ms, newRes.file_count),
      吞吐量: fmtThroughput(newRes.cold_thumb_360_ms, newRes.file_count),
      成功数: `${newRes.cold_thumb_360_ok}/${newRes.file_count}`,
      加速比: "基准",
    },
  ];

  if (oldThumbSerial) {
    rows.push({
      测试场景: "冷启动缩略图 (旧版真实串行)",
      版本: "旧版 ImageTool (子进程)",
      总耗时: `${(oldThumbSerial.elapsedMs / 1000).toFixed(2)} s`,
      单张平均: fmtAvg(oldThumbSerial.elapsedMs, files.length),
      吞吐量: fmtThroughput(oldThumbSerial.elapsedMs, files.length),
      成功数: `${oldThumbSerial.ok}/${files.length}`,
      加速比: `新版快 ${fmtSpeedup(oldThumbSerial.elapsedMs, newRes.cold_thumb_360_ms)}`,
    });
  }
  if (oldThumbParallel) {
    rows.push({
      测试场景: "冷启动缩略图 (旧版4进程并发)",
      版本: "旧版 ImageTool (4并发)",
      总耗时: `${(oldThumbParallel.elapsedMs / 1000).toFixed(2)} s`,
      单张平均: fmtAvg(oldThumbParallel.elapsedMs, files.length),
      吞吐量: fmtThroughput(oldThumbParallel.elapsedMs, files.length),
      成功数: `${oldThumbParallel.ok}/${files.length}`,
      加速比: `新版快 ${fmtSpeedup(oldThumbParallel.elapsedMs, newRes.cold_thumb_360_ms)}`,
    });
  }

  rows.push({
    测试场景: "冷启动高清预览 (1920px 全量流式解码)",
    版本: "新版 ImageTools (Rust并行)",
    总耗时: `${(newRes.cold_preview_1920_ms / 1000).toFixed(2)} s`,
    单张平均: fmtAvg(newRes.cold_preview_1920_ms, newRes.file_count),
    吞吐量: fmtThroughput(newRes.cold_preview_1920_ms, newRes.file_count),
    成功数: `${newRes.cold_preview_1920_ok}/${newRes.file_count}`,
    加速比: "基准",
  });

  if (oldPrevSerial) {
    rows.push({
      测试场景: "冷启动高清预览 (1920px 串行)",
      版本: "旧版 ImageTool (子进程)",
      总耗时: `${(oldPrevSerial.elapsedMs / 1000).toFixed(2)} s`,
      单张平均: fmtAvg(oldPrevSerial.elapsedMs, files.length),
      吞吐量: fmtThroughput(oldPrevSerial.elapsedMs, files.length),
      成功数: `${oldPrevSerial.ok}/${files.length}`,
      加速比: `新版快 ${fmtSpeedup(oldPrevSerial.elapsedMs, newRes.cold_preview_1920_ms)}`,
    });
  }
  if (oldPrevParallel) {
    rows.push({
      测试场景: "冷启动高清预览 (1920px 4并发)",
      版本: "旧版 ImageTool (4并发)",
      总耗时: `${(oldPrevParallel.elapsedMs / 1000).toFixed(2)} s`,
      单张平均: fmtAvg(oldPrevParallel.elapsedMs, files.length),
      吞吐量: fmtThroughput(oldPrevParallel.elapsedMs, files.length),
      成功数: `${oldPrevParallel.ok}/${files.length}`,
      加速比: `新版快 ${fmtSpeedup(oldPrevParallel.elapsedMs, newRes.cold_preview_1920_ms)}`,
    });
  }

  rows.push({
    测试场景: "二次打开热缓存缩略图 (360px)",
    版本: "新版 ImageTools (磁盘缓存)",
    总耗时: `${newRes.warm_thumb_360_ms} ms`,
    单张平均: fmtAvg(newRes.warm_thumb_360_ms, newRes.file_count),
    吞吐量: fmtThroughput(newRes.warm_thumb_360_ms, newRes.file_count),
    成功数: `${newRes.warm_thumb_360_ok}/${newRes.file_count}`,
    加速比: oldThumbSerial ? `比旧版冷启快 ${fmtSpeedup(oldThumbSerial.elapsedMs, newRes.warm_thumb_360_ms)}` : "-",
  });

  console.table(rows);
  console.log(`\n测试素材目录已保留：${psdDir}`);
  console.log("你可以直接在旧版 ImageTool 和新版 ImageTools 中分别打开该目录，直观感受首屏渲染与滚动流畅度差异。");
}

main().catch((err) => {
  console.error("压测失败:", err);
  process.exit(1);
});
