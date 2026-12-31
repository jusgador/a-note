#!/usr/bin/env python3
"""Recover the notes and attachments of an A Note vault without the app.

Reads a vault folder, a vault.snote file or a .sbackup archive, asks for the master password,
the recovery key or a keyfile, and writes every note (HTML and plain text) and every
attachment, decrypted, to an output folder. It never writes to the vault itself.

Needs Python 3.8+ and one library:  pip install pynacl
Usage:  python anote_recovery.py <vault folder | vault.snote | backup.sbackup> [-o folder]
        [--keyfile file.skey]

The format is described in docs/recovery.md, which is enough to write this again in any
language with Argon2id and XChaCha20-Poly1305.
"""

import argparse
import base64
import getpass
import hashlib
import json
import locale
import os
import re
import sys
import zipfile

try:
    from nacl import bindings, pwhash
except ImportError:
    sys.exit("Instale a biblioteca PyNaCl / Install PyNaCl:  pip install pynacl")

PT = (locale.getlocale()[0] or os.environ.get("LANG", "")).lower().startswith("pt")


def t(pt, en):
    return pt if PT else en


LEGACY_KDF = {"memoryKib": 32 * 1024, "iterations": 3, "parallelism": 1}


def b64(text):
    return base64.b64decode(text)


def xchacha_decrypt(key, nonce, ciphertext):
    """XChaCha20-Poly1305 without associated data; raises if the key is wrong."""
    return bindings.crypto_aead_xchacha20poly1305_ietf_decrypt(ciphertext, None, nonce, key)


def unwrap_slot(slot, secret):
    """The vault key (32 bytes) if `secret` opens this slot, otherwise None."""
    kdf = slot.get("kdf") or LEGACY_KDF
    if kdf["parallelism"] != 1:
        # libsodium only does 1 lane; A Note has always used 1
        print(t("Slot com paralelismo %d ignorado.", "Skipping slot with parallelism %d.")
              % kdf["parallelism"])
        return None
    kek = pwhash.argon2id.kdf(
        32, secret, b64(slot["saltB64"]),
        opslimit=kdf["iterations"], memlimit=kdf["memoryKib"] * 1024,
    )
    try:
        return xchacha_decrypt(kek, b64(slot["nonceB64"]), b64(slot["wrappedDekB64"]))
    except Exception:
        return None


def recovery_secret(typed):
    return re.sub(r"[^A-Z0-9-]", "", typed.strip().upper())


def keyfile_secret(keyfile_bytes, password=None):
    digest = hashlib.sha256(keyfile_bytes).digest()
    if password is None:
        return hashlib.sha256(b"ANOTE_KEYFILE_ONLY_V1\0" + digest).digest()
    return hashlib.sha256(
        b"ANOTE_KEYFILE_PLUS_PASSWORD_V1\0" + digest + b"\0" + password.encode("utf-8")
    ).digest()


def is_hash(sha):
    """Whether an attachment's hash is a SHA-256 as the app writes it.

    The hash is part of a file name here (where the attachment is read, and what it is saved as
    when it has no name of its own), and a vault can come from anyone: "../x" would reach a file
    outside the folder. The same check is in recovery/web/core.ts.
    """
    return isinstance(sha, str) and re.fullmatch(r"[0-9a-f]{64}", sha) is not None


class Source:
    """A vault folder, a lone vault.snote or a .sbackup (a ZIP with the same files)."""

    def __init__(self, path):
        self.zip = None
        self.folder = None
        if zipfile.is_zipfile(path):
            self.zip = zipfile.ZipFile(path)
            self.vault_bytes = self.zip.read("vault.snote")
        else:
            if os.path.isdir(path):
                path = os.path.join(path, "vault.snote")
            self.folder = os.path.dirname(os.path.abspath(path))
            with open(path, "rb") as f:
                self.vault_bytes = f.read()

    def blob(self, sha):
        if not is_hash(sha):
            return None
        name = "blobs/%s.sblob" % sha
        try:
            if self.zip:
                return self.zip.read(name)
            with open(os.path.join(self.folder, "blobs", sha + ".sblob"), "rb") as f:
                return f.read()
        except (KeyError, OSError):
            return None


def open_vault(env, keyfile_path):
    """Asks for secrets until one opens a slot; returns the vault key."""
    slots = env.get("keySlots", [])
    kinds = {s["kind"] for s in slots}
    print(t("Métodos de desbloqueio neste cofre:", "Unlock methods in this vault:"))
    for s in slots:
        print("  - %s (%s)" % (s.get("label", ""), s["kind"]))
    if kinds and kinds <= {"windowsHello", "fido2Hmac"}:
        print(t("Windows Hello não sai do aparelho onde foi cadastrado. Para a chave FIDO2, veja "
                "docs/recovery.pt-BR.md.",
                "Windows Hello never leaves the device it was enrolled on. For a FIDO2 key, see "
                "docs/recovery.md."))

    if keyfile_path:
        with open(keyfile_path, "rb") as f:
            kf = f.read()
        for slot in (s for s in slots if s["kind"] == "keyfile"):
            if slot.get("requiresPassword"):
                pwd = getpass.getpass(t("Senha usada junto com o arquivo-chave \"%s\": ",
                                        "Password used with the keyfile \"%s\": ")
                                      % slot.get("label", ""))
                dek = unwrap_slot(slot, keyfile_secret(kf, pwd))
            else:
                dek = unwrap_slot(slot, keyfile_secret(kf))
            if dek:
                return dek
        sys.exit(t("O arquivo-chave não abriu nenhum slot.", "The keyfile opened no slot."))

    typed_slots = [s for s in slots if s["kind"] in ("password", "recoveryKey")]
    if not typed_slots:
        sys.exit(t("Este cofre não tem senha nem chave de recuperação: use --keyfile.",
                   "This vault has no password or recovery key: use --keyfile."))
    while True:
        typed = getpass.getpass(t("Senha-mestra ou chave de recuperação (vazio para sair): ",
                                  "Master password or recovery key (empty to quit): "))
        if not typed:
            sys.exit(1)
        print(t("Verificando (alguns segundos por método)...", "Checking (a few seconds each)..."))
        for slot in typed_slots:
            if slot["kind"] == "password":
                secret = typed.encode("utf-8")
            else:
                secret = recovery_secret(typed).encode("ascii")
            dek = unwrap_slot(slot, secret)
            if dek:
                print(t("Aberto com: %s", "Opened with: %s") % slot.get("label", slot["kind"]))
                return dek
        print(t("Não abriu. Confira maiúsculas, acentos e espaços.",
                "No match. Check capitals, accents and spaces."))


def safe_name(text, fallback):
    name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", text).strip(" .")[:80]
    return name or fallback


def unique(path):
    base, ext = os.path.splitext(path)
    n = 2
    while os.path.exists(path):
        path = "%s (%d)%s" % (base, n, ext)
        n += 1
    return path


# Goes first in the head of every recovered note. The note's HTML is written as it is in the
# vault, and a vault can come from anyone: with this, the browser that opens the file runs no
# script in it and loads nothing from anywhere. The same line is in recovery/web/core.ts.
NOTE_PAGE_POLICY = (
    '<meta http-equiv="Content-Security-Policy" '
    "content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">"
)


def html_page(title, body):
    esc = title.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    return ('<!DOCTYPE html><html><head><meta charset="utf-8">%s<title>%s</title></head>'
            "<body><h1>%s</h1>%s</body></html>" % (NOTE_PAGE_POLICY, esc, esc, body))


def export(payload, source, dek, out):
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, "notes.json"), "w", encoding="utf-8") as f:
        json.dump(payload, f, ensure_ascii=False, indent=2)

    notes = payload.get("notes", [])
    missing = 0
    for i, note in enumerate(notes, 1):
        state = "trash" if note.get("deletedAt") else "archived" if note.get("archived") else "notes"
        title = note.get("title") or t("Sem título", "Untitled")
        folder = os.path.join(out, state)
        os.makedirs(folder, exist_ok=True)
        stem = unique(os.path.join(folder, "%03d - %s" % (i, safe_name(title, "nota"))))
        header = "%s\n\n%s: %s\n%s: %s\n%s: %s\n\n" % (
            title,
            t("Etiquetas", "Tags"), ", ".join(note.get("tags", [])),
            t("Criada", "Created"), note.get("createdAt", ""),
            t("Alterada", "Updated"), note.get("updatedAt", ""),
        )
        with open(stem + ".txt", "w", encoding="utf-8") as f:
            f.write(header + note.get("plainText", ""))
        with open(stem + ".html", "w", encoding="utf-8") as f:
            f.write(html_page(title, note.get("contentHtml", "")))

        for att in note.get("attachments", []):
            data = source.blob(att.get("hash"))
            if data is None:
                missing += 1
                print(t("Anexo ausente: %s", "Missing attachment: %s") % att.get("filename"))
                continue
            if dek is not None and data[:8] == b"ANOBLOB1":
                try:
                    data = xchacha_decrypt(dek, data[8:32], data[32:])
                except Exception:
                    print(t("Anexo danificado: %s", "Damaged attachment: %s") % att.get("filename"))
                    continue
            elif dek is not None and hashlib.sha256(data).hexdigest() != att["hash"]:
                # Without the header it can only be an attachment left in clear (cloud leftover,
                # interrupted encryption), whose SHA-256 is its name
                print(t("Anexo com cabeçalho inválido: %s", "Bad attachment header: %s")
                      % att.get("filename"))
                continue
            if hashlib.sha256(data).hexdigest() != att["hash"]:
                print(t("Aviso: o anexo %s não confere com o hash.",
                        "Warning: attachment %s does not match its hash.") % att.get("filename"))
            os.makedirs(stem, exist_ok=True)
            target = unique(os.path.join(stem, safe_name(att.get("filename", ""), att["hash"])))
            with open(target, "wb") as f:
                f.write(data)

    print(t("%d notas recuperadas em %s", "%d notes recovered to %s") % (len(notes), out))
    if missing:
        print(t("%d anexos não foram encontrados.", "%d attachments were not found.") % missing)


def main():
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=t(
        "Recupera as notas de um cofre do A Note sem o aplicativo.",
        "Recovers the notes of an A Note vault without the app."))
    ap.add_argument("source", help=t("pasta do cofre, vault.snote ou .sbackup",
                                     "vault folder, vault.snote or .sbackup"))
    ap.add_argument("-o", "--out", default="anote-recuperado",
                    help=t("pasta de saída", "output folder"))
    ap.add_argument("--keyfile", help=t("arquivo-chave (.skey ou outro)", "keyfile (.skey or other)"))
    args = ap.parse_args()

    source = Source(args.source)
    env = json.loads(source.vault_bytes)
    if env.get("magic") not in ("ANOTE_VAULT_V1", "ANOTE_VAULT_V2"):
        sys.exit(t("Não é um cofre do A Note.", "Not an A Note vault."))

    if not env.get("encrypted"):
        payload, dek = env["plaintextPayload"], None
    else:
        dek = open_vault(env, args.keyfile)
        payload = json.loads(xchacha_decrypt(dek, b64(env["nonceB64"]), b64(env["ciphertextB64"])))
    export(payload, source, dek, args.out)
    print(t("Atenção: a pasta de saída NÃO está cifrada.", "Note: the output folder is NOT encrypted."))


if __name__ == "__main__":
    main()
