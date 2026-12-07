// Gathers the copyright notices and license texts of the third-party code shipped inside the app,
// which MIT, BSD, Apache-2.0 and similar licenses require to go along with every copy:
//
//   THIRD-PARTY-NOTICES.txt           repository and GitHub release
//   public/third-party-notices.json   copied into the app by Vite, shown in Settings > About
//
// Sources:
//   - Rust crates linked into the Windows and the Android binary (cargo metadata, normal
//     dependencies only), the Rust standard library and the WebView2 loader linked on Windows;
//   - npm packages of the front end (pnpm licenses list --prod), plus build tools whose own code
//     lands in the bundle;
//   - Android libraries of the release APK (Gradle runtime classpath, files from the Gradle cache).
//
// License texts come from the package itself (LICENSE*, NOTICE*, COPYING*...). A package that has
// none gets the standard text from scripts/licenses/, headed by a copyright line made from its
// authors. Without the Android toolchain the Android part of the previous JSON is kept.
//
//   node scripts/third-party-notices.mjs
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tauriDir = path.join(root, "src-tauri");
const androidDir = path.join(tauriDir, "gen", "android");
const templatesDir = path.join(root, "scripts", "licenses");
const txtTarget = path.join(root, "THIRD-PARTY-NOTICES.txt");
const jsonTarget = path.join(root, "public", "third-party-notices.json");

const RUST_TARGETS = { windows: "x86_64-pc-windows-msvc", android: "aarch64-linux-android" };
const ANDROID_CONFIGURATION = "universalReleaseRuntimeClasspath";
// Build tools that are not dependencies of the app but put some of their own code in the bundle:
// Tailwind's base styles (preflight) and Vite's module preload helper.
const NPM_BUNDLED_TOOLS = ["tailwindcss", "vite"];
// Standard texts in scripts/licenses/, in order of preference when a package offers a choice.
// The ones marked need a copyright line above them.
const TEMPLATES = { MIT: true, "Apache-2.0": false, "BSD-3-Clause": true, "MPL-2.0": false };

// On Windows pnpm and gradlew are .cmd/.bat files, which only start through the shell; the
// command line is passed whole, quoted, since none of the arguments comes from outside.
function run(command, args, cwd) {
  const quote = (s) => (/^[\w.:\\/-]+$/.test(s) ? s : `"${s}"`);
  const options = { cwd, encoding: "utf8", maxBuffer: 512 * 1024 * 1024 };
  const result =
    process.platform === "win32"
      ? spawnSync([command, ...args].map(quote).join(" "), { ...options, shell: true })
      : spawnSync(command, args, options);
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed:\n${result.stderr || result.error}`);
  }
  return result.stdout;
}

// --- License texts ----------------------------------------------------------------------------

const texts = new Map(); // id -> text

function normalizeText(raw) {
  return raw
    .replace(/^﻿/, "")
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((line) => line.trimEnd())
    .join("\n")
    .trim();
}

function addText(raw) {
  const text = normalizeText(raw);
  if (!text) return null;
  const id = createHash("sha256").update(text).digest("hex").slice(0, 16);
  texts.set(id, text);
  return id;
}

const NOTICE_NAME = /^(licen[cs]e|copying|copyright|notice|unlicense)([-_.][\w.-]*)?$/i;
const NOT_A_NOTICE = /\.(rs|js|mjs|cjs|ts|json|html?|css|toml|py|java|kt|class|sh|ps1)$/i;
const isNoticeName = (name) => NOTICE_NAME.test(name) && !NOT_A_NOTICE.test(name);

function noticeFilesIn(dir) {
  const found = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isFile() && isNoticeName(entry.name)) {
      found.push(full);
    } else if (entry.isDirectory() && /^licen[cs]es$/i.test(entry.name)) {
      // REUSE layout: one file per license in LICENSES/
      for (const inner of fs.readdirSync(full, { withFileTypes: true })) {
        if (inner.isFile()) found.push(path.join(full, inner.name));
      }
    }
  }
  return found.sort();
}

const templateCache = new Map();
function template(spdx) {
  if (!templateCache.has(spdx)) {
    templateCache.set(spdx, fs.readFileSync(path.join(templatesDir, `${spdx}.txt`), "utf8"));
  }
  return templateCache.get(spdx);
}

const cleanAuthor = (author) =>
  String(author)
    .replace(/<[^>]*>/g, "")
    .replace(/\([^)]*\)/g, "")
    .trim();

// Picks, for each part of an AND, one license of its ORs for which there is a standard text.
function standardTexts(pkg) {
  const expression = pkg.license.replace(/\s*\/\s*/g, " OR ").replace(/[()]/g, " ");
  const ids = [];
  for (const part of expression.split(/\s+AND\s+/i)) {
    const choices = part.split(/\s+OR\s+/i).map((s) => s.trim()).filter(Boolean);
    const spdx = Object.keys(TEMPLATES).find((t) => choices.includes(t));
    if (!spdx) {
      throw new Error(
        `${pkg.ecosystem} ${pkg.name} ${pkg.version}: no license file and no standard text for ` +
          `"${pkg.license}"; add one to scripts/licenses/`
      );
    }
    let text = template(spdx);
    if (TEMPLATES[spdx]) {
      const holders = pkg.copyright
        ? null
        : (pkg.authors || []).map(cleanAuthor).filter(Boolean).join(", ");
      const line = pkg.copyright || `Copyright (c) ${holders || `The ${pkg.name} authors`}`;
      text = `${line}\n\n${text}`;
    }
    ids.push(addText(text));
  }
  return ids;
}

// --- Packages ---------------------------------------------------------------------------------

const packages = new Map(); // key -> package

function addPackage(pkg) {
  const key = `${pkg.ecosystem}:${pkg.name}:${pkg.version}`;
  const existing = packages.get(key);
  if (existing) {
    for (const platform of pkg.platforms) existing.platforms.add(platform);
    return existing;
  }
  const entry = { ...pkg, platforms: new Set(pkg.platforms) };
  packages.set(key, entry);
  return entry;
}

function finishPackage(pkg, rawTexts) {
  const ids = rawTexts.map(addText).filter(Boolean);
  pkg.texts = [...new Set(ids.length ? ids : standardTexts(pkg))];
}

function rust() {
  const rustc = run("rustc", ["--version"], root).match(/rustc (\S+)/)?.[1] ?? "";
  const crates = new Map();
  for (const [platform, triple] of Object.entries(RUST_TARGETS)) {
    const meta = JSON.parse(
      run(
        "cargo",
        ["metadata", "--format-version", "1", "--locked", "--filter-platform", triple],
        tauriDir
      )
    );
    const byId = new Map(meta.packages.map((p) => [p.id, p]));
    const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
    const seen = new Set();
    const stack = [meta.resolve.root];
    while (stack.length) {
      const id = stack.pop();
      if (seen.has(id)) continue;
      seen.add(id);
      for (const dep of nodes.get(id).deps) {
        if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
      }
    }
    for (const id of seen) {
      const p = byId.get(id);
      if (!p.source) continue; // the app itself
      const pkg = addPackage({
        ecosystem: "rust",
        name: p.name,
        version: p.version,
        license: p.license || (p.license_file ? "see license file" : "unknown"),
        authors: p.authors,
        url: `https://crates.io/crates/${p.name}/${p.version}`,
        platforms: [platform],
      });
      crates.set(pkg, path.dirname(p.manifest_path));
      if (p.name === "webview2-com-sys" && platform === "windows") {
        // Its WebView2LoaderStatic.lib, from Microsoft's WebView2 SDK, is linked into the app.
        crates.set(
          addPackage({
            ecosystem: "rust",
            name: "Microsoft Edge WebView2 SDK (WebView2LoaderStatic)",
            version: `via webview2-com-sys ${p.version}`,
            license: "BSD-3-Clause",
            copyright: "Copyright (C) Microsoft Corporation. All rights reserved.",
            url: "https://www.nuget.org/packages/Microsoft.Web.WebView2",
            platforms: ["windows"],
          }),
          null
        );
      }
    }
  }
  crates.set(
    addPackage({
      ecosystem: "rust",
      name: "Rust standard library (std, core, alloc)",
      version: rustc,
      license: "MIT OR Apache-2.0",
      authors: ["The Rust Project Developers"],
      url: "https://github.com/rust-lang/rust",
      platforms: Object.keys(RUST_TARGETS),
    }),
    null
  );
  for (const [pkg, dir] of crates) {
    const files = dir ? noticeFilesIn(dir) : [];
    finishPackage(pkg, files.map((f) => fs.readFileSync(f, "utf8")));
  }
  // The standard library ships both texts; keep both, not just the preferred one.
  const std = [...crates.keys()].find((p) => p.name.startsWith("Rust standard library"));
  std.texts = [...new Set([...std.texts, addText(template("Apache-2.0"))])];
}

function npm() {
  const list = JSON.parse(run("pnpm", ["licenses", "list", "--prod", "--json"], root));
  const found = [];
  for (const [license, entries] of Object.entries(list)) {
    for (const p of entries) {
      p.versions.forEach((version, i) =>
        found.push({ name: p.name, version, license: p.license || license, author: p.author, dir: p.paths[i] })
      );
    }
  }
  for (const name of NPM_BUNDLED_TOOLS) {
    const dir = fs.realpathSync(path.join(root, "node_modules", name));
    const manifest = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
    const author = typeof manifest.author === "object" ? manifest.author?.name : manifest.author;
    found.push({ name, version: manifest.version, license: manifest.license, author, dir });
  }
  for (const p of found) {
    const pkg = addPackage({
      ecosystem: "npm",
      name: p.name,
      version: p.version,
      license: p.license,
      authors: p.author ? [p.author] : [],
      url: `https://www.npmjs.com/package/${p.name}/v/${p.version}`,
      platforms: Object.keys(RUST_TARGETS),
    });
    finishPackage(pkg, noticeFilesIn(p.dir).map((f) => fs.readFileSync(f, "utf8")));
  }
}

// Minimal reader for the central directory of a zip (jar, aar); no zip64, which these never need.
function readZip(buf) {
  let end = -1;
  for (let i = buf.length - 22; i >= Math.max(0, buf.length - 65557); i--) {
    if (buf.readUInt32LE(i) === 0x06054b50) {
      end = i;
      break;
    }
  }
  if (end < 0) throw new Error("not a zip file");
  const entries = new Map();
  let offset = buf.readUInt32LE(end + 16);
  for (let n = buf.readUInt16LE(end + 10); n > 0; n--) {
    if (buf.readUInt32LE(offset) !== 0x02014b50) throw new Error("bad zip directory");
    const nameLength = buf.readUInt16LE(offset + 28);
    const name = buf.toString("utf8", offset + 46, offset + 46 + nameLength);
    entries.set(name, {
      method: buf.readUInt16LE(offset + 10),
      size: buf.readUInt32LE(offset + 20),
      local: buf.readUInt32LE(offset + 42),
    });
    offset += 46 + nameLength + buf.readUInt16LE(offset + 30) + buf.readUInt16LE(offset + 32);
  }
  return {
    names: [...entries.keys()],
    read(name) {
      const e = entries.get(name);
      const start = e.local + 30 + buf.readUInt16LE(e.local + 26) + buf.readUInt16LE(e.local + 28);
      const data = buf.subarray(start, start + e.size);
      return e.method === 0 ? data : zlib.inflateRawSync(data);
    },
  };
}

// Notices inside an archive: at the top or under META-INF/, and inside the jars an aar carries.
function archiveNotices(buf) {
  const zip = readZip(buf);
  const found = [];
  for (const name of zip.names.sort()) {
    const base = name.split("/").pop();
    const inScope = !name.includes("/") || name.startsWith("META-INF/");
    if (inScope && /(licen[cs]e|notice|copying)/i.test(base) && /^[^.]*(\.(txt|md))?$/i.test(base)) {
      found.push(zip.read(name).toString("utf8"));
    } else if (/^(classes\.jar|libs\/[^/]+\.jar)$/.test(name)) {
      found.push(...archiveNotices(zip.read(name)));
    }
  }
  return found;
}

const xmlValues = (xml, tag) =>
  [...xml.matchAll(new RegExp(`<${tag}>\\s*([^<]*?)\\s*</${tag}>`, "g"))].map((m) => m[1]);

function spdxFromPomName(name) {
  if (/apache/i.test(name)) return "Apache-2.0";
  if (/\bmit\b/i.test(name)) return "MIT";
  if (/bsd.*3|new bsd|revised bsd/i.test(name)) return "BSD-3-Clause";
  if (/bsd.*2|simplified bsd/i.test(name)) return "BSD-2-Clause";
  return name;
}

function android(cache) {
  const gradlew = path.join(androidDir, process.platform === "win32" ? "gradlew.bat" : "gradlew");
  const tree = run(
    gradlew,
    ["-q", ":app:dependencies", "--configuration", ANDROID_CONFIGURATION],
    androidDir
  );
  const coordinates = new Set();
  for (const line of tree.split("\n")) {
    const m = line.match(/[+\\]--- (\S+)(?: -> (\S+))?(?: \(([c*n])\))?\s*$/);
    if (!m || m[3] === "c" || m[1] === "project") continue;
    const [group, artifact, declared] = m[1].split(":");
    if (!artifact) continue; // project dependency (Tauri's own Android library, part of the tauri crate)
    coordinates.add(`${group}:${artifact}:${m[2] ?? declared}`);
  }
  const filesOf = (group, artifact, version) => {
    const dir = path.join(cache, group, artifact, version);
    if (!fs.existsSync(dir)) return [];
    return fs
      .readdirSync(dir)
      .flatMap((hash) => fs.readdirSync(path.join(dir, hash)).map((f) => path.join(dir, hash, f)));
  };
  const readPom = (group, artifact, version, depth = 0) => {
    const pom = filesOf(group, artifact, version).find((f) => f.endsWith(".pom"));
    if (!pom) return { licenses: [], people: [], url: null };
    const xml = fs.readFileSync(pom, "utf8").replace(/<!--[\s\S]*?-->/g, "");
    const licensesXml = xml.match(/<licenses>([\s\S]*?)<\/licenses>/)?.[1] ?? "";
    const developersXml = xml.match(/<developers>([\s\S]*?)<\/developers>/)?.[1] ?? "";
    const organizationXml = xml.match(/<organization>([\s\S]*?)<\/organization>/)?.[1] ?? "";
    const own = {
      licenses: xmlValues(licensesXml, "name"),
      people: [...xmlValues(organizationXml, "name"), ...xmlValues(developersXml, "name")],
      url: xml.replace(/<(parent|licenses|developers|organization|scm|distributionManagement)>[\s\S]*?<\/\1>/g, "").match(/<url>\s*([^<]*?)\s*<\/url>/)?.[1] ?? null,
    };
    const parent = xml.match(/<parent>([\s\S]*?)<\/parent>/)?.[1];
    if (parent && depth < 5 && (!own.licenses.length || !own.people.length)) {
      const [pg, pa, pv] = ["groupId", "artifactId", "version"].map((t) => xmlValues(parent, t)[0]);
      const inherited = readPom(pg, pa, pv, depth + 1);
      if (!own.licenses.length) own.licenses = inherited.licenses;
      if (!own.people.length) own.people = inherited.people;
      own.url ??= inherited.url;
    }
    return own;
  };
  for (const coordinate of [...coordinates].sort()) {
    const [group, artifact, version] = coordinate.split(":");
    const binary = filesOf(group, artifact, version).find((f) => /\.(jar|aar)$/.test(f));
    if (!binary) continue; // BOM or metadata-only module: no code of its own
    const pom = readPom(group, artifact, version);
    const pkg = addPackage({
      ecosystem: "android",
      name: `${group}:${artifact}`,
      version,
      license: [...new Set(pom.licenses.map(spdxFromPomName))].join(" OR ") || "unknown",
      authors: [...new Set(pom.people)],
      url: pom.url || `https://mvnrepository.com/artifact/${group}/${artifact}/${version}`,
      platforms: ["android"],
    });
    finishPackage(pkg, archiveNotices(fs.readFileSync(binary)));
  }
}

function keepPreviousAndroid(reason) {
  console.warn(`Android libraries not regenerated (${reason}); keeping the previous list.`);
  if (!fs.existsSync(jsonTarget)) return;
  const previous = JSON.parse(fs.readFileSync(jsonTarget, "utf8"));
  for (const p of previous.packages.filter((p) => p.ecosystem === "android")) {
    const pkg = addPackage({ ...p, platforms: p.platforms });
    pkg.texts = p.texts.map((id) => addText(previous.texts[id]));
  }
}

// --- Output -----------------------------------------------------------------------------------

rust();
npm();
if (!fs.existsSync(androidDir)) {
  keepPreviousAndroid("no src-tauri/gen/android");
} else {
  try {
    const gradleHome = process.env.GRADLE_USER_HOME || path.join(os.homedir(), ".gradle");
    android(path.join(gradleHome, "caches", "modules-2", "files-2.1"));
  } catch (error) {
    keepPreviousAndroid(error.message.split("\n")[0]);
  }
}

const ECOSYSTEM_ORDER = ["rust", "npm", "android"];
const list = [...packages.values()]
  .map((p) => ({
    ecosystem: p.ecosystem,
    name: p.name,
    version: p.version,
    license: p.license,
    platforms: ["windows", "android"].filter((x) => p.platforms.has(x)),
    url: p.url,
    texts: p.texts,
  }))
  .sort(
    (a, b) =>
      ECOSYSTEM_ORDER.indexOf(a.ecosystem) - ECOSYSTEM_ORDER.indexOf(b.ecosystem) ||
      a.name.localeCompare(b.name, "en") ||
      a.version.localeCompare(b.version, "en", { numeric: true })
  );

// Texts in the order they are first used, so the files change only when dependencies do.
const usedTexts = [...new Set(list.flatMap((p) => p.texts))];
const json = {
  format: 1,
  packages: list,
  texts: Object.fromEntries(usedTexts.map((id) => [id, texts.get(id)])),
};

const ECOSYSTEM_TITLE = { rust: "Rust", npm: "npm", android: "Android (Maven)" };
const rule = "=".repeat(78);
const lines = [
  "A Note - avisos de terceiros / third-party notices",
  "",
  "O A Note e distribuido sob a GPL-3.0-or-later (arquivo LICENSE). Ele inclui os componentes",
  "de terceiros abaixo, cada um sob a sua propria licenca, cujos avisos e textos seguem a lista.",
  "",
  "A Note is distributed under the GPL-3.0-or-later (file LICENSE). It includes the third-party",
  "components below, each under its own license, whose notices and texts follow the list.",
  "",
  "Gerado por / generated by scripts/third-party-notices.mjs.",
  "",
];
for (const ecosystem of ECOSYSTEM_ORDER) {
  const group = list.filter((p) => p.ecosystem === ecosystem);
  if (!group.length) continue;
  lines.push(rule, `${ECOSYSTEM_TITLE[ecosystem]} (${group.length})`, rule, "");
  for (const p of group) {
    lines.push(`${p.name} ${p.version} - ${p.license} - ${p.platforms.join(", ")} - ${p.url}`);
  }
  lines.push("");
}
usedTexts.forEach((id, i) => {
  const users = list.filter((p) => p.texts.includes(id)).map((p) => `${p.name} ${p.version}`);
  const wrapped = users.reduce(
    (rows, user) => {
      const last = rows.length - 1;
      if (rows[last] && rows[last].length + user.length + 2 > 78) rows.push(user);
      else rows[last] = rows[last] ? `${rows[last]}, ${user}` : user;
      return rows;
    },
    [""]
  );
  lines.push(rule, `[${i + 1}] ${wrapped.join(",\n    ")}`, rule, "", json.texts[id], "");
});

// Git may check the files out with CRLF line ends: that alone is no change.
function writeIfChanged(file, content) {
  const old = fs.existsSync(file) ? fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n") : null;
  if (old === content) return false;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
  return true;
}
const changed = [
  writeIfChanged(txtTarget, lines.join("\n")),
  writeIfChanged(jsonTarget, JSON.stringify(json)),
].some(Boolean);
const counts = ECOSYSTEM_ORDER.map(
  (e) => `${list.filter((p) => p.ecosystem === e).length} ${ECOSYSTEM_TITLE[e]}`
).join(", ");
console.log(
  `Third-party notices: ${counts}; ${usedTexts.length} distinct texts. ` +
    (changed ? "Files updated: commit them with the release." : "No change.")
);
