// Decryption core of the offline recovery page. Follows docs/recovery.md step by step and
// never writes anything: it only reads the files the person picks.

import { xchacha20poly1305 } from "@noble/ciphers/chacha.js";
import { argon2id, createSHA256 } from "hash-wasm";
import { strToU8, unzipSync, zipSync, type Zippable } from "fflate";

export interface KdfParams {
  memoryKib: number;
  iterations: number;
  parallelism: number;
}

export interface KeySlot {
  id: string;
  kind: string;
  label: string;
  saltB64: string;
  nonceB64: string;
  wrappedDekB64: string;
  requiresPassword?: boolean;
  kdf?: KdfParams;
}

export interface Envelope {
  magic: string;
  version: number;
  encrypted: boolean;
  keySlots: KeySlot[];
  nonceB64?: string;
  ciphertextB64?: string;
  plaintextPayload?: Payload;
}

export interface Attachment {
  hash: string;
  filename: string;
  mimeType: string;
  size: number;
  isImage?: boolean;
}

export interface Note {
  id: string;
  title: string;
  contentHtml: string;
  plainText: string;
  tags: string[];
  color: string;
  pinned: boolean;
  archived: boolean;
  deletedAt: string | null;
  createdAt: string;
  updatedAt: string;
  attachments: Attachment[];
}

export interface Payload {
  notes: Note[];
  [key: string]: unknown;
}

/** The vault file and a way to reach its attachments, wherever they came from. */
export interface Source {
  envelope: Envelope;
  blob(hash: string): Uint8Array | undefined;
}

/** Slots written up to A Note 0.2.4 carry no `kdf`. */
export const LEGACY_KDF: KdfParams = { memoryKib: 32 * 1024, iterations: 3, parallelism: 1 };

const BLOB_MAGIC = "ANOBLOB1";
const decoder = new TextDecoder();
const encoder = new TextEncoder();

export function b64(text: string): Uint8Array {
  const bin = atob(text);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function isZip(bytes: Uint8Array): boolean {
  return bytes[0] === 0x50 && bytes[1] === 0x4b && bytes[2] === 0x03 && bytes[3] === 0x04;
}

export class NotAVaultError extends Error {}

export function parseEnvelope(bytes: Uint8Array): Envelope {
  let env: Envelope;
  try {
    env = JSON.parse(decoder.decode(bytes));
  } catch {
    throw new NotAVaultError("not JSON");
  }
  if (env?.magic !== "ANOTE_VAULT_V2" && env?.magic !== "ANOTE_VAULT_V1") {
    throw new NotAVaultError("bad magic");
  }
  return env;
}

/**
 * Builds a source from the picked files: one `.sbackup`, one `vault.snote` (attachments may be
 * picked along with it), or the whole vault folder. `files` maps a path to its bytes.
 */
export function openSource(files: Map<string, Uint8Array>): Source {
  for (const bytes of files.values()) {
    if (isZip(bytes)) {
      const entries = unzipSync(bytes);
      const vault = entries["vault.snote"];
      if (!vault) throw new NotAVaultError("no vault.snote in archive");
      return {
        envelope: parseEnvelope(vault),
        blob: (hash) => entries[`blobs/${hash}.sblob`],
      };
    }
  }
  const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
  const blobs = new Map<string, Uint8Array>();
  let vault: Uint8Array | undefined;
  for (const [path, bytes] of files) {
    const name = baseName(path);
    if (name === "vault.snote") vault = bytes;
    else if (name.endsWith(".sblob")) blobs.set(name.slice(0, -".sblob".length), bytes);
  }
  if (!vault) {
    // A lone file with another name (a renamed or conflict copy such as "vault (1).snote")
    const snotes = [...files].filter(([p]) => baseName(p).endsWith(".snote"));
    if (snotes.length === 1) vault = snotes[0][1];
  }
  if (!vault) throw new NotAVaultError("no vault.snote");
  return { envelope: parseEnvelope(vault), blob: (hash) => blobs.get(hash) };
}

export async function sha256(data: Uint8Array): Promise<Uint8Array> {
  const h = await createSHA256();
  h.init();
  h.update(data);
  return h.digest("binary");
}

export function toHex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function concat(...parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

export function recoverySecret(typed: string): Uint8Array {
  return encoder.encode(typed.trim().toUpperCase().replace(/[^A-Z0-9-]/g, ""));
}

export async function keyfileSecret(keyfile: Uint8Array, password?: string): Promise<Uint8Array> {
  const digest = await sha256(keyfile);
  if (password === undefined) {
    return sha256(concat(encoder.encode("ANOTE_KEYFILE_ONLY_V1\0"), digest));
  }
  return sha256(
    concat(
      encoder.encode("ANOTE_KEYFILE_PLUS_PASSWORD_V1\0"),
      digest,
      encoder.encode("\0"),
      encoder.encode(password),
    ),
  );
}

/** The vault key if `secret` opens this slot, otherwise null. */
export async function unwrapSlot(slot: KeySlot, secret: Uint8Array): Promise<Uint8Array | null> {
  const kdf = slot.kdf ?? LEGACY_KDF;
  const kek = await argon2id({
    password: secret,
    salt: b64(slot.saltB64),
    parallelism: kdf.parallelism,
    iterations: kdf.iterations,
    memorySize: kdf.memoryKib,
    hashLength: 32,
    outputType: "binary",
  });
  try {
    return xchacha20poly1305(kek, b64(slot.nonceB64)).decrypt(b64(slot.wrappedDekB64));
  } catch {
    return null;
  } finally {
    kek.fill(0);
  }
}

export interface Unlocked {
  dek: Uint8Array;
  slot: KeySlot;
}

/** Tries a typed secret as master password and as recovery key, cheapest slots first. */
export async function unlockWithTyped(env: Envelope, typed: string): Promise<Unlocked | null> {
  for (const slot of byCost(env.keySlots)) {
    let secret: Uint8Array;
    if (slot.kind === "password") secret = encoder.encode(typed);
    else if (slot.kind === "recoveryKey") secret = recoverySecret(typed);
    else continue;
    const dek = await unwrapSlot(slot, secret);
    if (dek) return { dek, slot };
  }
  return null;
}

/** Tries a keyfile on every keyfile slot; `password` is used on the slots that require one. */
export async function unlockWithKeyfile(
  env: Envelope,
  keyfile: Uint8Array,
  password: string,
): Promise<Unlocked | null> {
  const solo = await keyfileSecret(keyfile);
  const combo = password ? await keyfileSecret(keyfile, password) : null;
  for (const slot of byCost(env.keySlots.filter((s) => s.kind === "keyfile"))) {
    const secret = slot.requiresPassword ? combo : solo;
    if (!secret) continue;
    const dek = await unwrapSlot(slot, secret);
    if (dek) return { dek, slot };
  }
  return null;
}

function byCost(slots: KeySlot[]): KeySlot[] {
  const cost = (s: KeySlot) => {
    const k = s.kdf ?? LEGACY_KDF;
    return k.memoryKib * k.iterations;
  };
  return [...slots].sort((a, b) => cost(a) - cost(b));
}

export function decryptPayload(env: Envelope, dek: Uint8Array | null): Payload {
  if (!env.encrypted) {
    if (!env.plaintextPayload) throw new NotAVaultError("no payload");
    return env.plaintextPayload;
  }
  if (!dek || !env.nonceB64 || !env.ciphertextB64) throw new NotAVaultError("no ciphertext");
  const plain = xchacha20poly1305(dek, b64(env.nonceB64)).decrypt(b64(env.ciphertextB64));
  return JSON.parse(decoder.decode(plain));
}

export interface RecoveredFile {
  data: Uint8Array;
  /** False when the content does not match the SHA-256 recorded for it. */
  intact: boolean;
}

/**
 * Whether an attachment's hash is a SHA-256 as the app writes it. The hash is part of a file name
 * here (where the attachment is read, and what it is saved as when it has no name of its own),
 * and a vault can come from anyone: "../x" would reach a file outside the folder. The same check
 * is in recovery/anote_recovery.py.
 */
function isHash(hash: unknown): boolean {
  return typeof hash === "string" && /^[0-9a-f]{64}$/.test(hash);
}

export async function decryptAttachment(
  source: Source,
  dek: Uint8Array | null,
  att: Attachment,
): Promise<RecoveredFile | null> {
  if (!isHash(att.hash)) return null;
  const raw = source.blob(att.hash);
  if (!raw) return null;
  let data = raw;
  // An encrypted vault may still hold an attachment in clear (left over from the cloud or from
  // an interrupted encryption): no header, and its SHA-256 is already its name
  if (dek && decoder.decode(raw.subarray(0, 8)) === BLOB_MAGIC) {
    try {
      data = xchacha20poly1305(dek, raw.subarray(8, 32)).decrypt(raw.subarray(32));
    } catch {
      return null;
    }
  } else if (dek && toHex(await sha256(raw)) !== att.hash) {
    return null;
  }
  return { data, intact: toHex(await sha256(data)) === att.hash };
}

export type NoteState = "notes" | "archived" | "trash";

export function noteState(n: Note): NoteState {
  return n.deletedAt ? "trash" : n.archived ? "archived" : "notes";
}

export function safeName(text: string, fallback: string): string {
  // eslint-disable-next-line no-control-regex
  const name = text.replace(/[<>:"/\\|?*\x00-\x1f]/g, "_").replace(/^[\s.]+|[\s.]+$/g, "");
  return name.slice(0, 80) || fallback;
}

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/**
 * Goes first in the head of every recovered note. The note's HTML is written as it is in the
 * vault, and a vault can come from anyone: with this, the browser that opens the file runs no
 * script in it and loads nothing from anywhere. The same line is in anote_recovery.py.
 */
export const NOTE_PAGE_POLICY =
  `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">`;

export function noteHtmlPage(n: Note, untitled: string): string {
  const title = escapeHtml(n.title || untitled);
  return `<!DOCTYPE html><html><head><meta charset="utf-8">${NOTE_PAGE_POLICY}<title>${title}</title></head><body><h1>${title}</h1>${n.contentHtml}</body></html>`;
}

export interface ExportLabels {
  untitled: string;
  tags: string;
  created: string;
  updated: string;
}

/** Everything recovered, in the same layout as anote_recovery.py, as one ZIP. */
export async function exportZip(
  source: Source,
  dek: Uint8Array | null,
  payload: Payload,
  labels: ExportLabels,
): Promise<{ zip: Uint8Array; missing: string[] }> {
  const files: Zippable = {
    "notes.json": strToU8(JSON.stringify(payload, null, 2)),
  };
  const missing: string[] = [];
  const used = new Set<string>();
  const unique = (path: string) => {
    let candidate = path;
    for (let n = 2; used.has(candidate.toLowerCase()); n++) {
      const dot = path.lastIndexOf(".");
      candidate = dot > path.lastIndexOf("/") ? `${path.slice(0, dot)} (${n})${path.slice(dot)}` : `${path} (${n})`;
    }
    used.add(candidate.toLowerCase());
    return candidate;
  };

  for (const [i, n] of payload.notes.entries()) {
    const title = n.title || labels.untitled;
    const stem = unique(`${noteState(n)}/${String(i + 1).padStart(3, "0")} - ${safeName(title, "note")}`);
    const header =
      `${title}\n\n${labels.tags}: ${(n.tags ?? []).join(", ")}\n` +
      `${labels.created}: ${n.createdAt ?? ""}\n${labels.updated}: ${n.updatedAt ?? ""}\n\n`;
    files[`${stem}.txt`] = strToU8(header + (n.plainText ?? ""));
    files[`${stem}.html`] = strToU8(noteHtmlPage(n, labels.untitled));
    for (const att of n.attachments ?? []) {
      const rec = await decryptAttachment(source, dek, att);
      if (!rec) {
        missing.push(att.filename);
        continue;
      }
      files[unique(`${stem}/${safeName(att.filename, att.hash)}`)] = [rec.data, { level: 0 }];
    }
  }
  return { zip: zipSync(files, { level: 6 }), missing };
}
