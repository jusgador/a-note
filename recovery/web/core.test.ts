import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { unzipSync, strFromU8, strToU8 } from "fflate";
import { describe, expect, it } from "vitest";

import {
  decryptAttachment,
  decryptPayload,
  keyfileSecret,
  toHex,
  exportZip,
  noteHtmlPage,
  openSource,
  unlockWithKeyfile,
  unlockWithTyped,
  type Payload,
  type Source,
} from "./core";

// Written by `cargo test write_recovery_sample -- --ignored`, i.e. by the app's own code
const SAMPLE = join(__dirname, "..", "sample");
const cred = JSON.parse(readFileSync(join(SAMPLE, "credentials.json"), "utf8"));
const POLICY =
  `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">`;
const LABELS = { untitled: "Sem título", tags: "Etiquetas", created: "Criada", updated: "Alterada" };

function folderSource(): Source {
  const files = new Map<string, Uint8Array>();
  const vaultDir = join(SAMPLE, "vault");
  files.set("vault/vault.snote", readFileSync(join(vaultDir, "vault.snote")));
  for (const f of readdirSync(join(vaultDir, "blobs"))) {
    files.set(`vault/blobs/${f}`, readFileSync(join(vaultDir, "blobs", f)));
  }
  return openSource(files);
}

function backupSource(): Source {
  return openSource(new Map([["exemplo.sbackup", readFileSync(join(SAMPLE, "exemplo.sbackup"))]]));
}

async function expectSampleNotes(source: Source, dek: Uint8Array) {
  const payload = decryptPayload(source.envelope, dek);
  const note = payload.notes.find((n) => n.title === "Nota com anexo")!;
  expect(note.plainText).toBe("Texto da nota de exemplo.");
  const att = await decryptAttachment(source, dek, note.attachments[0]);
  expect(att?.intact).toBe(true);
  expect(strFromU8(att!.data)).toBe(cred.attachmentText);
}

describe("offline recovery page core", () => {
  it("opens the vault folder with the master password and refuses a wrong one", async () => {
    const source = folderSource();
    expect(await unlockWithTyped(source.envelope, "senha errada")).toBeNull();
    const opened = await unlockWithTyped(source.envelope, cred.password);
    expect(opened?.slot.kind).toBe("password");
    await expectSampleNotes(source, opened!.dek);
  }, 60_000);

  it("opens a .sbackup with the recovery key typed loosely", async () => {
    const source = backupSource();
    const typed = `  ${cred.recoveryKey.toLowerCase().replace(/-/g, " - ")} `;
    const opened = await unlockWithTyped(source.envelope, typed);
    expect(opened?.slot.kind).toBe("recoveryKey");
    await expectSampleNotes(source, opened!.dek);
  }, 60_000);

  it("opens with the keyfile alone and with the keyfile plus its password", async () => {
    const source = folderSource();
    const keyfile = readFileSync(join(SAMPLE, cred.keyfile));
    const solo = await unlockWithKeyfile(source.envelope, keyfile, "");
    expect(solo?.slot.requiresPassword).toBe(false);

    // Only the slot that needs the password left: it must open with it and only with it
    const comboOnly = {
      ...source.envelope,
      keySlots: source.envelope.keySlots.filter((s) => s.requiresPassword),
    };
    expect(await unlockWithKeyfile(comboOnly, keyfile, "outra")).toBeNull();
    const combo = await unlockWithKeyfile(comboOnly, keyfile, cred.keyfilePassword);
    expect(combo?.slot.requiresPassword).toBe(true);
    expect(combo!.dek).toEqual(solo!.dek);
  }, 60_000);

  it("exports every note and attachment as a ZIP", async () => {
    const source = backupSource();
    const opened = await unlockWithTyped(source.envelope, cred.password);
    const payload = decryptPayload(source.envelope, opened!.dek);
    const { zip, missing } = await exportZip(source, opened!.dek, payload, LABELS);
    expect(missing).toEqual([]);
    const entries = unzipSync(zip);
    const names = Object.keys(entries);
    expect(names).toContain("notes.json");
    const att = names.find((n) => n.endsWith("/anexo.txt"))!;
    expect(att.startsWith("notes/")).toBe(true);
    expect(strFromU8(entries[att])).toBe(cred.attachmentText);
    const txt = names.find((n) => n.endsWith("Nota com anexo.txt"))!;
    expect(strFromU8(entries[txt])).toContain("Etiquetas: exemplo");
    // Every recovered note carries the line that keeps a browser from running scripts in it
    const pages = names.filter((n) => n.endsWith(".html"));
    expect(pages.length).toBe(payload.notes.length);
    for (const page of pages) {
      expect(strFromU8(entries[page])).toContain(`<head><meta charset="utf-8">${POLICY}<title>`);
    }
  }, 60_000);

  it("puts the no-script policy ahead of whatever the note holds", () => {
    const hostile = '<p>texto</p><script>alert(1)</script><img src="https://example.com/x.png" onerror="alert(2)">';
    const page = noteHtmlPage({ title: "</title><script>alert(0)</script>", contentHtml: hostile } as never, "Sem título");
    // The policy comes before the title and the note, so nothing of theirs is read ahead of it
    expect(page.indexOf(POLICY)).toBeGreaterThan(0);
    expect(page.indexOf(POLICY)).toBeLessThan(page.indexOf("<title>"));
    expect(page.indexOf(POLICY)).toBeLessThan(page.indexOf("<script>"));
    // The title is text; the note's own HTML is kept as it is, for the policy to restrain
    expect(page).toContain("<title>&lt;/title&gt;&lt;script&gt;alert(0)&lt;/script&gt;</title>");
    expect(page).toContain(hostile);
    expect(POLICY).toContain("default-src 'none'");
    expect(POLICY).not.toContain("script-src");
  });

  it("reaches the intermediate values credentials.json lists for people writing their own tool", async () => {
    const source = folderSource();
    const exp = cred.expected;
    const keyfile = readFileSync(join(SAMPLE, cred.keyfile));
    expect(toHex(await keyfileSecret(keyfile))).toBe(exp.keyfileSecretHex);
    expect(toHex(await keyfileSecret(keyfile, cred.keyfilePassword))).toBe(exp.keyfilePlusPasswordSecretHex);
    const opened = await unlockWithTyped(source.envelope, cred.password);
    expect(opened?.slot.id).toBe(exp.passwordSlotId);
    expect(toHex(opened!.dek)).toBe(exp.vaultKeyHex);
    const att = decryptPayload(source.envelope, opened!.dek)
      .notes.find((n) => n.title === exp.noteTitle)!.attachments[0];
    expect(att.filename).toBe(exp.attachmentFilename);
    expect(att.hash).toBe(exp.attachmentSha256);
  }, 60_000);

  it("takes an attachment left in clear in an encrypted vault only if its SHA-256 matches", async () => {
    const real = folderSource();
    const opened = await unlockWithTyped(real.envelope, cred.password);
    const att = decryptPayload(real.envelope, opened!.dek).notes.find((n) => n.attachments.length)!.attachments[0];
    const withBlob = (bytes: Uint8Array): Source => ({ envelope: real.envelope, blob: () => bytes });

    const leftover = await decryptAttachment(withBlob(strToU8(cred.attachmentText)), opened!.dek, att);
    expect(leftover?.intact).toBe(true);
    expect(strFromU8(leftover!.data)).toBe(cred.attachmentText);
    expect(await decryptAttachment(withBlob(strToU8("outro conteúdo")), opened!.dek, att)).toBeNull();
  }, 60_000);

  it("takes no attachment whose hash is not a SHA-256, so it cannot name a file outside the ZIP's folders", async () => {
    // A vault made by someone else: with no file name, the hash would be the name in the ZIP
    const data = strToU8("plantado");
    const export1 = (hash: unknown) => {
      const att = { hash, filename: "", mimeType: "text/plain", size: data.length };
      const note = { title: "Nota", contentHtml: "", plainText: "", tags: [], attachments: [att] };
      const payload = { notes: [note] } as unknown as Payload;
      const source = { envelope: { encrypted: false }, blob: () => data } as unknown as Source;
      return exportZip(source, null, payload, LABELS);
    };
    const good = "a".repeat(64);
    for (const hash of ["../../../fora.txt", "/tmp/fora.txt", `${good}/../../fora`, `${good}\n`, "", undefined, 5]) {
      const { zip, missing } = await export1(hash);
      expect(missing).toHaveLength(1);
      expect(Object.keys(unzipSync(zip)).sort()).toEqual(
        ["notes.json", "notes/001 - Nota.html", "notes/001 - Nota.txt"],
      );
    }
    // A real hash still names an attachment that has no file name
    const { zip, missing } = await export1(good);
    expect(missing).toEqual([]);
    expect(Object.keys(unzipSync(zip))).toContain(`notes/001 - Nota/${good}`);
  });

  it("rejects files that are not a vault", () => {
    expect(() => openSource(new Map([["x.txt", new TextEncoder().encode("{}")]]))).toThrow();
  });
});
