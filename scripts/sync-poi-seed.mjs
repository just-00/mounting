import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const destPoi = path.join(root, "src-tauri", "resources", "poi-cache");
const destRoutes = path.join(root, "src-tauri", "resources", "route-cache");

function bootstrapFiles() {
  const home = os.homedir();
  const files = [];
  if (process.env.APPDATA) {
    files.push(path.join(process.env.APPDATA, "com.mounting.app", "bootstrap.json"));
  }
  files.push(
    path.join(home, "Library", "Application Support", "com.mounting.app", "bootstrap.json"),
    path.join(home, ".local", "share", "com.mounting.app", "bootstrap.json"),
  );
  return files;
}

function storageRoot() {
  if (process.env.MOUNTING_STORAGE_ROOT) {
    return process.env.MOUNTING_STORAGE_ROOT;
  }
  for (const file of bootstrapFiles()) {
    if (!fs.existsSync(file)) continue;
    try {
      const parsed = JSON.parse(fs.readFileSync(file, "utf8"));
      if (typeof parsed.storage_root === "string" && parsed.storage_root.trim()) {
        return parsed.storage_root;
      }
    } catch {
      // ignore unreadable bootstrap
    }
  }
  return null;
}

function copyDir(src, target) {
  fs.mkdirSync(target, { recursive: true });
  for (const name of fs.readdirSync(src)) {
    const from = path.join(src, name);
    const to = path.join(target, name);
    if (fs.statSync(from).isDirectory()) {
      copyDir(from, to);
    } else {
      fs.copyFileSync(from, to);
    }
  }
}

const storage = storageRoot();
if (!storage) {
  console.info("[poi-seed] no storage_root, skip");
  process.exit(0);
}

const srcPoi = path.join(storage, "cache", "poi");
if (fs.existsSync(srcPoi)) {
  copyDir(srcPoi, destPoi);
  console.info("[poi-seed] copied", srcPoi, "->", destPoi);
} else {
  console.info("[poi-seed] no cache/poi at", srcPoi);
}

const srcRoutes = path.join(storage, "cache", "routes");
if (fs.existsSync(srcRoutes)) {
  copyDir(srcRoutes, destRoutes);
  console.info("[route-seed] copied", srcRoutes, "->", destRoutes);
} else {
  console.info("[route-seed] no cache/routes at", srcRoutes);
}
