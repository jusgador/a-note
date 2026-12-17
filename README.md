# A Note

[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
[![Platform: Windows](https://img.shields.io/badge/Platform-Windows-0078D6.svg)](#development-windows)
[![Built with Tauri v2](https://img.shields.io/badge/Built%20with-Tauri%20v2-FFC131.svg)](https://v2.tauri.app/)

> 🇧🇷 **[Leia este README em Português (Brasil)](README.pt-BR.md)**

**A Note** is a personal, lightweight, **self-hosted**, and **zero-knowledge encrypted** sticky-notes desktop application combining the tactile simplicity of **Classic Post-its** and **floating edge-docked notes** with the organization of **Google Keep** — built with **Tauri v2 (Rust)** + **React + TypeScript + Tailwind CSS**.

---

## Why A Note? Self-Hosted Ownership & Zero-Knowledge Encryption

Most note-taking apps force you into proprietary clouds, mandatory accounts, subscriptions, and servers that can read your data. **A Note was built on the opposite principle: you own your files, your storage, and your keys.**

### Truly Self-Hosted & Local-First
* **No vendor servers, no accounts, no telemetry:** A Note runs 100% locally on your machine. There is no central server behind the app.
* **Portable folder-based vaults:** Each vault is simply a self-contained folder on disk:
  ```text
  MyVault/
  ├── vault.snote          # Single encrypted file with all notes, checklists, tags & metadata
  └── blobs/               # Created only when you attach images or files (immutable blobs)
      └── <sha256>.sblob
  ```
* **Sync on your own terms (Bring Your Own Storage):** Point a vault to any folder managed by **Syncthing**, **Nextcloud**, **OwnCloud**, your **NAS / SMB share**, **Dropbox**, **Google Drive Desktop**, **OneDrive**, or a USB drive. A background file watcher automatically detects external changes and sync conflict copies, merging notes note-by-note. When the same note was edited on two devices in parallel, the later edit stays in place and the other one is kept as a separate "(Conflito/Conflict)" note, so neither text is lost.
* **Optional direct cloud sync (BYOC):** Connect directly to your own **Google Drive** or **OneDrive** using [your own OAuth 2.0 Client ID](docs/cloud-client-id.md) (PKCE + local loopback) — still with zero-knowledge encryption, so for an encrypted vault the provider only stores encrypted files (see [what stays visible](#security-limitations)). On Google, publish your project: while it is in "Testing", the authorization expires every 7 days and sync stops until you reconnect. Each vault uses one cloud at a time: you can switch, but the old copy stops where it is and your other devices have to switch too. Sync does not replace a `.sbackup` backup, because what you delete also disappears from the cloud.
* **Local network sync, no cloud (new, see [what is still untested](#security-limitations)):** A computer with A Note open answers, over HTTPS on your own network, the devices you paired with it through a QR code, read by A Note itself on the phone, or a pasted code (Settings > Accounts & devices > Local network). The device accepts only that computer's certificate, and the computer keeps only a digest of the device's token. It works on its own or together with a cloud: each link syncs independently, with the same note-by-note merge. Both have to be open on the same network at the same time, and Windows Firewall has to allow A Note on private networks.
* **Portable encrypted backups (`.sbackup`):** Export and restore any vault as a single `.sbackup` archive containing a SHA-256 manifest (it detects corruption, not deliberate tampering), `vault.snote`, and `blobs/*.sblob` — keeping 100% of your encryption intact.
* **Recoverable without the app:** the format is open and documented. If A Note ever stops working, [a short guide, an offline page that opens in any browser and a Python script](docs/recovery.md) decrypt a vault or `.sbackup` with the password, recovery key or keyfile.

### Zero-Knowledge Cryptographic Architecture
* **Modern cryptography:** Key derivation via **Argon2id** (64 MiB memory, 3 iterations) paired with authenticated encryption using **XChaCha20-Poly1305**.
* **Encrypted metadata:** Not just note bodies — titles, tags, checklists, and attachment filenames are all encrypted inside `vault.snote`. Attachments are individually encrypted as content-addressed `blobs/<sha256>.sblob` files.
* **DEK / KEK separation with Key Slots:** A random Data Encryption Key (DEK) encrypts your vault, while independent **Key Slots** wrap that DEK. This lets you change your master password or add/revoke unlock methods instantly without re-encrypting your notes or attachments. Revocation syncs to your other devices, but it cannot reach copies made earlier: an old backup or a previous version kept by your cloud provider still opens with the password it had at the time. The data key itself is not replaced, so revoking a password does not protect against someone who already had both that password and a copy of the vault. For that case there is **Change the password and the vault key**, which creates a new vault with a new key (see [Security limitations](#security-limitations)).
* **Flexible hardware & biometric unlock (Key Slots):**
  * **Master Password** + automatically generated **Recovery Key**
  * **Keyfile** (`.skey` or any file, used standalone or as 2FA combined with your password)
  * **Windows Hello** (native PIN/biometrics sealed per device using Windows DPAPI)
  * **FIDO2 / YubiKey** (`hmac-secret` 100% offline via Windows native `webauthn.dll`)
* **Memory & runtime hygiene:** The vault key is zeroized in memory on drop (`zeroize`); note text and typed passwords are ordinary memory while a vault is unlocked. On Windows, local OAuth tokens are sealed via Windows DPAPI, inactivity auto-lock and global "Lock All Vaults" shortcuts are built in, and locking a vault immediately hides/destroys all open floating sticky windows.
* **Open vaults when you want them:** You can also create unencrypted open vaults for non-sensitive notes, and enable encryption on them at any time.

---

## Features

* **Multiple Independent Vaults:** Keep work, personal, and sensitive notes in separate vaults (encrypted or open), each stored wherever you choose.
* **Floating Sticky Notes & Edge Docking:**
  * Pop any note out into a frameless, minimal desktop sticky window synced in real time with the main board.
  * **Always on Top** toggle and per-note / default **opacity** control.
  * **Edge Docking** (inspired by Stiki): dock a sticky note to the left or right edge of your screen so it collapses into a subtle tab and slides out on hover.
* **Rich Editor (TipTap):** Headings, text formatting, interactive checklists, code blocks, links, instant screenshot pasting (`Ctrl+V`), encrypted file attachments, tags, pinning, archiving, trash, and instant search.
* **Handwriting:** Write or draw on a full-screen sheet with a pen (such as the S Pen), a finger, or a mouse. Pen pressure sets the line width, a hand resting on the screen does not draw, and the page goes into the note as an image, encrypted like any other attachment. On Android, holding the S Pen's side button as the pen touches erases.
* **Drag-and-Drop & Native Context Menus:** Reorder notes, archive, or move to trash via drag-and-drop, plus right-click context menus for notes and vaults.
* **Themes & Personalization:** Switch between **Classic Post-it**, **Minimalist**, and **Modern Glass** presets, add custom HEX colors, and configure global font family (`Sans`, `Hand`, `Monospace`) and text size.
* **Customizable Global Shortcuts:** Record your own system-wide hotkeys (Open/Hide Board, New Quick Floating Note, Lock All Vaults) with automatic Windows shortcut conflict detection.
* **Lightweight Desktop Footprint:** Built on Tauri v2 (Rust + native WebView2) with system tray support (`minimize to tray`), optional start with Windows, and hardware-friendly rendering.
* **Bilingual Interface:** Automatic system language detection with instant switching between **English** and **Português (Brasil)**.

---

## Installing

The Windows installers (`.exe` and `.msi`) and the Android APK (`A.Note_<version>_android-arm64.apk`) are in the [latest release](../../releases/latest). Always use the latest version: older tags stay in the history only as a record, and earlier versions lack the security fixes made after them.

* **Windows:** the installers are not digitally signed, because the project has no code signing certificate. For that reason Windows SmartScreen shows "Windows protected your PC" when you open the installer: click **More info**, then **Run anyway**. Before that, check that the file is the one that was published, by comparing its SHA-256 with the one in the release notes:
  ```powershell
  Get-FileHash ".\A.Note_<version>_x64-setup.exe" -Algorithm SHA256
  ```
* **Android:** the APK is installed from outside a store, so Android asks you to allow "install unknown apps" for the app that opens the file (the browser or the file manager). The APK is signed with the project's own key; the certificate's SHA-256 is `0f57d02c3191eaa5573995b68dd9d735c509befa4c423ced36dbf4f27b05723e`, and you can check it with `apksigner verify --print-certs` before installing.

---

## Development (Windows)

### Prerequisites
* [Node.js](https://nodejs.org/) + [`pnpm`](https://pnpm.io/)
* [Rust](https://www.rust-lang.org/tools/install) (`rustup`)
* [Microsoft Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (*Desktop development with C++* workload)

### Run in Development Mode
```powershell
pnpm install
pnpm tauri dev
```

*(On Windows, you can also use the helper script `iniciar.bat`.)*

### Run Tests & Typecheck
```powershell
pnpm build
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
```

### Production Build (`.exe` / `.msi`)
```powershell
pnpm release
```

`pnpm release` runs `tauri build` with the build machine's folders (`C:\Users\<name>\...`, the project folder) removed from the binaries; a plain `pnpm tauri build` embeds them.

*(Or run `gerar-instalador.bat` on Windows. Installers will be generated under `src-tauri/target/release/bundle/`.)*

---

## Roadmap

* **Windows Desktop (v0.1.0):** Complete — multi-vault encryption, Key Slots (Password, Recovery Key, Keyfile, Windows Hello, FIDO2/YubiKey), floating edge-docked sticky notes, global shortcuts, `.sbackup`, folder sync/merge, and direct Google Drive / OneDrive OAuth sync.
* **Android (Beta):** The code is in this repository and builds; the app is a Tauri v2 client sharing the same Rust cryptographic core and sync engine. It was tested in December 2026 on one phone (Galaxy S23, Android 16), with the release build signed with the project's own key: creating vaults with and without a password, unlocking with the password, the Recovery Key, a keyfile, biometrics (Android Keystore) and security keys (YubiKey / FIDO2) over NFC and USB, attachments, backups, Google Drive and OneDrive sign-in and sync, and local network sync with a Windows computer. Security keys are compatible with those registered on Windows, both ways. A vault with two security keys was tested too, and so were a photo taken with the camera as an attachment and the Change the password and the vault key function. A photo taken with the camera passes through a file in the app's folder in Android/data, outside the vault, until it is in the note: the app deletes that file when it leaves the screen, and whatever is left there when it starts. Also tested on the phone: enrolling a new fingerprint (the app says the vault's biometric unlock was invalidated; the vault opens by another method and biometrics can be set up again), and a security key with a PIN that was enrolled on Windows without the option to require the PIN (the phone asks for the PIN and the vault opens). Writing by hand with the S Pen was tested on that phone too (a Galaxy S23 Ultra), including erasing by holding the side button as the pen touches.

---

## Security limitations

Known limits of the current version, so you can decide what to trust it with:

* **What stays visible outside the encryption.** For an encrypted vault, someone who can read the vault folder or the cloud folder sees: the vault's identifier; the size and date of `vault.snote`, which hint at how much text there is and when it last changed; how many attachments there are and their sizes; each attachment's file name, which is the SHA-256 of its unencrypted content (enough to confirm you hold a file they already have); and, for each unlock method, its kind (password, Recovery Key, keyfile, security key, Windows Hello or biometrics), its label and creation date, the Argon2id cost, whether a keyfile also asks for the password, whether a security key is used with its PIN, the security key's credential identifier, and the device name stored with a Windows Hello or biometrics slot (the computer's name or the phone's model). Open vaults are stored exactly as they are.
* **The app's own list of vaults is not encrypted.** It stays on the device, outside the vault folder and outside the cloud (`%APPDATA%\ANote\registry.json` on Windows; the app's private storage on Android). Someone who can read your files on that device sees in it: each vault's name and folder, whether it is encrypted, and when it was created and last opened; the cloud it syncs with, the name of the folder there, and the time and result of the last sync; the devices and computers you paired (name, network addresses, date); the app settings, including the Google Client ID and client secret if you entered your own; and where each floating sticky note sits on screen, by note identifier. No note text is in it. Account tokens and the local network secrets are kept apart, sealed by Windows DPAPI or the Android Keystore. Next to that list, in the `last-saved` folder, is the app's own copy of the last file it saved of each encrypted vault: encrypted with the vault's key like the vault itself, with the text of the notes and no attachments. It is deleted when you remove the vault from the list in the app, not when you delete the vault folder by hand.
* **Revoking is not re-keying; a separate function does that.** Changing the password or removing an unlock method does not change the key that encrypts the data. Anyone who had the old password *and* a copy of the vault file can still read later versions they get hold of, and could forge changes to it. If you think someone found out the password, use Settings > Protection > **Change the password and the vault key**: the app creates a new vault with a new key, copies the notes and attachments checking each one, and retires the old vault, which stays only to be checked and stops taking changes on every device. No unlock method is carried over: the new vault starts with the new password and a new Recovery Key. The rest is up to you: turn on sync in the new vault, bring it to your other devices, add keyfile, security key and biometrics again, and delete the old vault, its copies in the cloud and old backups. Whatever is only on another device at that moment does not go to the new vault: sync first. And what someone already copied stays readable to them: if the notes held passwords, change those too. Versions up to 0.2.7 refuse to open a retired vault.
* **With the vault unlocked, the ways to open it change without confirming the current password.** Whoever is at the app can change the password, add or remove a keyfile, a security key or biometrics, and create a new Recovery Key. This is on purpose: it is the way back for someone who forgot the password and unlocked the vault another way. Use auto-lock and lock the vault when you step away. The ways to open it and when each was added are shown in Settings > Protection.
* **Locking the vault closes its floating sticky notes at once.** This is on purpose: no decrypted text stays on screen for a locked vault. A sticky note saves by itself half a second after the last keystroke, so before locking the app asks the open sticky notes to save what they still hold and waits for them, for up to a second and a half; then it locks and closes them. What a sticky note could not save in that time is lost: that is the case when saving is failing, and the sticky note then shows why and a red dot.
* **A script inside the main window could do everything the interface does.** The main window can call every internal command: read the notes of unlocked vaults, change the password, delete notes. A floating sticky note window can call only the thirteen it needs (read and save a note whose identifier it has, attachments, its own window, the settings it is drawn with): a script there could not list the notes, change how the vault opens, export a backup, delete a vault or reach the cloud. What no window can do is name a file or a folder: a keyfile, a backup or a vault is only read from, or written to, a place you picked in a system dialog that the app's internal side opens, and the page never opens that dialog by itself. What keeps a foreign script from running there are two barriers: note text is cleaned before it reaches the screen (only plain text markup gets through), and the app's content policy accepts only its own scripts. There is no third barrier behind them. Notes can arrive from imported backups, shared vaults and synced folders; in an unencrypted vault, whoever writes to the folder writes whatever they want in them.
* **Someone who can write to the vault folder** cannot read an encrypted vault or add notes to it, but can damage it: delete files or put older ones in their place. An older `vault.snote` does not undo what a device had saved: for each encrypted vault the app keeps, outside the vault folder, its own copy of the last vault file it saved, and merges it back when you unlock. The newer notes return, a password you had already changed stays refused, the folder gets the whole vault again, and the app tells you the file was older. With the vault unlocked, the app merges the older file with what it has and saves the current version again. The limits: that copy sits in the app's own settings folder, so it does not stop someone who uses your account on the device; a device that never had the newer version has nothing to compare with; open vaults have no such copy; and attachments have none either (a deleted attachment file comes back only from another device or the cloud). It also means that putting an older file back yourself does not take the vault back in time: for that, restore a backup, which comes in as a separate vault. An attachment put in the place of another is refused when you open it, because the content is checked against the file's name. And a `vault.snote` the vault's key does not open (damaged, or written with another key) is not written over in a folder synced by another program: the app keeps it as `vault.snote.unreadable-*` and tells you in Settings > Sync. The same goes for a conflict copy (`vault (1).snote`) the key does not open. The app cannot read what is in those files; they are kept for you to decide.
* **Enabling encryption does not erase earlier copies.** Copies made while the vault was still open (old backups, the provider's version history or recycle bin) stay readable. If the app closes in the middle of enabling it, the attachments not yet encrypted stay unencrypted in the folder until the vault is unlocked again, when the app finishes encrypting them. And the first sync after enabling it still takes in the notes of the unencrypted copy that is in the cloud or on the paired computer: that is how what another device wrote before learning about the encryption gets in. They come in without replacing anything of yours: a note you do not have is added, and one that differs from yours comes in as a "(Conflict)" copy next to it, so whoever could write to that copy cannot change the text of a note of yours through it. Deletions and unlock methods in it are ignored, and after that sync unencrypted copies are refused.
* **A device that does not know about the encryption yet has its edits refused.** After enabling encryption, sync and unlock the vault on your other devices before editing on them again. If one of them goes on saving the vault unencrypted in a folder synced by another program, the app refuses that version, because nothing proves who wrote it: it stays in the folder as `vault.snote.rejected-*` or as a conflict copy (`vault (1).snote`), and Settings > Sync warns you, naming the file. The edits made in it do not enter the vault by themselves. To get them back, use **See the notes of this copy** in that warning: the app shows which notes the file would bring and, if you confirm, adds the notes the vault does not have and adds the ones that differ as "(Conflict)" copies next to yours. Nothing the vault has is replaced or deleted; what the file says about deletions and unlock methods is ignored; an attachment comes along only if its file is in the vault folder and is what its name says; and the refused file, which holds the notes unencrypted, is deleted at the end. Nothing proves who wrote that file: bring the notes in only if they are yours. A file the vault's key does not open (`vault.snote.unreadable-*`) cannot be read this way.
* **OneDrive keeps the unencrypted copy.** After you enable encryption on a vault synced to OneDrive, the earlier `vault.snote` and attachments go to the OneDrive recycle bin, where they stay readable. Empty the recycle bin at onedrive.com afterwards. Google Drive deletes them permanently.
* **Encrypted vault with no password.** When creating a vault you can choose "Security key or biometrics": it starts with the Recovery Key alone and opens day to day with a security key (FIDO2, on Windows, or over NFC/USB on Android), Windows Hello or biometrics. With no password there is nothing to guess from a copy of the file; in exchange, losing both the security key and the Recovery Key means losing the vault. The app does not let you remove the last method that works outside the device (Windows Hello and biometrics are tied to it).
* **Forged unlock methods are ignored, with one exception.** The list of methods sits outside the encryption, but the encrypted content keeps a seal of each one: whatever someone adds or alters in the vault folder or in the cloud, without the key, is discarded. Vaults saved before v0.2.5 do not have these seals yet; the first time they are opened, the methods in the file are taken as found. A forged method does not open the vault: at most it delays an unlock attempt.
* **Minimum password length is 4 characters.** Use a long one: the vault file can be attacked offline. When you choose the password, the app shows an estimate of its strength, but does not refuse any.
* **Old copies keep the old cost.** Vaults created up to v0.2.4 used Argon2id with 32 MiB. The password moves to 64 MiB the first time you unlock the vault with it; the recovery key, the first time you use it. The change reaches your other devices through sync. Earlier copies of `vault.snote` (backups, cloud version history) keep the old cost. After this upgrade, devices running v0.2.4 or earlier can no longer open the vault until they are updated.
* **The connection to Google Drive and OneDrive uses classical TLS** (no post-quantum key exchange). Notes already travel encrypted; what someone recording the traffic today could read in the future are the OAuth tokens and the names and sizes of the files. Disconnecting the Google Drive account in A Note cancels the authorization at Google, and old tokens stop working. For OneDrive the app cannot cancel it: after disconnecting, remove A Note's access at account.live.com/consent/Manage.
* **Windows Hello** is a confirmation prompt; the secret it releases is protected by Windows DPAPI (your Windows account), not by biometric hardware.
* **Android:** OAuth tokens are sealed with an AES-256-GCM key of the Android Keystore, with no fingerprint needed so sync keeps working with the app in the background; tokens saved by v0.2.5 or earlier are sealed the next time they are read. Tested on one phone: the token file is sealed, and after the app is force-closed and opened again, sync goes on with no new sign-in. A Note does not sync while it is closed, because that would need the vault key outside the app's memory: it syncs when the app leaves the screen and when you come back to it. Changes that could not be sent are flagged in the vault list and in Settings > Sync, and go out as soon as the vault is unlocked.
* **Local network sync** was tested by automated tests (a server and a device on the same computer, over real HTTPS) and between a Windows computer and one phone on the same Wi-Fi: reading the QR code in the app, pairing, syncing an encrypted vault both ways, bringing one of the computer's vaults to the phone, attachments both ways, a sync with the vault locked on the computer (the edits of both sides were there on unlock, with no conflict copy), and the computer not answering, with A Note's server stopped on it (the note stays on the phone, the app says so, and it arrives by itself when the server is back). Also tested: changing networks on the phone (Wi-Fi to mobile data and back), and the computer off the network for a few minutes, with its Wi-Fi turned off; in both, the note written meanwhile reached the computer by itself after the network was back. Not tested yet: the computer actually turned off or restarted, and the computer's address changing (the phone looks for it at the addresses from the pairing and at its `name.local`). The first time local network sync is turned on, Windows Firewall asks whether to allow A Note; the app gives no notice before that. Every paired device sees all of the computer's vaults. The Android QR reader decodes on the device itself with zxing-cpp (Apache-2.0), without Google Play Services and without sending anything anywhere. A paired device reads the computer's vaults as they are on disk: an unencrypted vault reaches it in clear. With the vault unlocked on the computer, everything the device sends is checked with the vault's key; with the vault locked nothing can be checked, and the `vault.snote` it sends takes the place of the one there, provided the device started from its current version. The key exchange of this HTTPS is the classic one (X25519).
* **Cloud sync** was tested against real Google Drive and OneDrive accounts (v0.2.3), on Windows and on one phone. Syncing two devices through the same account was tested on Google Drive (two computers, v0.2.3); on OneDrive, only against a simulated provider. Bringing a vault back to the account after switching accounts or Client ID was tested on Google Drive, on one phone; on OneDrive it was not. Two fixes have only run against the simulated provider: replacing a damaged attachment in the cloud with another device's good copy, and the rule by which the notes of the unencrypted copy come in without replacing anything on the first sync after enabling encryption.
* **Compatibility:** vaults saved by v0.2.0 or later use a new file signature. v0.1.0 refuses to open them; update every device. The rule holds for every change of format: when a device with a newer app saves the vault in a format the app on another device does not know, that other device refuses to read that file or to write over it, and asks for the update, instead of damaging what the newer app saved. Through the cloud and the local network, the outdated device's own vault stays as it was, and everything is merged after the update. In a folder synced by another program, the new file arrives over the old one: the vault no longer opens there until the app is updated, and a note being edited at that moment is not saved (the app shows why and keeps the note open, so you can copy the text).

---

## License

Copyright (C) 2026 Ricardo Campos

This program is free software: you can redistribute it and/or modify it under the terms of the **GNU General Public License** as published by the Free Software Foundation, either **version 3** of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the [LICENSE](LICENSE) file for the full text.

The third-party components shipped inside the app, each under its own license, are listed with their notices and license texts in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) and in the app, under Settings → About & Licenses.
