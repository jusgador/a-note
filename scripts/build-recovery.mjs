// Builds recovery/anote-recovery.html: one self-contained file (script, Argon2id WebAssembly and
// styles inline) that opens a vault offline in any browser. Run: pnpm build:recovery
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const web = join(root, "recovery", "web");

const result = await build({
  configFile: false,
  logLevel: "warn",
  root: web,
  build: {
    write: false,
    target: "es2020",
    minify: true,
    lib: { entry: join(web, "main.ts"), formats: ["iife"], name: "ANoteRecovery" },
  },
});

const output = (Array.isArray(result) ? result[0] : result).output;
const chunk = output.find((o) => o.type === "chunk");
if (!chunk || output.length !== 1) {
  throw new Error(`expected one script, got: ${output.map((o) => o.fileName).join(", ")}`);
}
// The script sits inside <script>: a literal "</script" in it would end the element early
const code = chunk.code.replace(/<\/(script)/gi, "<\\/$1");
const template = readFileSync(join(web, "template.html"), "utf8");
const html = template.replace("/*__APP__*/", () => code);
const target = join(root, "recovery", "anote-recovery.html");
writeFileSync(target, html);
console.log(`${target} (${Math.round(html.length / 1024)} KB)`);
