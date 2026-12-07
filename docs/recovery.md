# Recovering a vault without A Note

> 🇧🇷 **[Leia em Português (Brasil)](recovery.pt-BR.md)**

If the app disappears, stops working or no longer installs, the notes of an encrypted vault can
still be recovered. The format is open and uses only public algorithms (Argon2id and
XChaCha20-Poly1305), with no server and nothing held by the author. To open the vault you need
**the vault file** and **one secret you hold** (the master password, the recovery key or the
keyfile).

This guide has three parts: what to keep now, how to recover, and the full format for anyone who
wants to write their own tool.

---

## 1. What to keep now

Recovery only works if you have these three things somewhere other than the device:

1. **A copy of the vault.** Any of these will do:
   * the vault folder (`vault.snote` + the `blobs/` folder, if there are attachments). On
     Windows it is in `Documents\A Note\<vault name>` by default;
   * a `.sbackup` backup (*Settings > Backup*);
   * the cloud folder, if the vault syncs with Google Drive, OneDrive, Syncthing, Nextcloud etc.

   On Android the vault lives in the app's private storage: if the phone is lost and the vault
   neither synced to a cloud nor had a `.sbackup` exported, there is nothing to recover.
2. **The recovery key** (`ANOTE-XXXX-XXXX-...`), written on paper or kept in a password manager.
   It is the path that always works: you may forget the password, and biometrics never leave the
   device (see [section 4](#4-methods-that-do-not-work-outside-the-app)).
3. **A copy of the recovery tool and of this guide**, next to the backup: the file
   [`recovery/anote-recovery.html`](../recovery/anote-recovery.html) (a single page that works
   offline) and this guide are enough; the whole [`recovery/`](../recovery/) folder if you like.
   That way you do not depend on the repository staying online.

Try it once: open the sample vault in the page (section 2), then a copy of your own vault.

---

## 2. How to recover

### Path 1: install A Note again

The simplest, when possible: install A Note (the same version or a newer one) on any Windows
computer, choose *Add vault > Open a vault folder on this computer* and point it at the vault folder, or restore the
`.sbackup`. The code is free software (GPL-3.0), so it can also be built from source by following
the [README](../README.md).

### Path 2: offline page in the browser (nothing to install)

[`recovery/anote-recovery.html`](../recovery/anote-recovery.html) is a single page with everything
inside it. It opens in any current browser (Firefox, Chrome, Edge, Safari), phones included, and
works offline: it is forbidden from reaching the network, so nothing you open leaves the device.

1. Download the file (on GitHub, the *Download raw file* button) or use the copy you kept, and
   double-click it. It follows the browser's language; the PT/EN buttons at the top switch it.
2. Pick the vault: the `.sbackup`, the `vault.snote` or, with *Choose vault folder*, the whole
   folder (so the attachments in `blobs/` come along). You can also drop them on the page.
3. Type the master password **or** the recovery key (capitals, spaces and dashes in the key do
   not matter), or pick the keyfile. Each attempt takes a few seconds, on purpose.
4. The notes show on screen, split into active, archived and trash, with search. Each
   attachment has a download button, and *Download everything (.zip)* hands over everything at
   once, laid out like the output of the script in path 3.

The page is built from [`recovery/web/`](../recovery/web/) with `pnpm build:recovery`. It uses
three open libraries (MIT license): `@noble/ciphers` (XChaCha20-Poly1305), `hash-wasm` (Argon2id)
and `fflate` (ZIP).

### Path 3: Python script (no app)

[`recovery/anote_recovery.py`](../recovery/anote_recovery.py) reads the vault and writes every
note, decrypted, to an ordinary folder. It works on Windows, macOS and Linux.

1. Install [Python 3](https://www.python.org/downloads/) (on Windows, tick *Add python.exe to
   PATH*).
2. Install the one library the script needs:
   ```powershell
   python -m pip install pynacl
   ```
3. Run the script on the vault folder, the `vault.snote` or the `.sbackup`:
   ```powershell
   python anote_recovery.py "D:\Backup\My vault" -o "D:\Recovered notes"
   ```
   It lists the vault's unlock methods and asks for the master password **or** the recovery key
   (either one; capitals, spaces and dashes in the key do not matter). Each attempt takes a few
   seconds, on purpose.

   With a keyfile:
   ```powershell
   python anote_recovery.py "D:\Backup\My vault" --keyfile "E:\mine.skey"
   ```
   If the keyfile was enrolled together with a password, the script asks for that password.

The result:

```text
Recovered notes/
├── notes.json                 # everything the vault holds, as readable JSON
├── notes/                     # active notes
│   ├── 001 - Title.txt        # title, tags, dates and the text
│   ├── 001 - Title.html       # the formatted note (opens in a browser)
│   └── 001 - Title/           # the note's attachments, under their original names
├── archived/                  # archived notes
└── trash/                     # notes in the trash
```

**To try it before you need it:** [`recovery/sample/`](../recovery/sample/) holds a sample vault
and, in `credentials.json`, the password (`exemplo de recuperação`), the recovery key and the
keyfile that open it. Open `exemplo.sbackup` in the page, or:

```powershell
python anote_recovery.py sample\exemplo.sbackup -o test
```

> ⚠️ What comes out of the page or the script is **not encrypted**. Recover on a computer you trust, copy what you
> need and delete the folder afterwards.

### Path 4: any other language

[Section 5](#5-the-format-in-detail) describes the whole format. Any language with Argon2id and
XChaCha20-Poly1305 (libsodium, for example, which exists for nearly all of them) opens the vault
in a few dozen lines. The Python script and [`recovery/web/core.ts`](../recovery/web/core.ts)
serve as references, and the sample vault comes with the expected value of every step, to check
your own tool (see [Checking your tool](#checking-your-tool)).

---

## 3. If recovery fails

* **"No match"**: the password is sensitive to capitals, accents and spaces, exactly as typed
  when it was created. Try the recovery key.
* **Older copy:** a password changed after the copy was made does not open that copy; the
  password of the time does. A revoked password still opens copies made before it was revoked.
* **Missing attachment:** the copy has `vault.snote` but not the `blobs/` folder. The notes come
  out whole; only that attachment is left out.
* **Damaged file:** if `vault.snote` was damaged, no key opens it. Look for another copy: the
  cloud's version history, an older `.sbackup`, another synced device, or a conflict copy made by
  the sync service (`vault (1).snote`, `vault-PCNAME.snote` and the like).

---

## 4. Methods that do not work outside the app

| Method | Outside A Note |
| --- | --- |
| Master password | ✅ works |
| Recovery key | ✅ works |
| Keyfile (alone or with a password) | ✅ works, if you have the **identical** file (one changed byte and it no longer does) |
| Windows Hello | ❌ the secret is sealed by Windows on that computer, for that account |
| Android biometrics | ❌ the secret stays in that phone's Keystore |
| FIDO2 key / YubiKey | ⚠️ in principle yes: with the same physical key and a FIDO2 tool (such as `python-fido2`), asking for the `hmac-secret` of credential `credentialIdB64` with salt `hmacSaltB64`, on RP `a-note.local`. No ready-made tool does this; prefer the recovery key |

A vault created with "physical key or biometrics" has no password: there, the recovery key is
the only independent way out.

---

## 5. The format in detail

### Files

| File | What it is |
| --- | --- |
| `vault.snote` | JSON (UTF-8) with the unlock methods and the encrypted notes |
| `blobs/<sha256>.sblob` | one attachment (encrypted, if the vault is); the name is the SHA-256 of the **decrypted** content |
| `*.sbackup` | an ordinary ZIP with `manifest.json`, `vault.snote` and `blobs/<sha256>.sblob` |

The `.sbackup`'s `manifest.json` lets you check that the copy is whole: `magic` is
`ANOTE_BACKUP_V1`, `vaultSha256` is the SHA-256 of the `vault.snote` inside the ZIP and
`blobHashes` lists the attachments. It is not needed to open the vault.

### `vault.snote`

```json
{
  "magic": "ANOTE_VAULT_V2",
  "version": 3,
  "vaultId": "…",
  "encrypted": true,
  "keySlots": [ { …slot… }, … ],
  "nonceB64": "…24 bytes, base64…",
  "ciphertextB64": "…encrypted notes, base64…"
}
```

An **open** (unencrypted) vault has `"encrypted": false`, an empty `keySlots` and the notes in
clear in `plaintextPayload`, in the same format as step 5 below. Its attachments are in clear
too: the `.sblob` is the file itself, with no header. `ANOTE_VAULT_V1` is the previous format,
the same as far as reading goes.

All base64 is standard (RFC 4648, with `+`, `/` and `=`).

### Slots (unlock methods)

Every method holds the same **vault key** (32 random bytes), encrypted with a key derived from
that method's secret:

```json
{
  "kind": "password",
  "label": "Master Password",
  "saltB64": "…16 bytes…",
  "nonceB64": "…24 bytes…",
  "wrappedDekB64": "…48 bytes: 32 of key + 16 of authentication…",
  "kdf": { "memoryKib": 65536, "iterations": 3, "parallelism": 1 },
  "requiresPassword": false
}
```

Without a `kdf` field (vaults from version 0.2.4 or earlier), use `memoryKib` 32768,
`iterations` 3, `parallelism` 1.

**The secret of each `kind`**, as bytes:

| `kind` | Secret |
| --- | --- |
| `password` | the password in UTF-8, exactly as typed (no trimming, no normalization) |
| `recoveryKey` | the key in upper case, keeping only `A-Z`, `0-9` and `-` (the rest removed), in ASCII: `ANOTE-XXXX-…` |
| `keyfile` without password | `SHA256("ANOTE_KEYFILE_ONLY_V1\0" ‖ SHA256(file))` |
| `keyfile` with `requiresPassword: true` | `SHA256("ANOTE_KEYFILE_PLUS_PASSWORD_V1\0" ‖ SHA256(file) ‖ "\0" ‖ password in UTF-8)` |
| `windowsHello`, `fido2Hmac` | a 32-byte secret only the device or the physical key can produce (section 4) |

(`‖` is concatenation; `\0` is the zero byte.)

### Step by step

1. Read `vault.snote` as JSON (from a `.sbackup`, take it out of the ZIP first).
2. Pick the slots whose kind matches the secret you have.
3. `kek = Argon2id(password = secret, salt = saltB64, memory = memoryKib KiB,
   passes = iterations, lanes = parallelism, output = 32 bytes)`, version 0x13, no secret key and
   no associated data.
4. `vault_key = XChaCha20-Poly1305-Decrypt(key = kek, nonce = the slot's nonceB64,
   ciphertext = wrappedDekB64)`, no associated data. If authentication fails, the secret does not
   belong to this slot: try the next one.
5. `notes = XChaCha20-Poly1305-Decrypt(key = vault_key, nonce = the envelope's nonceB64,
   ciphertext = ciphertextB64)`. The result is JSON:
   ```json
   {
     "notes": [
       {
         "id": "…", "title": "…", "contentHtml": "<p>…</p>", "plainText": "…",
         "tags": ["…"], "color": "yellow", "pinned": false, "archived": false,
         "deletedAt": null, "createdAt": "…", "updatedAt": "…",
         "attachments": [
           { "hash": "<sha256>", "filename": "photo.png", "mimeType": "image/png", "size": 1234 }
         ]
       }
     ]
   }
   ```
   A filled `deletedAt` means the note is in the trash; `archived: true`, that it is archived.
   `contentHtml` is the formatted note (the editor's HTML) and `plainText` the same text without
   formatting. Images pasted into a note are attachments; they are not inside the HTML.

   The JSON has other fields, used to sync between devices, that **can be ignored** when
   recovering: at the top, `version`, `vaultId`, `updatedAt`, `deletedNotes` (permanently
   deleted notes, only their id and date), `revokedKeySlots` (revoked methods) and
   `keySlotSeals` (fingerprints of the genuine slots); in each note, `revision`, `edits`,
   `sortOrder` and `layoutAt`; in each attachment, `id`, `isImage` and `createdAt`. A future
   version may add fields: ignore what you do not know.
6. Each attachment is in `blobs/<hash>.sblob`. If the file starts with the 8 bytes `ANOBLOB1`,
   the next 24 are the nonce and the rest is the ciphertext: decrypt it with XChaCha20-Poly1305
   and the vault key, no associated data. If it does not, it is an attachment left in clear,
   common in a cloud folder that held the vault before it was encrypted, or after an interrupted
   encryption (the app's sync encrypts such attachments when it finds them): use the file as it
   is. Either way, the SHA-256 of the result must equal `hash`; if it does not, the attachment is
   damaged.

### Checking your tool

The [`recovery/sample/`](../recovery/sample/) folder is a vault written by the app itself, with
made-up data. Its `credentials.json` holds the secrets that open it and, under `expected`, the
result of each step, so you can find which step your tool gets wrong:

| `expected` field | What it should match |
| --- | --- |
| `passwordSlotId` | the `id` of the `password` slot in `vault/vault.snote` |
| `passwordKekHex` | step 3 on that slot, with the password `password` |
| `keyfileSecretHex` | the secret of the file `exemplo.skey` alone |
| `keyfilePlusPasswordSecretHex` | the secret of the file with the password `keyfilePassword` |
| `vaultKeyHex` | the vault key (step 4), the same in every slot |
| `noteTitle`, `attachmentFilename`, `attachmentSha256` | the note with an attachment and the attachment, after steps 5 and 6; the attachment's content is `attachmentText` |

The same vault is in `exemplo.sbackup`, to test reading the ZIP. The recovery key `recoveryKey`
opens it too; try typing it in lower case and with spaces.

The tests in
[`src-tauri/src/recovery_recipe_tests.rs`](../src-tauri/src/recovery_recipe_tests.rs) follow these
steps, with the crypto libraries and the raw JSON, on a vault written by the app itself. If a
future version changes the format, those tests fail, and this guide, the page and the script
must be updated with it. The page and the script also have their own tests against the sample
vault (`recovery/web/core.test.ts`).
