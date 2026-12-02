# Plano do Projeto — A Note

Aplicativo pessoal, leve, criptografado e personalizável de notas estilo **Post-it Clássico** + **Google Keep** + **Stiki** para **Windows** (e futuramente **Android**), desenvolvido em `d:\dev\Notes`.

---

## 1. Visão Geral e Decisões Aprovadas

* **Nome do App:** **A Note** (anteriormente *Anote e Note*)
* **Referência inspiradora:** [frypan05/Stiki-Releases](https://github.com/frypan05/Stiki-Releases) (leveza Tauri/Rust, post-its destacáveis, *Always on Top*, recolhimento na borda lateral com *hover*) + experiência de organização do **Google Keep**.
* **Stack Tecnológica:**
  * **Backend:** **Tauri v2 (Rust)** — leve no Windows (WebView2 nativo, ~38 MB RAM em uso) e preparado para **Android** na Fase 4.
  * **Frontend:** **React 18 + Vite + TypeScript + Tailwind CSS + TipTap (ProseMirror) + Lucide Icons**.
* **Visual Padrão:** **Post-it Clássico** (cores de papel, dobra no canto, sombras táteis), com presets alternáveis para **Minimalista** e **Moderno (Vidro)**.
* **Armazenamento Híbrido Inteligente (Multi-cofre):**
  ```text
  MeuCofre/
  ├── vault.snote        # 1 arquivo com todas as notas, checklists, tags e metadados (~KB a poucos MB)
  └── blobs/             # Criada somente quando houver imagens/anexos (arquivos imutáveis)
      └── <sha256>.sblob
  ```
  * Suporte a **múltiplos cofres** (criptografados ou abertos sem senha).
  * Nuvem prioritária: **Google Drive** e **OneDrive**.
* **Segurança (*Zero-Knowledge* + *Key Slots*):**
  * `Argon2id` (32 MiB, 3 iterações) + `XChaCha20-Poly1305` (DEK separada da KEK).
  * Estrutura de múltiplos *Key Slots* (`Password`, `RecoveryKey`, `Keyfile`, `WindowsHello`, `Fido2Hmac`).
  * Metadados (títulos, tags, nomes de anexos) permanecem cifrados.
* **Atalhos Globais:** 100% personalizáveis, desativáveis individualmente e com detecção de conflitos no Windows.

---

## 2. Mapa Atual do Código (`d:\dev\Notes`)

### Backend Rust (`src-tauri/src/`)
* `models.rs` — Estruturas de `Note`, `AttachmentMeta`, `VaultPayload`, `KeySlot` (`Password`, `RecoveryKey`, `Keyfile`, `WindowsHello`, `Fido2Hmac` com metadados opcionais retrocompatíveis), `KeySlotInfo`, `VaultFileEnvelope`, `AppSettings`, `OAuthClientSettings`, `CloudSyncConfig`, `BackupManifest`, `SyncMergeReport`, `ShortcutConfig`, `CustomColor`, `DockSettings`, `StickyWindowState` e testes de retrocompatibilidade.
* `crypto.rs` — Motor criptográfico (`Argon2id`, `XChaCha20-Poly1305`, `Dek` com `ZeroizeOnDrop`, `create_key_slot_bytes`, `try_unwrap_key_slot_bytes`, `derive_keyfile_secret` solo ou 2FA, `generate_keyfile_content`, `generate_recovery_key`, `encrypt_blob`/`decrypt_blob` com magic `ANOBLOB1`, e testes unitários).
* `dpapi.rs` — Proteção local de segredos via Windows DPAPI (`CryptProtectData`/`CryptUnprotectData`) para tokens OAuth e vínculos do Windows Hello.
* `keyslots.rs` — Gerenciamento dos novos Key Slots: geração/desbloqueio por **Arquivo-Chave (`.skey` ou qualquer arquivo, sozinho ou 2FA com senha)**, **Windows Hello** (WinRT `IUserConsentVerifierInterop::RequestVerificationForWindowAsync` com `HWND` + DPAPI por máquina) e **FIDO2 / YubiKey (`hmac-secret` 100% offline via `webauthn.dll` nativo do Windows)**.
* `backup.rs` — Exportação, inspeção e restauração de backup único portátil (`.sbackup`) contendo `manifest.json` (com SHA-256 de verificação) + `vault.snote` + `blobs/*.sblob` preservando 100% da criptografia *Zero-Knowledge*.
* `watcher.rs` — Monitor de arquivos em segundo plano (`notify` com debounce) que detecta alterações externas em `vault.snote` e cópias de conflito em pastas sincronizadas, disparando merge automático e atualização ao vivo no mural e nos Post-its flutuantes.
* `cloud.rs` — Conector direto OAuth 2.0 desktop com **PKCE (`S256`)** + loopback efêmero (`127.0.0.1`) + abertura do navegador via `ShellExecuteW` para **Google Drive API v3** (`drive.file`) e **Microsoft Graph / OneDrive** (`Files.ReadWrite` + `offline_access`), tokens cifrados com DPAPI, seleção/criação/importação de pastas, sync bidirecional com merge nota-por-nota, frequência configurável (segundos/minutos + sync ao salvar) e sincronização incremental de `blobs/*.sblob`.
* `vault.rs` — `VaultManager` (múltiplos cofres, `registry.json`, armazenamento híbrido `vault.snote` + `blobs/`, controle de hash em disco, merge automático pré-escrita e externo via `merge_payloads_detailed`, gestão de Key Slots e integração de backup/nuvem).
* `sticky.rs` — Gerenciador de janelas Post-it destacáveis (`sticky-<note_id>` frameless e transparentes), posicionamento e recolhimento na borda lateral estilo **Stiki** (compatível com DPI e múltiplos monitores), restauração ao iniciar/destravar e ocultação/destruição segura ao trancar cofres.
* `shortcuts.rs` — Registro, normalização e detecção de conflitos de atalhos globais (`tauri-plugin-global-shortcut`) com execução das ações (Abrir/Ocultar Mural, Nova Nota Rápida Flutuante, Trancar Todos os Cofres).
* `commands.rs` — Comandos IPC Tauri expostos ao frontend (cofres, notas, anexos, stickies, atalhos, backup `.sbackup`, merge de pasta, Key Slots avançados e nuvem OAuth) e eventos em tempo real (`note:updated`, `note:deleted`, `settings:updated`, `sticky:state-updated`, `vault:locked`, `vault:notes-reloaded`).
* `lib.rs` — Inicialização Tauri v2, `tauri-plugin-dialog`, `tauri-plugin-global-shortcut`, `tauri-plugin-autostart`, **System Tray**, watchers iniciais de pastas sincronizadas, restauração de post-its abertos e comportamento `minimize_to_tray`.

### Frontend React (`src/`)
* `types.ts` — Tipagens TypeScript (incluindo `KeySlotInfo`, `CloudSyncConfig`, `OAuthClientSettings`, `BackupManifest`, `AuthCapabilities` e `VaultNotesReloadedEvent`), paleta de 8 cores padrão + resolvedor inteligente de cores customizadas (HEX) e helper de tipografia global.
* `api.ts` — Wrapper tipado de todos os comandos Tauri, seletores nativos de pasta/abrir/salvar arquivo, cache em memória de blobs decifrados e listeners de eventos em tempo real entre janelas.
* `main.tsx` — Roteador multi-janela (`/` para o mural principal `<App />`, `/?mode=sticky&vaultId=...&noteId=...` para `<StickyWindowApp />`).
* `App.tsx` — Shell principal multi-cofre (sidebar de cofres com badge de nuvem e atalho de restaurar `.sbackup`, botão de sync na topbar, sync periódico automático, busca instantânea, grade de post-its com seção Fixadas, criação rápida de post-it flutuante, sincronização em tempo real e bloqueio automático por inatividade).
* `components/StickyWindowApp.tsx` — Janela Post-it flutuante minimalista (frameless, arrastável pelo cabeçalho, redimensionável pelas bordas/cantos, *Always on Top*, modo **Ancorado na Borda** com aba recolhida + *hover* + trava aberta, opacidade, cores, TipTap com checklists/prints e sync ao vivo).
* `components/VaultModals.tsx` — Modais de criar cofre, exibir **Recovery Key**, abrir cofre existente, **Restaurar Backup (`.sbackup`)** com prévia de manifesto e tela de desbloqueio multi-método (Senha/Recovery Key, Arquivo-Chave solo ou 2FA, Windows Hello e Chave FIDO2 / YubiKey).
* `components/NoteCard.tsx` — Cartão Post-it Clássico / Minimalista / Moderno com suporte a cores HEX, miniatura de imagem cifrada, tags, badges de anexo/flutuante e ações rápidas.
* `components/NoteEditorModal.tsx` — Editor TipTap rico com checklists interativas, colagem de prints (`Ctrl+V`), anexos cifrados, tags, cores padrão + HEX, botão de destacar em post-it e sync em tempo real.
* `components/SettingsModal.tsx` — Modal em 5 abas: Aparência & Cores, Post-its & Borda, Atalhos Globais, **Nuvem & Backup** (`CloudBackupTab.tsx`) e **Segurança & Chaves** (`SecurityKeysTab.tsx`).
* `components/CloudBackupTab.tsx` — Exportação/Restauração `.sbackup`, status e gatilho manual do merge automático em pastas sincronizadas e conector OAuth Google Drive / OneDrive (com guia passo a passo de Client ID embutido, gestão de pastas, vinculação, sync bidirecional e importação da nuvem).
* `components/SecurityKeysTab.tsx` — Bloqueio automático, troca de senha/ativação de criptografia e gerenciador completo de *Key Slots* (gerar/vincular `.skey` solo ou 2FA, ativar Windows Hello, cadastrar FIDO2/YubiKey e revogar chaves).

---

## 3. Roadmap & Status de Execução

### ✅ Fase 0 — Setup do Ambiente (CONCLUÍDA)
- [x] Rust (`rustc 1.100.1` / `cargo 1.100.1`), Visual Studio C++ Build Tools (MSVC) e WebView2 configurados no Windows.
- [x] Projeto Tauri v2 + React + Vite + TypeScript + Tailwind inicializado em `d:\dev\Notes` com Git e ícones Post-it gerados.
- [x] `pnpm build` (`tsc --noEmit && vite build`) e `cargo test` (2/2 testes de criptografia) validados sem erros.

### ✅ Fase 1 — MVP Funcional no Windows (CONCLUÍDA E APROVADA)
- [x] Gerenciador de **múltiplos cofres** (criar/abrir/alternar; criptografado com `Argon2id` + `XChaCha20-Poly1305` + *Recovery Key* + estrutura *Key Slots*, ou aberto sem senha).
- [x] Armazenamento Híbrido Inteligente (`vault.snote` + `blobs/*.sblob`) em qualquer pasta local (compatível com pastas sincronizadas do Google Drive Desktop / OneDrive).
- [x] Mural com visual **Post-it Clássico** (e presets Minimalista / Moderno): editor rico, checklists interativas, colar/anexar imagens e arquivos cifrados, cores, tags, fixar, arquivar, lixeira e busca instantânea.
- [x] Bandeja do sistema (*System Tray*) com minimizar ao fechar, nova nota rápida e trancar todos os cofres.
- [x] Bloqueio automático por inatividade, troca de senha-mestra sem re-cifrar anexos e conversão de cofre aberto para criptografado.

### ✅ Fase 2 — Experiência Stiki (Post-its Flutuantes & Borda) + Personalização (CONCLUÍDA E APROVADA)
- [x] **Janelas Post-it destacáveis:** botão em qualquer nota (no mural e no editor) para abri-la em uma janela própria minimalista (sem moldura padrão do Windows, arrastável pelo cabeçalho do post-it, redimensionável, sincronizada em tempo real com o mural via eventos Tauri, e expandir no mural fecha o flutuante sem duplicar a nota).
- [x] **Modos da janela Post-it:**
  * Solta na área de trabalho.
  * **Sempre no topo (*Always on Top*)** com toggle rápido (`Topo`).
  * **Ancorada na borda da tela (estilo Stiki):** recolhe para uma abinha discreta na borda esquerda ou direita do monitor; ao passar o mouse (*hover* com atraso configurável) desliza para fora para leitura/edição e recolhe ao sair (com opção de travar aberta e trocar de lado).
  * Ajuste de **opacidade** individual/padrão da janela post-it.
  * Ocultação/destruição segura automática dos post-its flutuantes quando o cofre for trancado (manualmente, por atalho, pela bandeja ou por inatividade) e restauração ao destravar.
- [x] **Atalhos globais 100% personalizáveis** (via `tauri-plugin-global-shortcut`):
  * Gravação interativa de teclas no `SettingsModal` (pressionar a combinação desejada).
  * Opção de **desativar** qualquer atalho individualmente.
  * **Detecção e aviso claro de conflito** caso o Windows ou outro aplicativo já esteja usando o atalho escolhido.
  * Ações conectadas: Abrir/Ocultar Mural, Nova Nota Rápida (abre post-it flutuante pronto para digitar) e Trancar Todos os Cofres.
- [x] **Personalização avançada:**
  * Paleta de cores personalizadas (HEX) cadastráveis pelo usuário.
  * Escolha de fonte (`Sans`, `Manuscrita/Hand`, `Monoespaçada`) e tamanho base do texto aplicados globalmente.
  * Configurações de borda (lado esquerdo/direito, largura da aba visível, atraso do *hover* em ms, opacidade padrão).
  * Opção de **iniciar com o Windows** (via `tauri-plugin-autostart`) e restaurar post-its que estavam abertos/fixados.
- [x] **Validação & Notas técnicas Windows:** `pnpm build` (0 erros) e `cargo test` (6/6 testes, 0 warnings). Comandos Tauri que criam/destroem janelas (`open_sticky_note`, `create_quick_sticky_note`, etc.) usam `pub async fn`, e callbacks de atalho global/bandeja/setup usam `std::thread::spawn` para evitar deadlock do WebView2 na thread principal do Windows.

### ✅ Fase 3 — Nuvem Direta, Backup e Chaves de Acesso Avançadas (CONCLUÍDA E APROVADA)
- [x] **Exportar / Importar backup único (`.sbackup`)** contendo `manifest.json` (SHA-256) + `vault.snote` + `blobs/*.sblob` em um único arquivo, mantendo criptografia *Zero-Knowledge*.
- [x] **Detecção e merge automático de conflitos** em pastas sincronizadas (`watcher.rs` com `notify` + debounce + verificação pré-escrita e mesclagem de cópias de conflito do Drive/OneDrive usando `merge_payloads_detailed`).
- [x] **Conector direto via API OAuth (PKCE + loopback)** para **Google Drive** e **OneDrive** (tokens protegidos com Windows DPAPI, Client IDs configuráveis com guia embutido, criação/seleção/importação de pastas, sync bidirecional com merge nota-por-nota, frequência de sincronização configurável em segundos/minutos + sync automático ao salvar notas, e sincronização incremental de `blobs/*.sblob`).
- [x] **Novos *Key Slots*** (sem re-cifrar notas ou anexos):
  * **Arquivo-Chave (*Keyfile*)** — geração `.skey` ou seleção de qualquer arquivo, nos modos sozinho ou combinado com senha-mestra (2FA).
  * **Windows Hello** — desbloqueio nativo com PIN/biometria (`IUserConsentVerifierInterop::RequestVerificationForWindowAsync` com `HWND` + segredo selado via Windows DPAPI por dispositivo).
  * **Chave física FIDO2 / YubiKey** (`hmac-secret` 100% offline via API nativa `webauthn.dll` do Windows, sem privilégios de administrador).
- [x] **Validação & Notas técnicas Windows:** `pnpm build` (0 erros) e `cargo test` (14/14 testes passando, 0 warnings). Windows Hello, FIDO2/YubiKey e OAuth Google Drive testados e aprovados em hardware real no Windows. No Windows desktop Win32, `UserConsentVerifier` exige `IUserConsentVerifierInterop` com `HWND` + `RoInitialize(RO_INIT_MULTITHREADED)` (em `spawn_blocking`), e a abertura do navegador para URLs OAuth longas deve usar `ShellExecuteW` (não `explorer.exe`).

### 🚧 Fase 4 — Versão Mobile (**Android**) (EM ANDAMENTO — MVP COMPILADO)
> **Status:** Ambiente Android leve instalado em `D:\Android` (JDK 17 + SDK 35/36 + NDK 28 + cache Gradle no `D:`), projeto Tauri v2 Android inicializado e **primeiro APK `aarch64` compilado e pronto para teste em aparelho real**.

- [x] **Empacotamento com Tauri v2 Android** (`src-tauri/gen/android` gerado com `pnpm tauri android init`):
  * Backend Rust adaptado com `src-tauri/src/paths.rs` (`app.path().app_data_dir()` no Android mantendo `%APPDATA%\ANote` e `Documentos\A Note` inalterados no Windows).
  * Recursos desktop-only (`tray-icon`, `global-shortcut`, `autostart`, `notify`, janelas Post-it flutuantes e Win32/DPAPI) isolados via `#[cfg(...)]` + `capabilities/desktop.json`.
  * Conector OAuth direto (Google Drive / OneDrive) com `tauri-plugin-opener` no Android (mantendo `ShellExecuteW` no Windows).
  * Primeiro APK debug assinado compilado com sucesso (`aarch64-linux-android`, `app-universal-debug.apk`) + `pnpm build` e `cargo test` (18/18, 0 warnings) validados no Windows.
- [x] **Interface responsiva/adaptada ao toque (MVP):**
  * Menu de cofres/navegação como gaveta lateral retrátil (*drawer*) no mobile, topbar compacta, botão flutuante (`+`) para captura rápida, editor e configurações em tela cheia com *safe-area insets* (`viewport-fit=cover`), barra de ações sempre visível nos cartões e rolagem suave sem conflito de arraste por toque.
  * Opções exclusivas de PC (Post-it flutuante, borda lateral, atalhos globais, abrir pasta local) ocultadas automaticamente via `is_mobile_platform()`.
- [x] **Conector OAuth Google Drive / OneDrive validado no Android 16 (Galaxy S23 Ultra):** retorno automático ao app via intent `anote://oauth-done` + retry na troca de token para contornar bloqueio de rede em segundo plano do Android 15/16.
- [x] **Biometria nativa Android validada em aparelho real:** `BiometricHelper.kt` (**BiometricPrompt + Android Keystore AES-256-GCM** vinculado a `AUTH_BIOMETRIC_STRONG` + `CryptoObject` + `setInvalidatedByBiometricEnrollment(true)`) integrada aos *Key Slots* via JNI (`android_biometric.rs`), 100% compatível com cofres sincronizados do Windows.
- [ ] **Pendente na Fase 4:** build `release` leve assinado com keystore própria (~10–15 MB), refinamentos de seleção/importação `.sbackup`/`.skey` via SAF `content://` e suporte futuro a **YubiKey (NFC/USB)** / Passkey PRF.

---

## 4. Melhorias Futuras & Estudos em Análise

### ✅ Otimização Aplicada — Desativação de GPU no WebView2 (`--disable-gpu`)
> **Status:** Ativada em `src-tauri/src/lib.rs` (facilmente reversível).

* **Onde foi feito:** início de `run()` em `src-tauri/src/lib.rs`, definindo `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--disable-gpu"` no Windows antes da criação das janelas (garantindo que o mural principal e os Post-its flutuantes compartilhem os mesmos argumentos do WebView2, sem conflito `ERROR_INVALID_STATE`).
* **Resultado real medido no executável `release` (`anote-e-note.exe`):**
  * `gpu-process`: caiu de **45,32 MB** para **12,79 MB** (**-72%**).
  * **Total em memória (Gerenciador de Tarefas):** caiu de **108,13 MB** para **73,64 MB** (**-34,5 MB / -32%**).
* **Como testar/desfazer se houver impacto visual** (ex.: lentidão ao arrastar Post-its transparentes ou *blur* do tema *Moderno*):
  * **Teste temporário sem recompilar:** rodar com `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=""` definido no ambiente.
  * **Reverter definitivamente:** remover o bloco `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` no início de `run()` em `src-tauri/src/lib.rs`.

### 🔎 Otimização de Memória na Bandeja — Descarregamento do WebView2 (*Tray Hibernate*)
> **Status:** Em análise (não implementado).

**Contexto e medição real (build `release`, `anote-e-note.exe` de 5,98 MB):**
* Hoje, ao minimizar o mural principal para a bandeja (`minimize_to_tray`), o app executa apenas `main_win.hide()`, mantendo o WebView2 carregado em memória.
* Consumo real medido em segundo plano (Gerenciador de Tarefas / *Private Working Set*):
  * `anote-e-note.exe` (núcleo Rust): **3,67–3,72 MB** (0% CPU)
  * Com `--disable-gpu` ativo: **~73,6 MB** no total na bandeja (antes: **~108 MB**).

**Ideia proposta:**
Quando o usuário fechar/minimizar o mural para a bandeja **e não houver nenhum Post-it flutuante aberto**, destruir a janela WebView2 principal (usando `RunEvent::ExitRequested` com `api.prevent_exit()` no Tauri para manter o processo vivo), deixando apenas o núcleo Rust + ícone da bandeja + atalhos globais + *watchers* ativos — e recriar a janela sob demanda ao clicar na bandeja ou acionar o atalho global.

**Benefícios:**
* **Redução drástica de RAM em segundo plano:** de **~73 MB** (com `--disable-gpu`) / **~108 MB** (com GPU) para **~4–10 MB** (economia de ~85–90% de memória ociosa).
* **Segurança adicional:** enquanto minimizado sem Post-its flutuantes, nenhum DOM com texto decifrado ou cache de imagens em memória do frontend permanece ativo.
* **Ideal para máquinas com pouca RAM** ou quando o app fica o dia inteiro aberto com *autostart*.

**Desvantagens e trade-offs eventuais:**
* **Abertura um pouco menos instantânea:** reabrir o mural pela bandeja/atalho passa de instantâneo (`<50 ms` com `show()`) para **~200–400 ms** (tempo de recriar a instância do WebView2 e montar o React).
* **Perda de estado transitório da interface:** filtro de busca digitado, posição de rolagem, aba de configurações aberta ou rascunho não salvo em modal seriam reiniciados ao fechar para a bandeja (salvo se persistidos explicitamente).
* **Migração necessária de timers para o Rust:** hoje o bloqueio automático por inatividade (`autoLockMinutes`) e o agendador periódico de sincronização com a nuvem rodam no frontend (`App.tsx`); com o WebView2 destruído, ambos precisariam ser movidos para tarefas em segundo plano no backend Rust (`tokio::spawn`) para continuar funcionando enquanto o app estiver na bandeja.
* **Ganho anulado enquanto houver Post-it flutuante aberto:** se o usuário mantiver ao menos um Post-it flutuante/ancorado na borda, o WebView2 continua ativo para renderizá-lo (ainda assim, destruir apenas a janela `main` economizaria o `renderer` do mural).
* **Maior complexidade de ciclo de vida:** exige controle cuidadoso de `ExitRequested` para diferenciar "minimizar para bandeja" de "Sair" de fato (e encerramento do Windows).

**Possível caminho futuro:**
Implementar como uma opção configurável em *Configurações* (ex.: **"Modo econômico na bandeja (liberar memória ao ocultar)"**), mantendo o comportamento atual instantâneo como padrão ou permitindo alternar conforme a preferência do usuário.
