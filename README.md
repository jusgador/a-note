# A Note

Personal, lightweight, encrypted sticky-notes desktop app (**Classic Post-it** + **Google Keep** style), built with **Tauri v2 (Rust)** + **React + TypeScript + Tailwind CSS**. Bilingual interface (**English** & **Português (Brasil)**).

> **Português:** Aplicativo pessoal, leve e criptografado de notas estilo **Post-it Clássico** + **Google Keep**, feito com **Tauri v2 (Rust)** + **React + TypeScript + Tailwind CSS**, com interface bilíngue (**Inglês** e **Português**).

## Highlights / Destaques
- **Independent Vaults / Múltiplos cofres:** create **Encrypted** vaults (`Argon2id` + `XChaCha20-Poly1305` + *Recovery Key* + *Key Slots* for Keyfile, Windows Hello & FIDO2/YubiKey) or **Open** vaults (without password, with option to encrypt later).
- **Smart Hybrid Storage / Armazenamento Híbrido:**
  - `vault.snote`: single compact file for all notes, checklists, tags, and metadata.
  - `blobs/*.sblob`: immutable content-addressed attachments and images (ideal for cloud sync).
- **Floating Sticky Notes & Edge Docking / Post-its Flutuantes e Dock lateral:** pop out any note to your desktop, pin always-on-top, adjust opacity, or dock to the left/right screen edge.
- **Themes / Temas:** **Classic Post-it**, **Minimalist**, and **Modern Glass**.
- **Rich Editor (TipTap):** formatting, headings, lists, interactive checklists, code blocks, links, instant screenshot paste (`Ctrl+V`), and file attachments.
- **Cloud Sync & Backups / Sincronização e Backup:** Google Drive, OneDrive, and portable `.sbackup` archives.
- **Bilingual / Bilíngue:** automatic system language detection (**English** / **Português (Brasil)**) with instant switching in Settings.

## Development (Windows)
Prerequisites:
- Node.js + `pnpm`
- Rust (`rustup`)
- Microsoft Visual Studio C++ Build Tools (*Desktop development with C++* workload)

```powershell
pnpm install
pnpm tauri dev
```

## Production Build (.exe / .msi)
```powershell
pnpm tauri build
```
