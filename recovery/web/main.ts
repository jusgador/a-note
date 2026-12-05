// UI of the offline recovery page. Every text that comes from the vault goes in through
// textContent; the formatted note is shown only in a sandboxed iframe without scripts.

import {
  decryptAttachment,
  decryptPayload,
  exportZip,
  noteHtmlPage,
  noteState,
  NotAVaultError,
  openSource,
  unlockWithKeyfile,
  unlockWithTyped,
  type Attachment,
  type Note,
  type NoteState,
  type Payload,
  type Source,
} from "./core";

// The language follows the browser until the person picks one with the PT/EN buttons; the
// choice is remembered in this browser (localStorage may be off for file:// pages: then it lasts
// until the page is closed).
const LANG_KEY = "anote-recovery-lang";
function savedLang(): string | null {
  try {
    return localStorage.getItem(LANG_KEY);
  } catch {
    return null;
  }
}
let PT = (savedLang() ?? navigator.language ?? "").toLowerCase().startsWith("pt");
const t = (pt: string, en: string) => (PT ? pt : en);

type Child = Node | string | null | undefined | false;

function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<Record<string, string | boolean | ((ev: Event) => void)>> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (typeof v === "function") el.addEventListener(k.replace(/^on/, ""), v);
    else if (v === true) el.setAttribute(k, "");
    else if (typeof v === "string") el.setAttribute(k, v);
  }
  for (const c of children) if (c) el.append(c);
  return el;
}

const app = document.getElementById("app")!;
function kindLabel(kind: string): string {
  const labels: Record<string, string> = {
    password: t("Senha-mestra", "Master password"),
    recoveryKey: t("Chave de recuperação", "Recovery key"),
    keyfile: t("Arquivo-chave", "Keyfile"),
    windowsHello: t("Windows Hello (só no aparelho de origem)", "Windows Hello (original device only)"),
    fido2Hmac: t("Chave FIDO2 (não suportada aqui)", "FIDO2 key (not supported here)"),
  };
  return labels[kind] ?? kind;
}

/** The step on screen, drawn again when the language changes. */
let screen: () => void = () => {};

let source: Source | null = null;
let dek: Uint8Array | null = null;
let payload: Payload | null = null;
const objectUrls: string[] = [];

function blobUrl(data: Uint8Array, type = "application/octet-stream"): string {
  const url = URL.createObjectURL(new Blob([data as BlobPart], { type }));
  objectUrls.push(url);
  return url;
}

function download(data: Uint8Array, name: string, type?: string) {
  const a = h("a", { href: blobUrl(data, type), download: name });
  document.body.append(a);
  a.click();
  a.remove();
}

function fmtDate(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  return isNaN(d.getTime()) ? iso : d.toLocaleString(PT ? "pt-BR" : "en");
}

function status(text: string, kind: "info" | "error" | "ok" = "info") {
  const el = document.getElementById("status");
  if (el) {
    el.textContent = text;
    el.className = `status ${kind}`;
  }
}

// ---------- Step 1: pick the vault ----------

async function readFiles(list: FileList | File[]): Promise<Map<string, Uint8Array>> {
  const files = new Map<string, Uint8Array>();
  for (const f of Array.from(list)) {
    const path = (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name;
    files.set(path, new Uint8Array(await f.arrayBuffer()));
  }
  return files;
}

async function loadFiles(list: FileList | File[]) {
  if (!list.length) return;
  status(t("Lendo arquivos…", "Reading files…"));
  try {
    source = openSource(await readFiles(list));
  } catch (e) {
    status(
      e instanceof NotAVaultError
        ? t(
            "Não encontrei um cofre do A Note aí. Escolha o .sbackup, o vault.snote ou a pasta do cofre.",
            "No A Note vault found there. Pick the .sbackup, the vault.snote or the vault folder.",
          )
        : t("Não foi possível ler: ", "Could not read: ") + String(e),
      "error",
    );
    return;
  }
  dek = null;
  unlockFields = null;
  notesView = { state: "notes", query: "" };
  if (!source.envelope.encrypted) {
    payload = decryptPayload(source.envelope, null);
    renderNotes();
  } else {
    renderUnlock();
  }
}

function renderPick() {
  screen = renderPick;
  const fileInput = h("input", {
    type: "file",
    accept: ".sbackup,.snote,.sblob",
    multiple: true,
    onchange: (ev) => loadFiles((ev.target as HTMLInputElement).files!),
  });
  const dirInput = h("input", {
    type: "file",
    webkitdirectory: true,
    onchange: (ev) => loadFiles((ev.target as HTMLInputElement).files!),
  });
  const drop = h(
    "section",
    { class: "card drop" },
    h("h2", {}, t("1. Escolha o cofre", "1. Pick the vault")),
    h(
      "p",
      {},
      t(
        "Um backup .sbackup, o arquivo vault.snote ou a pasta inteira do cofre (para incluir os anexos da pasta blobs). Também dá para arrastar aqui.",
        "A .sbackup backup, the vault.snote file or the whole vault folder (to include the attachments in blobs). You can also drop them here.",
      ),
    ),
    h(
      "div",
      { class: "row" },
      h("label", { class: "button" }, t("Escolher arquivo", "Choose file"), fileInput),
      h("label", { class: "button secondary" }, t("Escolher pasta do cofre", "Choose vault folder"), dirInput),
    ),
  );
  drop.addEventListener("dragover", (e) => {
    e.preventDefault();
    drop.classList.add("over");
  });
  drop.addEventListener("dragleave", () => drop.classList.remove("over"));
  drop.addEventListener("drop", (e) => {
    e.preventDefault();
    drop.classList.remove("over");
    if (e.dataTransfer?.files) loadFiles(e.dataTransfer.files);
  });
  app.replaceChildren(drop, h("p", { id: "status", class: "status" }));
}

// ---------- Step 2: unlock ----------

/** Kept across a change of language, so nothing typed or picked is lost. */
let unlockFields: {
  secret: HTMLInputElement;
  keyfile: HTMLInputElement;
  keyfilePassword: HTMLInputElement;
} | null = null;

function renderUnlock() {
  screen = renderUnlock;
  const env = source!.envelope;
  const kinds = new Set(env.keySlots.map((s) => s.kind));
  const typedOk = kinds.has("password") || kinds.has("recoveryKey");
  const keyfileOk = kinds.has("keyfile");
  const needsKeyfilePassword = env.keySlots.some((s) => s.kind === "keyfile" && s.requiresPassword);

  unlockFields ??= {
    secret: h("input", { type: "password", autocomplete: "off", spellcheck: "false" }),
    keyfile: h("input", { type: "file" }),
    keyfilePassword: h("input", { type: "password", autocomplete: "off" }),
  };
  const { secret, keyfile, keyfilePassword } = unlockFields;
  secret.placeholder = t("Senha-mestra ou ANOTE-XXXX-…", "Master password or ANOTE-XXXX-…");
  keyfilePassword.placeholder = t("Senha do arquivo-chave, se houver", "Keyfile password, if any");
  const button = h("button", { type: "submit" }, t("Abrir", "Open"));

  const form = h(
    "form",
    {
      class: "card",
      onsubmit: async (ev) => {
        ev.preventDefault();
        button.disabled = true;
        status(t("Verificando… (alguns segundos por método)", "Checking… (a few seconds per method)"));
        try {
          const kf = keyfile.files?.[0];
          const opened = kf
            ? await unlockWithKeyfile(env, new Uint8Array(await kf.arrayBuffer()), keyfilePassword.value)
            : secret.value
              ? await unlockWithTyped(env, secret.value)
              : null;
          if (!opened) {
            status(
              kf
                ? t("O arquivo-chave não abriu o cofre (ou a senha dele não confere).", "The keyfile did not open the vault (or its password is wrong).")
                : t("Não abriu. Confira maiúsculas, acentos e espaços, ou tente a chave de recuperação.", "No match. Check capitals, accents and spaces, or try the recovery key."),
              "error",
            );
            return;
          }
          dek = opened.dek;
          payload = decryptPayload(env, dek);
          secret.value = "";
          keyfilePassword.value = "";
          renderNotes();
        } catch (e) {
          status(t("Erro: ", "Error: ") + String(e), "error");
        } finally {
          button.disabled = false;
        }
      },
    },
    h("h2", {}, t("2. Desbloqueie", "2. Unlock")),
    h("p", { class: "muted" }, t("Métodos cadastrados neste cofre:", "Unlock methods in this vault:")),
    h(
      "ul",
      { class: "slots" },
      ...env.keySlots.map((s) => h("li", {}, h("strong", {}, s.label || s.kind), " — ", kindLabel(s.kind))),
    ),
    typedOk &&
      h("label", { class: "field" }, t("Senha-mestra ou chave de recuperação", "Master password or recovery key"), secret),
    keyfileOk &&
      h(
        "details",
        { open: !typedOk || (keyfile.files?.length ?? 0) > 0 },
        h("summary", {}, t("Usar arquivo-chave", "Use a keyfile")),
        h("label", { class: "field" }, t("Arquivo-chave (idêntico ao cadastrado)", "Keyfile (identical to the enrolled one)"), keyfile),
        needsKeyfilePassword && h("label", { class: "field" }, t("Senha combinada com o arquivo", "Password combined with the file"), keyfilePassword),
      ),
    !typedOk &&
      !keyfileOk &&
      h(
        "p",
        { class: "status error" },
        t(
          "Este cofre só abre por Windows Hello, biometria ou chave FIDO2, que esta página não consegue usar. Veja o guia de recuperação.",
          "This vault only opens with Windows Hello, biometrics or a FIDO2 key, which this page cannot use. See the recovery guide.",
        ),
      ),
    (typedOk || keyfileOk) && h("div", { class: "row" }, button, h("button", { type: "button", class: "secondary", onclick: renderPick }, t("Outro cofre", "Another vault"))),
    h("p", { id: "status", class: "status" }),
  );
  app.replaceChildren(form);
  secret.focus();
}

// ---------- Step 3: notes ----------

const NOTE_STATES: NoteState[] = ["notes", "archived", "trash"];

function stateLabel(state: NoteState): string {
  return { notes: t("Notas", "Notes"), archived: t("Arquivadas", "Archived"), trash: t("Lixeira", "Trash") }[state];
}

/** Open tab and search, kept across a change of language. */
let notesView: { state: NoteState; query: string } = { state: "notes", query: "" };

function renderAttachment(att: Attachment): HTMLElement {
  const li = h("li", {}, `${att.filename} (${Math.max(1, Math.round(att.size / 1024))} KB) `);
  const btn = h(
    "button",
    {
      type: "button",
      class: "small",
      onclick: async () => {
        const rec = await decryptAttachment(source!, dek, att);
        if (!rec) {
          status(t(`Anexo ausente ou danificado: ${att.filename}`, `Attachment missing or damaged: ${att.filename}`), "error");
          return;
        }
        download(rec.data, att.filename, att.mimeType);
      },
    },
    t("Baixar", "Download"),
  );
  li.append(btn);
  if (att.isImage || att.mimeType?.startsWith("image/")) {
    decryptAttachment(source!, dek, att).then((rec) => {
      // Only raster formats: an SVG could carry markup
      if (rec && /^image\/(png|jpe?g|gif|webp|bmp)$/.test(att.mimeType)) {
        li.append(h("img", { src: blobUrl(rec.data, att.mimeType), alt: att.filename, class: "thumb" }));
      }
    });
  }
  return li;
}

function renderNote(n: Note): HTMLElement {
  const body = h("pre", { class: "text" }, n.plainText || "");
  let frame: HTMLIFrameElement | null = null;
  const toggle = h("button", { type: "button", class: "small secondary" }, t("Ver formatada", "Show formatted"));
  toggle.addEventListener("click", () => {
    if (frame) {
      frame.remove();
      frame = null;
      body.hidden = false;
      toggle.textContent = t("Ver formatada", "Show formatted");
      return;
    }
    frame = h("iframe", { sandbox: "", class: "rich", title: n.title });
    frame.srcdoc = noteHtmlPage(n, t("Sem título", "Untitled"));
    body.hidden = true;
    body.after(frame);
    toggle.textContent = t("Ver texto", "Show text");
  });
  return h(
    "article",
    { class: `note color-${n.color}` },
    h("h3", {}, n.title || t("Sem título", "Untitled")),
    h(
      "p",
      { class: "muted" },
      (n.tags ?? []).length ? `#${n.tags.join(" #")} · ` : "",
      t("alterada em ", "updated "),
      fmtDate(n.updatedAt),
    ),
    body,
    h("div", { class: "row" }, toggle),
    (n.attachments ?? []).length > 0 && h("ul", { class: "attachments" }, ...n.attachments.map(renderAttachment)),
  );
}

function renderNotes() {
  screen = renderNotes;
  const notes = payload!.notes ?? [];
  const list = h("div", { class: "notes" });
  const search = h("input", { type: "search", placeholder: t("Buscar", "Search") });
  search.value = notesView.query;
  const tabs = h("div", { class: "tabs" });

  const draw = () => {
    notesView.query = search.value;
    const q = search.value.trim().toLowerCase();
    const shown = notes.filter(
      (n) =>
        noteState(n) === notesView.state &&
        (!q || `${n.title}\n${n.plainText}\n${(n.tags ?? []).join(" ")}`.toLowerCase().includes(q)),
    );
    tabs.replaceChildren(
      ...NOTE_STATES.map((s) =>
        h(
          "button",
          {
            type: "button",
            class: s === notesView.state ? "tab active" : "tab",
            onclick: () => {
              notesView.state = s;
              draw();
            },
          },
          `${stateLabel(s)} (${notes.filter((n) => noteState(n) === s).length})`,
        ),
      ),
    );
    list.replaceChildren(
      ...(shown.length ? shown.map(renderNote) : [h("p", { class: "muted" }, t("Nenhuma nota aqui.", "No notes here."))]),
    );
  };
  search.addEventListener("input", draw);

  const zipButton = h(
    "button",
    {
      type: "button",
      onclick: async () => {
        zipButton.disabled = true;
        status(t("Montando o ZIP…", "Building the ZIP…"));
        try {
          const { zip, missing } = await exportZip(source!, dek, payload!, {
            untitled: t("Sem título", "Untitled"),
            tags: t("Etiquetas", "Tags"),
            created: t("Criada", "Created"),
            updated: t("Alterada", "Updated"),
          });
          download(zip, t("notas-recuperadas.zip", "recovered-notes.zip"), "application/zip");
          status(
            missing.length
              ? t(`ZIP pronto. Anexos não encontrados: ${missing.join(", ")}`, `ZIP ready. Attachments not found: ${missing.join(", ")}`)
              : t("ZIP pronto.", "ZIP ready."),
            missing.length ? "error" : "ok",
          );
        } finally {
          zipButton.disabled = false;
        }
      },
    },
    t("Baixar tudo (.zip)", "Download everything (.zip)"),
  );

  const close = () => {
    dek?.fill(0);
    dek = null;
    payload = null;
    source = null;
    unlockFields = null;
    objectUrls.splice(0).forEach((u) => URL.revokeObjectURL(u));
    renderPick();
  };

  app.replaceChildren(
    h(
      "section",
      { class: "card" },
      h("h2", {}, t(`3. ${notes.length} notas recuperadas`, `3. ${notes.length} notes recovered`)),
      h(
        "p",
        { class: "warn" },
        t(
          "Os arquivos que você baixar daqui NÃO são cifrados. Guarde-os em lugar seguro ou apague-os depois.",
          "Files you download from here are NOT encrypted. Keep them somewhere safe or delete them afterwards.",
        ),
      ),
      h("div", { class: "row" }, zipButton, h("button", { type: "button", class: "secondary", onclick: close }, t("Fechar cofre", "Close vault"))),
      h("p", { id: "status", class: "status" }),
    ),
    h("div", { class: "toolbar" }, tabs, search),
    list,
  );
  draw();
}

function applyLanguage() {
  document.documentElement.lang = PT ? "pt-BR" : "en";
  document.title = t("Recuperar cofre do A Note", "Recover an A Note vault");
  document.getElementById("title")!.textContent = document.title;
  document.getElementById("lead")!.textContent = t(
    "Abre um cofre do A Note sem o aplicativo. Funciona sem internet: nada sai deste computador.",
    "Opens an A Note vault without the app. Works offline: nothing leaves this computer.",
  );
  const group = document.getElementById("lang")!;
  group.setAttribute("aria-label", t("Idioma", "Language"));
  for (const b of group.querySelectorAll<HTMLButtonElement>("button[data-lang]")) {
    b.setAttribute("aria-pressed", String((b.dataset.lang === "pt") === PT));
  }
}

for (const b of document.querySelectorAll<HTMLButtonElement>("#lang button[data-lang]")) {
  b.addEventListener("click", () => {
    const pt = b.dataset.lang === "pt";
    if (pt === PT) return;
    PT = pt;
    try {
      localStorage.setItem(LANG_KEY, PT ? "pt" : "en");
    } catch {
      // Not available for this page: the choice lasts until it is closed
    }
    applyLanguage();
    screen();
  });
}

applyLanguage();
renderPick();
