import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function isBusyError(err) {
  return err && (err.code === "EBUSY" || err.code === "EPERM" || err.code === "EACCES");
}

function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function tryRm(target) {
  try {
    fs.rmSync(target, { recursive: true, force: true });
    return true;
  } catch (err) {
    if (!isBusyError(err)) throw err;
    return false;
  }
}

function moveLockedAside(target) {
  const bak = path.join(
    os.tmpdir(),
    `${path.basename(target)}.${process.pid}.${Date.now()}.old`,
  );
  try {
    fs.renameSync(target, bak);
  } catch (err) {
    if (isBusyError(err)) {
      throw new Error(`无法写入 ${target}，请先退出正在运行的走山后再打包`);
    }
    throw err;
  }
  tryRm(bak);
}

function copyFileRetry(src, dest, attempts = 8) {
  let last;
  for (let i = 0; i < attempts; i++) {
    try {
      if (fs.existsSync(dest) && !tryRm(dest)) {
        moveLockedAside(dest);
      }
      fs.copyFileSync(src, dest);
      return;
    } catch (err) {
      last = err;
      if (!isBusyError(err) && !String(err.message).includes("请先退出")) throw err;
      if (i < attempts - 1) sleepSync(250 * (i + 1));
    }
  }
  if (isBusyError(last)) {
    throw new Error(`无法写入 ${dest}，请先退出正在运行的走山后再打包`);
  }
  throw last;
}

function emptyDir(dir) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const target = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      emptyDir(target);
      if (!tryRm(target)) moveLockedAside(target);
    } else if (!tryRm(target)) {
      moveLockedAside(target);
    }
  }
}

function copyDir(src, dest) {
  fs.mkdirSync(dest, { recursive: true });
  for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
    const from = path.join(src, entry.name);
    const to = path.join(dest, entry.name);
    if (entry.isDirectory()) copyDir(from, to);
    else copyFileRetry(from, to);
  }
}

export function packWindowsPortable() {
  const config = JSON.parse(
    fs.readFileSync(path.join(root, "src-tauri", "tauri.conf.json"), "utf8"),
  );
  const name = config.productName || "走山";
  const version = config.version || "0.1.0";
  const arch = process.arch === "arm64" ? "arm64" : "x64";
  const exe = path.join(root, "src-tauri", "target", "release", "mounting.exe");
  const resources = path.join(root, "src-tauri", "resources");
  if (!fs.existsSync(exe)) {
    throw new Error(`找不到 ${exe}，请先完成 tauri build`);
  }
  if (!fs.existsSync(resources)) {
    throw new Error(`找不到 ${resources}`);
  }

  const outDir = path.join(root, "src-tauri", "target", "release", "bundle", "portable");
  const appDir = path.join(outDir, name);
  const zipName = `${name}_${version}_${arch}-portable.zip`;
  const zipPath = path.join(outDir, zipName);

  emptyDir(appDir);
  tryRm(zipPath);
  fs.mkdirSync(appDir, { recursive: true });
  copyFileRetry(exe, path.join(appDir, `${name}.exe`));
  copyDir(resources, path.join(appDir, "resources"));

  const regions = path.join(appDir, "resources", "regions.json");
  if (!fs.existsSync(regions)) {
    throw new Error(`打包后缺少 ${regions}`);
  }

  const zipped = spawnSync(
    "tar",
    ["-a", "-c", "-f", zipPath, `${name}.exe`, "resources"],
    { cwd: appDir, stdio: "inherit", windowsHide: true },
  );
  if ((zipped.status ?? 1) !== 0) {
    throw new Error("打包 zip 失败");
  }
  console.log(`免安装包: ${zipPath}`);
  return zipPath;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  packWindowsPortable();
}
