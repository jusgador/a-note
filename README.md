# Anote e Note

Aplicativo pessoal, leve e criptografado de notas estilo **Post-it Clássico** + **Google Keep**, feito com **Tauri v2 (Rust)** + **React + TypeScript + Tailwind CSS**.

## Destaques do MVP (Fase 1)
- **Múltiplos cofres independentes:** crie cofres **Criptografados** (`Argon2id` + `XChaCha20-Poly1305` + *Recovery Key* + estrutura *Key Slots*) ou **Abertos (sem senha)** (com opção de ativar criptografia depois).
- **Armazenamento Híbrido Inteligente:**
  - `vault.snote`: arquivo único compacto com todas as notas, checklists, tags e metadados.
  - `blobs/*.sblob`: imagens e anexos imutáveis armazenados separadamente (evita reenvios grandes ao sincronizar com Google Drive Desktop / OneDrive).
- **Visual Post-it Clássico** (com presets alternáveis para **Minimalista** e **Moderno Vidro**).
- **Editor Rico (TipTap):** negrito, itálico, sublinhado, títulos, listas, checklists interativas, código, links, colagem direta de prints (`Ctrl+V`) e anexos de arquivos.
- **Bandeja do Sistema (*System Tray*):** minimiza para a bandeja ao fechar, atalho rápido para nova nota e bloqueio imediato de todos os cofres.

## Como rodar em desenvolvimento (Windows)
Pré-requisitos:
- Node.js + `pnpm`
- Rust (`rustup`)
- Microsoft Visual Studio C++ Build Tools (workload *Desktop development with C++*)

```powershell
pnpm install
pnpm tauri dev
```

## Build de produção (.exe / .msi)
```powershell
pnpm tauri build
```
