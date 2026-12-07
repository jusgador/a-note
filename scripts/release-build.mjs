// Runs `tauri build` (or any other tauri command given as arguments) without leaving the
// builder's folders inside the binaries.
//
// Rust embeds the full path of every source file it compiles (panic messages, debug info), so a
// plain build ships paths such as `C:\Users\<name>\.cargo\registry\...` to everyone who installs
// the app. `--remap-path-prefix` replaces those prefixes with neutral names.
//
// A build first regenerates the third-party notices (scripts/third-party-notices.mjs).
//
//   node scripts/release-build.mjs                  -> tauri build
//   node scripts/release-build.mjs android build    -> tauri android build
import { spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const projectDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const home = os.homedir();
const cargoHome = process.env.CARGO_HOME || path.join(home, ".cargo");
const rustupHome = process.env.RUSTUP_HOME || path.join(home, ".rustup");

// When several prefixes match, rustc applies the last one given: general first, specific last.
const remaps = [
  [home, "~"],
  [rustupHome, "/rustup"],
  [cargoHome, "/cargo"],
  [projectDir, "/a-note"],
];

// Each path is given in the spellings a compiler may have received it in
const spellings = (dir) => [...new Set([dir, dir.replace(/\\/g, "/")])];
const flags = remaps.flatMap(([from, to]) =>
  spellings(from).map((spelling) => `--remap-path-prefix=${spelling}=${to}`)
);

// CARGO_ENCODED_RUSTFLAGS separates flags with 0x1f, so folders with spaces work. It replaces
// RUSTFLAGS and `build.rustflags`; whatever was already set there is kept in front.
const separator = "\x1f";
const inherited = process.env.CARGO_ENCODED_RUSTFLAGS
  ? process.env.CARGO_ENCODED_RUSTFLAGS.split(separator)
  : (process.env.RUSTFLAGS || "").split(" ").filter(Boolean);
const env = {
  ...process.env,
  CARGO_ENCODED_RUSTFLAGS: [...inherited, ...flags].join(separator),
};
delete env.RUSTFLAGS;

const tauriArgs = process.argv.slice(2);

// The installers and the APK carry the third-party notices (Settings > About): refresh them from
// the dependencies being built, before Vite copies public/ into the app.
if (tauriArgs.length === 0 || tauriArgs.includes("build")) {
  const notices = spawnSync(process.execPath, [path.join(projectDir, "scripts", "third-party-notices.mjs")], {
    cwd: projectDir,
    stdio: "inherit",
  });
  if (notices.status !== 0) process.exit(notices.status ?? 1);
}

const result = spawnSync("pnpm", ["tauri", ...(tauriArgs.length ? tauriArgs : ["build"])], {
  cwd: projectDir,
  env,
  stdio: "inherit",
  shell: process.platform === "win32",
});
process.exit(result.status ?? 1);
