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
* **Sync on your own terms (Bring Your Own Storage):** Point a vault to any folder managed by **Syncthing**, **Nextcloud**, **OwnCloud**, your **NAS / SMB share**, **Dropbox**, **Google Drive Desktop**, **OneDrive**, or a USB drive. A background file watcher automatically detects external changes and sync conflict copies, merging notes cleanly note-by-note.
* **Optional direct cloud sync (BYOC):** Connect directly to your own **Google Drive** or **OneDrive** using your own OAuth 2.0 Client ID (PKCE + local loopback) — still with zero-knowledge encryption, so the cloud provider only ever sees encrypted blobs.
* **Portable encrypted backups (`.sbackup`):** Export and restore any vault as a single `.sbackup` archive containing a SHA-256 integrity manifest, `vault.snote`, and `blobs/*.sblob` — keeping 100% of your encryption intact.

### Zero-Knowledge Cryptographic Architecture
* **Modern cryptography:** Key derivation via **Argon2id** (32 MiB memory, 3 iterations) paired with authenticated encryption using **XChaCha20-Poly1305**.
* **Encrypted metadata:** Not just note bodies — titles, tags, checklists, and attachment filenames are all encrypted inside `vault.snote`. Attachments are individually encrypted as content-addressed `blobs/<sha256>.sblob` files.
* **DEK / KEK separation with Key Slots:** A random Data Encryption Key (DEK) encrypts your vault, while independent **Key Slots** wrap that DEK. This lets you change your master password or add/revoke unlock methods instantly without re-encrypting your notes or attachments. Revocation syncs to your other devices, but it cannot reach copies made earlier: an old backup or a previous version kept by your cloud provider still opens with the password it had at the time.
* **Flexible hardware & biometric unlock (Key Slots):**
  * **Master Password** + automatically generated **Recovery Key**
  * **Keyfile** (`.skey` or any file, used standalone or as 2FA combined with your password)
  * **Windows Hello** (native PIN/biometrics sealed per device using Windows DPAPI)
  * **FIDO2 / YubiKey** (`hmac-secret` 100% offline via Windows native `webauthn.dll`)
* **Memory & runtime hygiene:** Sensitive keys are zeroized in memory on drop (`zeroize`), local OAuth tokens are sealed via Windows DPAPI, inactivity auto-lock and global "Lock All Vaults" shortcuts are built in, and locking a vault immediately hides/destroys all open floating sticky windows.
* **Open vaults when you want them:** You can also create unencrypted open vaults for non-sensitive notes, and enable encryption on them at any time.

---

## Features

* **Multiple Independent Vaults:** Keep work, personal, and sensitive notes in separate vaults (encrypted or open), each stored wherever you choose.
* **Floating Sticky Notes & Edge Docking:**
  * Pop any note out into a frameless, minimal desktop sticky window synced in real time with the main board.
  * **Always on Top** toggle and per-note / default **opacity** control.
  * **Edge Docking** (inspired by Stiki): dock a sticky note to the left or right edge of your screen so it collapses into a subtle tab and slides out on hover.
* **Rich Editor (TipTap):** Headings, text formatting, interactive checklists, code blocks, links, instant screenshot pasting (`Ctrl+V`), encrypted file attachments, tags, pinning, archiving, trash, and instant search.
* **Drag-and-Drop & Native Context Menus:** Reorder notes, archive, or move to trash via drag-and-drop, plus right-click context menus for notes and vaults.
* **Themes & Personalization:** Switch between **Classic Post-it**, **Minimalist**, and **Modern Glass** presets, add custom HEX colors, and configure global font family (`Sans`, `Hand`, `Monospace`) and text size.
* **Customizable Global Shortcuts:** Record your own system-wide hotkeys (Open/Hide Board, New Quick Floating Note, Lock All Vaults) with automatic Windows shortcut conflict detection.
* **Lightweight Desktop Footprint:** Built on Tauri v2 (Rust + native WebView2) with system tray support (`minimize to tray`), optional start with Windows, and hardware-friendly rendering.
* **Bilingual Interface:** Automatic system language detection with instant switching between **English** and **Português (Brasil)**.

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
pnpm tauri build
```

*(Or run `gerar-instalador.bat` on Windows. Installers will be generated under `src-tauri/target/release/bundle/`.)*

---

## Roadmap

* **Windows Desktop (v0.1.0):** Complete — multi-vault encryption, Key Slots (Password, Recovery Key, Keyfile, Windows Hello, FIDO2/YubiKey), floating edge-docked sticky notes, global shortcuts, `.sbackup`, folder sync/merge, and direct Google Drive / OneDrive OAuth sync.
* **Android (Planned):** Tauri v2 mobile client sharing the same Rust cryptographic core, sync engine, biometric unlock (Android Keystore), and YubiKey NFC/USB support.

---

## License

Copyright (C) 2026 Ricardo Campos

This program is free software: you can redistribute it and/or modify it under the terms of the **GNU General Public License** as published by the Free Software Foundation, either **version 3** of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the [LICENSE](LICENSE) file for the full text.
