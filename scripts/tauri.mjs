import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { packWindowsPortable } from "./pack-windows-portable.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const tauriBin = path.join(
  root,
  "node_modules",
  ".bin",
  process.platform === "win32" ? "tauri.cmd" : "tauri",
);

function releaseRustEnv(env, projectRoot) {
  const next = { ...env };
  const prefixes = [
    next.CARGO_HOME,
    next.RUSTUP_HOME,
    path.join(projectRoot, "src-tauri"),
    projectRoot,
    next.USERPROFILE,
    next.HOME,
  ].filter(Boolean);
  const seen = new Set();
  const flags = [];
  for (const from of prefixes) {
    const normalized = path.resolve(from);
    const key = normalized.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    flags.push(`--remap-path-prefix=${normalized}=`);
  }
  if (next.CARGO_ENCODED_RUSTFLAGS) {
    next.CARGO_ENCODED_RUSTFLAGS = [next.CARGO_ENCODED_RUSTFLAGS, ...flags].join(
      "\u001f",
    );
  } else {
    next.RUSTFLAGS = [next.RUSTFLAGS, ...flags].filter(Boolean).join(" ");
  }
  return next;
}

const env = args[0] === "build" ? releaseRustEnv(process.env, root) : process.env;
const result = spawnSync(tauriBin, args, {
  stdio: "inherit",
  shell: process.platform === "win32",
  env,
});
if ((result.status ?? 1) !== 0) {
  process.exit(result.status ?? 1);
}

if (args[0] === "build" && process.platform === "win32") {
  packWindowsPortable();
}
