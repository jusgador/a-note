import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { unzipSync, strFromU8 } from "fflate";
import { describe, expect, it } from "vitest";

import {
  decryptAttachment,
  decryptPayload,
  exportZip,
  openSource,
  unlockWithKeyfile,
  unlockWithTyped,
  type Source,
} from "./core";

// Written by `cargo test write_recovery_sample -- --ignored`, i.e. by the app's own code
const SAMPLE = join(__dirname, "..", "sample");
const cred = JSON.parse(readFileSync(join(SAMPLE, "credentials.json"), "utf8"));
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
  }, 60_000);

  it("rejects files that are not a vault", () => {
    expect(() => openSource(new Map([["x.txt", new TextEncoder().encode("{}")]]))).toThrow();
  });
});
