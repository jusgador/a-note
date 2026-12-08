# Plano do Projeto — A Note

Aplicativo pessoal, leve, criptografado e personalizável de notas estilo **Post-it Clássico** + **Google Keep** + **Stiki** para **Windows** (e futuramente **Android**).

> **Sobre este documento:** é o plano de trabalho do projeto, mantido como registro. As validações que ele cita foram feitas na época de cada fase, antes da versão 0.2.0, que reorganizou a sincronização com a nuvem e corrigiu falhas de segurança; nem tudo foi testado de novo desde então. O estado atual e os limites conhecidos estão no [README](README.pt-BR.md).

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
  * `Argon2id` (64 MiB, 3 iterações; cada *Key Slot* grava o próprio custo em `kdf`, e slots de 32 MiB das versões até 0.2.4 são reembrulhados ao destravar com a senha ou a chave de recuperação) + `XChaCha20-Poly1305` (DEK separada da KEK). Formato do cofre: schema 3.
  * Estrutura de múltiplos *Key Slots* (`Password`, `RecoveryKey`, `Keyfile`, `WindowsHello`, `Fido2Hmac`).
  * **Manifesto de slots (0.2.5):** os slots ficam no envelope, fora da cifra; o payload cifrado guarda um selo por slot (`keySlotSeals`: id, SHA-256 do slot, data). Ao destravar e ao mesclar, só valem os slots que o payload confirma: slot forjado ou alterado por quem escreve na pasta é ignorado. Entre duas versões genuínas do mesmo slot vence a de derivação mais cara e, no empate, a selada por último; é assim que o reembrulho de 64 MiB e a troca de nome chegam aos outros aparelhos. Cofres gravados antes não têm manifesto e são selados no primeiro salvamento.
  * **Limites para o que vem do arquivo (0.2.5):** Argon2id até 256 MiB, 8 iterações e 4 lanes; no máximo 32 slots; o desbloqueio tenta primeiro os slots de derivação mais barata.
  * **Orçamento por tentativa (06/12/2026):** uma tentativa de desbloqueio gasta no máximo o dobro do slot mais caro aceito (≈ 21 derivações no custo atual, `UNLOCK_BUDGET`); slots fora dos limites nem entram. Com 31 slots forjados no teto, uma senha errada passou de 44 s para 1,7 s no PC e de 35 s para 1,2 s no celular.
  * **Cofre criptografado sem senha (0.2.5):** modo "Chave física ou biometria" na criação. Nasce só com a Chave de Recuperação (160 bits desde a 0.2.5; as de 120 bits continuam valendo) e recebe em seguida FIDO2 ou Windows Hello. O último método que funciona fora do aparelho não pode ser removido.
  * **FIDO2 (0.2.5):** cada slot grava se o PIN da chave é exigido (`fido2RequiresPin`) e é sempre consultado do mesmo jeito; um cofre com várias chaves é destravado com um único pedido ao Windows.
  * **Troca da chave dos dados (08/12/2026):** trocar a senha ou remover uma forma de abrir não troca a DEK. Para o caso de senha descoberta há "Trocar a senha e a chave do cofre": um cofre novo, com DEK nova, toma o lugar do antigo, que fica aposentado (`VaultPayload::retired`, gravado como schema 4). Detalhes na seção 4.
  * **Tokens OAuth:** desconectar o Google Drive revoga o *refresh token* no Google (0.2.5).
  * Metadados (títulos, tags, nomes de anexos) permanecem cifrados.
* **Atalhos Globais:** 100% personalizáveis, desativáveis individualmente e com detecção de conflitos no Windows.

---

## 2. Mapa Atual do Código

### Backend Rust (`src-tauri/src/`)
* `models.rs` — Estruturas de `Note`, `AttachmentMeta`, `VaultPayload`, `KeySlot` (`Password`, `RecoveryKey`, `Keyfile`, `WindowsHello`, `Fido2Hmac` com metadados opcionais retrocompatíveis), `KeySlotInfo`, `VaultFileEnvelope`, `AppSettings`, `OAuthClientSettings`, `CloudSyncConfig`, `BackupManifest`, `SyncMergeReport`, `ShortcutConfig`, `CustomColor`, `DockSettings`, `StickyWindowState` e testes de retrocompatibilidade.
* `crypto.rs` — Motor criptográfico (`Argon2id`, `XChaCha20-Poly1305`, `Dek` com `ZeroizeOnDrop`, `create_key_slot_bytes`, `try_unwrap_key_slot_bytes`, `derive_keyfile_secret` solo ou 2FA, `generate_keyfile_content`, `generate_recovery_key`, `encrypt_blob`/`decrypt_blob` com magic `ANOBLOB1`, e testes unitários).
* `dpapi.rs` — Proteção local de segredos via Windows DPAPI (`CryptProtectData`/`CryptUnprotectData`) para tokens OAuth e vínculos do Windows Hello.
* `keyslots.rs` — Gerenciamento dos novos Key Slots: geração/desbloqueio por **Arquivo-Chave (`.skey` ou qualquer arquivo, sozinho ou 2FA com senha)**, **Windows Hello** (WinRT `IUserConsentVerifierInterop::RequestVerificationForWindowAsync` com `HWND` + DPAPI por máquina) e **FIDO2 / YubiKey (`hmac-secret` 100% offline via `webauthn.dll` nativo do Windows)**.
* `backup.rs` — Exportação, inspeção e restauração de backup único portátil (`.sbackup`) contendo `manifest.json` (com SHA-256 de verificação) + `vault.snote` + `blobs/*.sblob` preservando 100% da criptografia *Zero-Knowledge*.
* `watcher.rs` — Monitor de arquivos em segundo plano (`notify` com debounce) que detecta alterações externas em `vault.snote` e cópias de conflito em pastas sincronizadas, disparando merge automático e atualização ao vivo no mural e nos Post-its flutuantes.
* `cloud.rs` — Conector direto OAuth 2.0 desktop com **PKCE (`S256`)** + loopback efêmero (`127.0.0.1`) + abertura do navegador via `ShellExecuteW` para **Google Drive API v3** (`drive.file`) e **Microsoft Graph / OneDrive** (`Files.ReadWrite` + `offline_access`), tokens cifrados com DPAPI, seleção/criação/importação de pastas, sync bidirecional com merge nota-por-nota, frequência configurável (segundos/minutos + sync ao salvar) e sincronização incremental de `blobs/*.sblob`.
* `lan/` — Sincronização pela rede local, sem nuvem: `server.rs` (só no desktop: HTTPS com certificado próprio via `rcgen` + `tokio-rustls` + `hyper`, atendendo aparelhos pareados), `client.rs` (implementa `RemoteFiles` sobre o computador pareado, aceitando só o certificado dele), `commands.rs` (pareamento por QR code/código, vínculo e importação de cofres) e `tests.rs` (sincronizações inteiras por HTTPS em 127.0.0.1).
* `vault.rs` — `VaultManager` (múltiplos cofres, `registry.json`, armazenamento híbrido `vault.snote` + `blobs/`, controle de hash em disco, merge automático pré-escrita e externo via `merge_payloads_detailed`, gestão de Key Slots e integração de backup/nuvem).
* `sticky.rs` — Gerenciador de janelas Post-it destacáveis (`sticky-<note_id>` frameless e transparentes), posicionamento e recolhimento na borda lateral estilo **Stiki** (compatível com DPI e múltiplos monitores), restauração ao iniciar/destravar e ocultação/destruição segura ao trancar cofres.
* `shortcuts.rs` — Registro, normalização e detecção de conflitos de atalhos globais (`tauri-plugin-global-shortcut`) com execução das ações (Abrir/Ocultar Mural, Nova Nota Rápida Flutuante, Trancar Todos os Cofres).
* `commands.rs` — Comandos IPC Tauri expostos ao frontend (cofres, notas, anexos, stickies, atalhos, backup `.sbackup`, merge de pasta, Key Slots avançados e nuvem OAuth) e eventos em tempo real (`note:updated`, `note:deleted`, `settings:updated`, `sticky:state-updated`, `vault:locked`, `vault:notes-reloaded`).
* `lib.rs` — Inicialização Tauri v2, `tauri-plugin-dialog`, `tauri-plugin-global-shortcut`, `tauri-plugin-autostart`, **System Tray**, watchers iniciais de pastas sincronizadas, restauração de post-its abertos, comportamento `minimize_to_tray` e descarregamento do WebView2 na bandeja (*Tray Hibernate* via `RunEvent::ExitRequested`).
* `background.rs` — Serviço em segundo plano no Rust (`tokio` via `tauri::async_runtime::spawn`) para bloqueio automático por inatividade (`autoLockMinutes`), sync periódico na nuvem de todos os cofres destravados e sync automático com debounce ao salvar notas — mantendo tudo ativo mesmo quando o WebView2 principal é descarregado na bandeja.

### Frontend React (`src/`)
* `types.ts` — Tipagens TypeScript (incluindo `KeySlotInfo`, `CloudSyncConfig`, `OAuthClientSettings`, `BackupManifest`, `AuthCapabilities` e `VaultNotesReloadedEvent`), paleta de 8 cores padrão + resolvedor inteligente de cores customizadas (HEX) e helper de tipografia global.
* `api.ts` — Wrapper tipado de todos os comandos Tauri, seletores nativos de pasta/abrir/salvar arquivo, cache em memória de blobs decifrados e listeners de eventos em tempo real entre janelas.
* `main.tsx` — Roteador multi-janela (`/` para o mural principal `<App />`, `/?mode=sticky&vaultId=...&noteId=...` para `<StickyWindowApp />`).
* `App.tsx` — Shell principal multi-cofre (sidebar de cofres com badge de nuvem e atalho de restaurar `.sbackup`, botão de sync na topbar, sync periódico automático, busca instantânea, grade de post-its com seção Fixadas, criação rápida de post-it flutuante, sincronização em tempo real e bloqueio automático por inatividade).
* `components/StickyWindowApp.tsx` — Janela Post-it flutuante minimalista (frameless, arrastável pelo cabeçalho, redimensionável pelas bordas/cantos, *Always on Top*, modo **Ancorado na Borda** com aba recolhida + *hover* + trava aberta, opacidade, cores, TipTap com checklists/prints e sync ao vivo).
* `components/VaultModals.tsx` — Modais de criar cofre, exibir **Recovery Key**, abrir cofre existente, **Restaurar Backup (`.sbackup`)** com prévia de manifesto e tela de desbloqueio multi-método (Senha/Recovery Key, Arquivo-Chave solo ou 2FA, Windows Hello e Chave FIDO2 / YubiKey).
* `components/NoteCard.tsx` — Cartão Post-it Clássico / Minimalista / Moderno com suporte a cores HEX, miniatura de imagem cifrada, tags, badges de anexo/flutuante e ações rápidas.
* `components/NoteEditorModal.tsx` — Editor TipTap rico com checklists interativas, colagem de prints (`Ctrl+V`), anexos cifrados, tags, cores padrão + HEX, botão de destacar em post-it e sync em tempo real.
* `components/SettingsModal.tsx` — Modal em dois grupos. **Cofre** (o cofre aberto, com seletor): Sincronização (`VaultSyncTab.tsx`: nuvem, rede local e pasta sincronizada por outro programa), Backup (`VaultBackupTab.tsx`) e Proteção (`ProtectionTab.tsx`); tudo vale na hora, sem rodapé de salvar. **Aplicativo**: Aparência & Idioma, Post-its & Borda, Inicialização & Bandeja, Atalhos Globais, Contas e aparelhos (`AccountsTab.tsx`: contas de nuvem, aparelhos pareados e Client IDs) e Sobre. Reabre na última aba usada.
* `components/CloudBackupTab.tsx` — Exportação/Restauração `.sbackup`, status e gatilho manual do merge automático em pastas sincronizadas e conector OAuth Google Drive / OneDrive (com guia passo a passo de Client ID embutido, gestão de pastas, vinculação, sync bidirecional e importação da nuvem).
* `components/ProtectionTab.tsx` — Criptografar o cofre (com senha ou só com chave física/biometria), formas de abrir (*Key Slots*: senha, nova Chave de Recuperação, `.skey` solo ou com senha, Windows Hello/biometria, FIDO2/YubiKey, renomear e remover) e, para todos os cofres, o bloqueio automático.
* `components/ImportVaultModals.tsx` — Janelas "Trazer da nuvem" e "Trazer de um computador pareado", abertas pelo menu **+ Adicionar cofre** da lista de cofres.

---

## 3. Roadmap & Status de Execução

### ✅ Fase 0 — Setup do Ambiente (CONCLUÍDA)
- [x] Rust (`rustc 1.100.1` / `cargo 1.100.1`), Visual Studio C++ Build Tools (MSVC) e WebView2 configurados no Windows.
- [x] Projeto Tauri v2 + React + Vite + TypeScript + Tailwind inicializado com Git e ícones Post-it gerados.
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

### 🚧 Fase 4 — Versão Mobile (**Android**) (BETA — 0.2.7 COM TAG; RELEASE NO GITHUB SÓ AO ABRIR O REPOSITÓRIO)
> **Status:** Ambiente Android leve instalado (JDK 17 + SDK 35/36 + NDK 28 + cache Gradle no `D:`), projeto Tauri v2 Android inicializado e **primeiro APK `aarch64` compilado e pronto para teste em aparelho real**. Em 06/12/2026, a 0.2.5 foi testada num Galaxy S23 (Android 16) e corrigida no que a rodada apontou; o APK de release foi testado no aparelho e, desde então, o celular usa o release assinado com a chave própria.

- [x] **Empacotamento com Tauri v2 Android** (`src-tauri/gen/android` gerado com `pnpm tauri android init`):
  * Backend Rust adaptado com `src-tauri/src/paths.rs` (`app.path().app_data_dir()` no Android mantendo `%APPDATA%\ANote` e `Documentos\A Note` inalterados no Windows).
  * Recursos desktop-only (`tray-icon`, `global-shortcut`, `autostart`, `notify`, janelas Post-it flutuantes e Win32/DPAPI) isolados via `#[cfg(...)]` + `capabilities/desktop.json`.
  * Conector OAuth direto (Google Drive / OneDrive) com `tauri-plugin-opener` no Android (mantendo `ShellExecuteW` no Windows).
  * Primeiro APK debug assinado compilado com sucesso (`aarch64-linux-android`, `app-universal-debug.apk`) + `pnpm build` e `cargo test` (18/18, 0 warnings) validados no Windows.
- [x] **Interface responsiva/adaptada ao toque (MVP):**
  * Menu de cofres/navegação como gaveta lateral retrátil (*drawer*) no mobile, topbar compacta, botão flutuante (`+`) para captura rápida, editor e configurações em tela cheia com *safe-area insets* (`viewport-fit=cover`), barra de ações sempre visível nos cartões e rolagem suave sem conflito de arraste por toque.
  * Opções exclusivas de PC (Post-it flutuante, borda lateral, atalhos globais, abrir pasta local) ocultadas automaticamente via `is_mobile_platform()`.
- [x] **Conector OAuth Google Drive / OneDrive validado em aparelho real (Android 16):** retorno automático ao app via intent `anote://oauth-done` + retry na troca de token para contornar bloqueio de rede em segundo plano do Android 15/16.
- [x] **Biometria nativa Android validada em aparelho real:** `BiometricHelper.kt` (**BiometricPrompt + Android Keystore AES-256-GCM** vinculado a `AUTH_BIOMETRIC_STRONG` + `CryptoObject` + `setInvalidatedByBiometricEnrollment(true)`) integrada aos *Key Slots* via JNI (`android_biometric.rs`), 100% compatível com cofres sincronizados do Windows.
- [x] **Rodada de testes da 0.2.5 no aparelho (06/12/2026, pelo adb):** criar cofre nos três modos sem travar a tela, destravar por senha, Chave de Recuperação e biometria, regra do último método fora do aparelho, links e CSP, anexos, rotação, login do OneDrive com volta ao app, tokens cifrados e sincronização. Correções que saíram dela:
  * A sincronização repete depois de uma falha (15 s, dobrando até 5 min) e roda ao voltar ao app (`WindowEvent::Resumed`): em segundo plano o Android corta a rede do app, e uma edição feita logo antes de sair ficava só no celular.
  * "Baixar" anexo grava em Download pela MediaStore (`AttachmentExport.kt` + `android_export.rs`); no WebView o link com `download` não fazia nada.
  * O campo de pasta sai do Novo Cofre e do Restaurar Backup no celular: o plugin de diálogo não tem seletor de pastas no Android.
  * Ícone do post-it no Android, com ícone adaptável (origem em `src-tauri/icons/icon-source.svg`); antes era o logotipo genérico do Tauri.
- [x] **YubiKey por USB no celular** testada e aprovada em 06/12/2026.
- [x] **Sincronizar ao sair do app (06/12/2026):** em vez de sincronizar com o app fechado (WorkManager), que exigiria a chave do cofre fora da memória do app, a sincronização roda na hora em que o Android pausa o app (`WindowEvent::Suspended`), enquanto ele ainda tem rede; o editor salva o que estava esperando o atraso de 0,55 s quando a tela some (`visibilitychange`), e um salvamento feito com o app no fundo sincroniza sem esperar. Cada cofre na nuvem grava `hasUnsentChanges` no registro: a lista de cofres e a aba Nuvem & Backup avisam quando há alterações só no aparelho, e um cofre que ficou com alterações pendentes sincroniza assim que é destravado (ou na abertura do app, se não tiver criptografia). Testado no Galaxy S23: editar e sair na hora sobe a edição em 5–6 s, com o app já no fundo; sem rede, o aviso aparece e a edição sobe 5 s depois de voltar ao app; com o app fechado à força e alteração pendente, sobe 7 s depois de abrir o app.
- [x] **Arquivos escolhidos pelo seletor do Android (06/12/2026):** o seletor devolve um endereço `content://`, que o Rust não abre como arquivo. `picked_file.rs` + `PickedFile.kt` copiam o arquivo escolhido para uma pasta privada do app (`ANote/picked-tmp`, apagada logo depois e na abertura do app) para ler, ou gravam lá e copiam para o documento escolhido. Valem para exportar e restaurar `.sbackup`, gerar `.skey` e ler arquivo-chave (vincular e destravar); a tela mostra o nome do arquivo, não o endereço. Testado no Galaxy S23: exportar backup para Download, restaurá-lo com outro nome, gerar `.skey` em Download, vincular e destravar o cofre só com ele.
- [x] **APK de release testado no aparelho (06/12/2026):** gerado com `node scripts/release-build.mjs android build --target aarch64 --apk` (sem caminhos da máquina no binário; o R8 mantém `PickedFile`, `AttachmentExport`, `BiometricHelper`, `LocalSecretCipher` e `Fido2Helper`) e assinado com a chave de debug (`zipalign` + `apksigner`), para instalar por cima do debug sem perder os dados. No Galaxy S23: dados preservados, sincronização com o Google Drive (tokens do Keystore), arquivo-chave pelo seletor, biometria e YubiKey destravando o cofre real.
- [x] **Chave de assinatura própria (06/12/2026):** criada pelo dono com `scripts/criar-chave-android.ps1` (PKCS12, RSA 4096, alias `anote`, em `%USERPROFILE%\.anote-assinatura`, fora do repositório; cópia do `.p12` no Google Drive e senha no Bitwarden). O Gradle assina o release com ela quando acha o `keystore.properties` (ou o de `ANOTE_KEYSTORE_PROPERTIES`); sem ele o release sai sem assinatura. SHA-256 do certificado: `0f57d02c3191eaa5573995b68dd9d735c509befa4c423ced36dbf4f27b05723e`. No celular, o app de debug foi desinstalado depois de exportar os cofres em `.sbackup`, e o release assinado foi instalado; o Pessoalmente voltou pelo backup.
- [ ] **Pendente na Fase 4:** slot sem "exigir PIN" em chave com PIN (o cofre com duas chaves físicas foi testado pelo dono, informado em 07/12/2026); suporte futuro a Passkey PRF. Decidido em 06/12/2026 não fazer no Android: "Abrir Cofre Existente" (o plugin de diálogo não escolhe pastas; backup e nuvem cobrem o caso) e monitor de pasta (os cofres ficam no armazenamento privado do app). O segredo do cliente Google fica em texto claro: num app instalado ele não é confidencial, e os tokens são cifrados.

---

## 4. Melhorias Futuras & Estudos em Análise

### 🚧 Pendências de segurança no Android
> **Status:** levantado na revisão de criptografia de 05/12/2026. Tokens e chave física implementados; a 0.2.5 foi testada no aparelho em 06/12/2026 (ver Fase 4), inclusive a chave física por USB.

* **Tokens OAuth (implementado; testado no Galaxy S23 em 06/12/2026: o arquivo começa com `aks1:` e, depois de fechar o app à força, a sincronização segue sem novo login):** `cloud_tokens.dat` é cifrado com uma chave AES-256-GCM do Android Keystore (`LocalSecretCipher.kt`, alias `anote_local_secrets_v1`, sem exigir biometria). O valor gravado começa com `aks1:`; o base64 puro das versões anteriores é lido e regravado cifrado na primeira leitura.
* **Chave física (FIDO2) no Android (implementado; testado em 05/12/2026 com YubiKey com PIN por NFC: chave cadastrada no Windows abre o cofre no celular, chave cadastrada no celular abre no celular e, depois da sincronização, no Windows. USB testado e aprovado em 06/12/2026. Cofre com duas chaves testado pelo dono, informado em 07/12/2026. Falta: slot sem "exigir PIN" em chave com PIN):** `Fido2Helper.kt` fala CTAP2 direto com a chave por NFC e USB (yubikit-android 3.3.0, API de baixo nível `Ctap2Session`/`ClientPin`), com RP `a-note.local` e o *salt* bruto do `hmac-secret`, como o Windows faz com `WEBAUTHN_AUTHENTICATOR_HMAC_SECRET_VALUES_FLAG`. A API de passkeys do Android não serve: exige domínio verificável e transforma o *salt* (PRF), o que daria outro segredo. O PIN é pedido numa janela nativa (não passa pelo WebView). Regra de verificação, igual à do Windows: slot com `fido2RequiresPin` verdadeiro sempre pede o PIN; os outros pedem se a chave tiver PIN (o Windows pede mesmo com "discouraged"); se o segredo não abrir, tenta-se sem PIN. Com várias chaves no cofre, uma consulta sem toque (`up=false`) descobre qual credencial a chave tem antes de pedir o segredo. O cadastro usa dois contatos com a chave, como o Windows: com um só, por NFC, o segundo pedido de token do PIN (logo após o `makeCredential`) era recusado com `PIN_AUTH_BLOCKED`. O timeout do NFC subiu de 1 s (padrão da yubikit) para 10 s, porque o `makeCredential` passa de 1 s. Cada etapa fica no logcat (`adb logcat -s ANoteFido2`).
* **Biometria (testado em 06/12/2026):** o cofre "Chave física ou biometria" abre pela Chave de Recuperação e depois pela digital, e o app recusa remover o último método que funciona fora do aparelho. Falta o teste de digital nova cadastrada (invalida a chave).
* **Custo do Argon2id (medido em 06/12/2026, Galaxy S23):** 64 MiB / 3 iterações ≈ 0,1 s; pior caso aceito de um slot (256 MiB / 8 / 4 lanes) ≈ 1,1 s; 32 slots forjados ≈ 35 s, com o app sem responder a outros comandos. Resolvido com o orçamento por tentativa (seção 1): agora ≈ 1,2 s.

### 🧪 Sincronização pela rede local (07/12/2026) — testada entre Windows e celular, faltam casos de borda
* **Desenho:** o computador é o servidor (fica vivo na bandeja); o celular, ou outro computador, é o cliente. O pareamento passa, por um QR code ou código colado, os endereços do computador, a impressão digital do certificado dele e um token que vale 10 minutos e para um aparelho. Um cofre pode ter os dois vínculos (computador e nuvem): cada sincronização tenta o computador e depois a nuvem, e cada vínculo guarda o próprio estado. Computador fora de alcance não conta como falha quando a nuvem funcionou.
* **O que o computador aceita:** com o cofre destravado, o `vault.snote` recebido passa pelo mesmo `merge_remote_envelope_bytes` da nuvem e cada anexo é conferido com a chave; com o cofre trancado, o arquivo só substitui o do computador se este ainda for o que o aparelho leu (`If-Match` com o SHA-256), e anexos só preenchem lacunas.
* **Leitor de QR code no app (07/12/2026):** a câmera do sistema não abria o link `anote://pair` no Galaxy S23, então o Android ganhou o botão "Ler QR code do computador". Primeiro com o `tauri-plugin-barcode-scanner` (ML Kit); no mesmo dia trocado por uma tela própria, `QrScanner.kt` (CameraX 1.5.2 + zxing-cpp 3.0.2, Apache-2.0; as versões mais novas do zxing-cpp exigem um Kotlin mais novo que o 2.2 do projeto), chamada pelo Rust por JNI como a da chave física (`lan/qr.rs`). A permissão de câmera é pedida só na primeira leitura; a câmera não é obrigatória para instalar, e o código colado continua valendo.
* **Testado no aparelho (07/12/2026):** leitura do QR code pelo app no Galaxy S23 e pareamento com o computador (Windows, instalador da 0.2.5 com a rede local). O primeiro APK com o leitor caía no primeiro quadro da câmera: o R8 removia os construtores dos *registrars* do ML Kit, criados por reflexão; resolvido com regras no `proguard-rules.pro`.
* **Sincronização testada no aparelho (07/12/2026, Windows + Galaxy S23 no mesmo Wi-Fi):** o Ricardo_Notas (criptografado) foi vinculado sozinho no pareamento e sincronizou; um cofre aberto de teste criado no PC foi trazido ao celular por "Cofres do computador"; nota nova no celular chegou ao PC sozinha (sincronização ao salvar, em menos de 5 s); edição no PC chegou ao celular ("1 atualizada"); imagem colada numa nota do PC chegou ao celular ("1 baixados").
* **Casos de borda testados (08/12/2026, Galaxy S23 com a 0.2.7 de release + `pnpm tauri dev` no PC com perfil de teste isolado, cofres de teste apagados no fim):**
  * **Anexo do celular para o PC:** arquivo anexado pelo seletor do Android chegou ao PC em 7 s pela sincronização ao salvar, com o mesmo SHA-256 do original.
  * **Cofre trancado no PC:** nota editada no PC, cofre trancado lá, nota nova criada no celular. A sincronização ao salvar gravou o arquivo do PC cerca de 5 s depois; ao destravar no PC, as duas edições estavam lá, sem cópia de conflito nem `vault.snote.rejected-*`, e o celular recebeu a edição do PC.
  * **Computador fora de alcance (servidor desligado):** a nota fica salva no celular; a gaveta mostra o ícone da rede local em laranja, e Sincronização diz que o computador não foi encontrado, a última vez que deu certo e que há alterações ainda não recebidas pelo computador. Com o servidor de volta, a nota chegou ao PC em 14 s sem tocar no celular.
  * **Aviso do Firewall do Windows:** aparece quando a rede local é ligada pela primeira vez num executável novo; foi aceito alguns segundos depois (pelo log do Firewall, regras de entrada para redes privadas e públicas criadas pelo diálogo do Windows). O app não avisa nada antes disso.
* **Falta:** troca de rede (Wi-Fi para dados móveis e volta) e computador desligado de fato, em vez de só o servidor parado; descoberta do computador quando o IP muda (hoje: endereços do pareamento e `nome.local`); escolher, no computador, quais cofres cada aparelho vê (hoje: todos).
* **Achado (08/12/2026):** dois computadores pareados com o mesmo nome (aqui, o app instalado e a cópia de teste no mesmo PC) aparecem iguais em "Trazer de um computador pareado" e em Contas e aparelhos; só a data do pareamento os distingue. Decidido deixar como está (08/12/2026): só ocorreu com duas instalações no mesmo PC; se incomodar, o caminho é poder renomear o computador pareado.

### ✅ Achados dos testes manuais de 05/12/2026 revistos um a um (08/12/2026)
* **Corrigidos:**
  * **Fixar e editar em aparelhos diferentes criava cópia de conflito:** o botão de fixar do cartão salva a nota inteira, e `save_note` contava isso como edição de conteúdo. Um salvamento que não muda o conteúdo agora só registra a posição (`layoutAt`), como o arrastar já fazia. Teste em `sync_tests.rs`.
  * **Colar imagem numa nota nova vazia não funcionava:** a nota abre com o foco ainda no botão do mural, e o Ctrl+V caía fora dela. Enquanto a nota está aberta, um arquivo colado fora dela também vai para ela. Testes em `NoteEditorModal.test.tsx`; conferido no `pnpm tauri dev`.
  * **Troca de nuvem:** a pergunta "Passar para o ...?" fecha quando a pasta é recusada ("guarda outro cofre"), e "Criar e usar" pergunta antes de criar a pasta quando o cofre já está numa nuvem (cancelar não deixa pasta vazia). Testes em `VaultSyncTab.test.tsx`.
  * **"Criptografando e salvando anexo em blobs/..."** aparecia também em cofre aberto; agora "Salvando anexo..." nele.
  * **Restaurar backup por cima de um cofre:** já era recusado; a mensagem ganhou versão em inglês.
* **Conferido sem defeito:** post-it de cofre trancado some ao trancar (bloqueio automático, cadeado e "trancar todos") e volta recolhido ao destravar; restaurar backup com o nome sugerido não sobrescreve o cofre original.
* **Decidido deixar como está:** excluir nota da Lixeira sem confirmação; a senha digitada em Proteção some ao trocar de aba (nada salvo se perde).
* **Observar no uso:** post-it ancorado que às vezes não se recolhe depois de reabrir o app; janela "Abrir" do Anexar arquivo que abriu recolhida uma vez.

### ✅ O editor avisa quando não salva ou não lê (08/12/2026)
* **Achado ao conferir a troca de chave no app.** O editor de notas engolia dois erros: um salvamento que falhava só ia para o console (a nota ficava em "Alterações pendentes..." e o Concluir fechava, perdendo o texto), e um anexo que o app se recusava a entregar (trocado, danificado ou ausente) não mostrava nada ao clicar em baixar no Windows.
* **Agora:** se o salvamento falha, a nota continua aberta com o motivo na tela e o botão "Fechar sem salvar"; o Concluir tenta de novo e só fecha quando salva. A nota de um cofre aposentado abre só para leitura (sem barra de formatação, fixar, arquivar, lixeira, tags, cores nem remover anexo; baixar anexo continua). Baixar um anexo que não pôde ser lido mostra o erro, e a imagem que não abre diz isso em vez de ficar em "Decifrando...". Falha ao anexar também avisa.
* **Testado:** 7 testes novos em `NoteEditorModal.test.tsx` (143 no front), que falham sem a correção; conferido no app de desenvolvimento (nota só para leitura, aviso do anexo trocado, salvamento falhando com o `vault.snote` protegido contra gravação e depois salvando). Não conferido no celular.
* **No mural (mesmo dia, em seguida):** os botões do cartão e o menu da nota (fixar, arquivar, lixeira, restaurar, excluir, cor) e o "Esvaziar Lixeira" mostram o motivo quando a alteração é recusada, em vez de parecer que o botão não fez nada. Num cofre aposentado o cartão não tem botões nem arrasta, o menu da nota fica só com "Visualizar nota" e "Copiar texto da nota", o mural não oferece nota nova (nem pelo menu, nem pela bandeja) e a Lixeira não oferece esvaziar. 4 testes novos em `NoteCard.test.tsx` (147 no front); conferido no app de desenvolvimento.
* **No post-it flutuante (mesmo dia, em seguida):** se o salvamento falha, a janela mostra o motivo e o botão "Fechar sem salvar", o ponto do cabeçalho fica vermelho e nem o fechar nem o "Expandir no mural" fecham a janela enquanto não salvar; recolhido na borda, o ponto da aba fica vermelho. Falha ao anexar avisa, e a imagem que não abre diz isso em vez de ficar em "...". 5 testes novos em `StickyWindowApp.test.tsx` (152 no front); conferido no app de desenvolvimento, menos o ponto vermelho da aba recolhida.
* **Dois acertos pequenos nas Configurações (mesmo dia):** em Proteção, o aviso sobre a senha (curta, ou diferente da confirmação) some quando se volta a digitar; em Sincronização, o cofre aposentado que não está em nuvem nenhuma deixa de oferecer "Guardar também numa nuvem" e diz para ligar a sincronização no cofre novo, e o que já está numa nuvem continua sincronizando (para os outros aparelhos saberem da troca) mas sem "Trocar de nuvem". 3 testes novos (155 no front); não conferido no app. A recusa é só da tela: o comando de vincular à nuvem não confere se o cofre está aposentado.
* **Limites:** quando o cofre tranca sozinho com um post-it aberto que não conseguiu salvar, a janela fecha e o texto se perde.

### ✅ Alteração que não foi gravada não fica na memória (08/12/2026)
* **Antes:** cada alteração mudava primeiro o cofre na memória e só depois gravava. Se a gravação falhava (disco cheio, arquivo preso por outro programa), o app avisava do erro, mas a alteração continuava na memória e ia para o disco no próximo salvamento que desse certo. O caso grave: uma troca de senha que o app disse ter falhado passava a valer depois, sem aviso; o mesmo com gerar outra Chave de Recuperação, remover uma forma de abrir ou excluir uma nota.
* **Agora:** salvar nota, reordenar e fixar, excluir de vez, esvaziar a lixeira, trocar a senha, gerar outra Chave de Recuperação e incluir, renomear ou remover uma forma de abrir guardam o estado anterior e voltam a ele quando a gravação falha (`persist_or_undo` em `vault.rs`). A memória fica igual ao arquivo, como já era a regra na renovação de uma guarda antiga.
* **Testado:** 4 testes novos em `vault_security_tests.rs` (177 no Rust), que falham sem a correção; conferido no app de desenvolvimento, com o `vault.snote` protegido contra gravação: desafixar, editar e trocar a senha foram recusados, a memória ficou como estava, e depois de liberar a gravação um salvamento novo não levou nada do que foi recusado (a senha recusada não abre). Não compilado para Android desta vez.
* **Limites:** ativar a criptografia continua fora (é a falha "não resiste a queda", com plano próprio); o que chega de outro lugar e é juntado, mas não consegue ser gravado, fica na memória até o próximo salvamento, o que não desfaz nada que o usuário pediu.

### ✅ O que está na pasta é conferido antes de ser aceito ou sobrescrito (08/12/2026)
* **Anexo trocado (achado 8).** Antes: ao abrir um anexo, o app só decifrava o arquivo; como todos os anexos usam a mesma chave, quem grava na pasta podia pôr um no lugar de outro sem o app notar. A conferência com o nome (o SHA-256 do conteúdo) só existia ao enviar e ao baixar. Agora: `read_blob_bytes` confere o conteúdo com o nome em toda leitura, também em cofre sem criptografia; o anexo trocado ou danificado dá erro em vez de aparecer.
* **`vault.snote` que não decifra, em pasta sincronizada por outro programa.** Antes: com o cofre destravado, o monitor de pasta ignorava um arquivo cifrado que a chave do cofre não abria (danificado no caminho, gravado com outra chave, de outro cofre), e o salvamento seguinte gravava por cima dele, sem aviso. Agora: o arquivo é guardado ao lado como `vault.snote.unreadable-*` e o cofre deste aparelho volta ao lugar; Configurações > Sincronização avisa, com o nome do arquivo, junto do aviso das cópias sem criptografia. Um arquivo cortado no meio (que nem chega a ser um cofre) continua sendo só substituído. Pela nuvem do app e pela rede local nada mudou: lá a sincronização já parava sem sobrescrever.
* **Testado:** 5 testes novos em `vault_security_tests.rs` (173 no Rust) e 2 em `VaultSyncTab.test.tsx` (136 no front). Conferido no app de desenvolvimento em 08/12/2026: anexo trocado recusado; `vault.snote` danificado e `vault.snote` de outro cofre guardados como `vault.snote.unreadable-*` (pelo monitor de pasta e ao salvar), com o aviso em Sincronização e o sinal na lista de cofres. Não conferido no celular.
* **Limites:** uma cópia de conflito cifrada que não decifra (`vault (1).snote`) continua ignorada, sem aviso; o app não tenta ler o arquivo guardado.

### ✅ Trocar a chave do cofre (08/12/2026)
* **Antes:** o cofre tem uma chave de dados única (DEK), e cada forma de abrir guarda essa chave cifrada com o próprio segredo. Trocar a senha, gerar outra Chave de Recuperação ou remover uma forma de abrir só mexia nessas guardas. Quem tinha a senha antiga e uma cópia antiga do `vault.snote` tirava dela a DEK e continuava lendo as versões novas e os anexos novos, e podia forjar o cofre (inclusive trancar o dono para fora).
* **O que outras ferramentas fazem:** sem servidor central (VeraCrypt, Cryptomator, Obsidian Sync), a orientação é criar um cofre novo e mover tudo; com servidor (Bitwarden), há a opção de trocar a chave no mesmo lugar, com o aviso de que um aparelho com a chave velha corrompe os dados. O A Note não tem servidor: saída escolhida pelo dono, cofre novo.
* **Agora:** em Configurações > Proteção, junto de "Trocar senha", há "Trocar a senha e a chave do cofre" (num cofre sem senha, "Trocar a chave do cofre"). O app (`VaultManager::replace_vault_key`):
  * cria uma pasta ao lado da do cofre (mesmo nome mais a data e a hora) com um cofre de id novo e DEK nova;
  * copia as notas e, de cada anexo, decifra com a chave velha, confere o SHA-256 com o nome, cifra com a chave nova, grava e relê do disco para conferir; no fim reabre o arquivo novo com a Chave de Recuperação nova e compara as notas;
  * não leva nenhuma forma de abrir: o cofre novo nasce com a senha nova (recusada se abrir alguma guarda de senha do antigo) e uma Chave de Recuperação nova;
  * para e não cria nada se algum anexo faltar no aparelho ou não conferir; a tela lista quais e pergunta se continua sem eles;
  * dá ao cofre novo o nome e os post-its do antigo, que vira "Nome (antigo)" e fica **aposentado**.
* **Cofre aposentado:** a marca `retired` fica dentro do conteúdo cifrado, com o id do cofre novo. Nenhum aparelho grava mais nele (notas, anexos, formas de abrir); ler continua possível, para conferir e apagar. A marca chega aos outros aparelhos pela sincronização (nuvem, rede local ou pasta) e nenhuma junção a desfaz, nem uma cópia sem criptografia aceita na janela logo após ativar a criptografia. Um cofre aposentado é gravado com o número de formato 4, para que versões que não conhecem a marca (até a 0.2.7) se recusem a abri-lo em vez de apagá-la e continuar escrevendo com a chave velha; os outros cofres continuam no formato 3. O que um aparelho escreveu antes de saber ainda chega ao cofre antigo, onde pode ser visto.
* **Na tela:** aviso no topo do cofre aposentado (com o nome do novo, ou dizendo para trazê-lo), ícone na lista de cofres, sem botão de nota nova; a Chave de Recuperação do cofre novo aparece uma vez, com o que falta fazer: ligar a sincronização nele, trazê-lo nos outros aparelhos, recadastrar as outras formas de abrir, apagar o antigo e as cópias dele, e trocar as senhas que as notas guardavam.
* **Testado:** 10 testes novos em `vault_security_tests.rs` (168 no Rust) e 9 em `ProtectionTab.test.tsx` (134 no front). Conferido no app de desenvolvimento em 08/12/2026, clicando no botão e nas janelas nativas: campos vazios, Cancelar, senha igual à atual recusada, parada com a lista dos anexos que não conferem, a troca em si, a tela da Chave de Recuperação do cofre novo, e o cofre antigo aposentado (faixa, ícone, alterações recusadas, formato 4 no disco). Não conferido no celular nem com um segundo aparelho.
* **Limites:** nada do antigo é apagado sozinho, nem na nuvem; a sincronização do cofre novo é ligada à mão; o que estiver só em outro aparelho na hora da troca não vai para o cofre novo (fica no antigo, visível); o que já foi copiado por outra pessoa continua legível para ela.

### ✅ Anexo removido some de verdade (08/12/2026)
* **Antes:** tirar um anexo de uma nota que continua existindo deixava o arquivo cifrado na pasta `blobs` e na nuvem para sempre; e, se o app caísse entre gravar o cofre sem uma nota excluída e apagar os anexos dela, eles também ficavam.
* **Agora:** o cofre anota os anexos tirados de notas (`removedAttachments`, junto das notas excluídas), e o arquivo some deste aparelho, dos outros (pela junção) e da nuvem (entra no conjunto de mortos da sincronização), desde que nenhuma nota o use. Ao destravar o cofre, o app apaga os anexos mortos que tenham ficado para trás. Um arquivo gravado depois da remoção é mantido: é o mesmo anexo adicionado de novo, aqui ou num aparelho cujas notas ainda não chegaram. Cópias sem criptografia aceitas na janela logo após ativar a criptografia não trazem remoções. Versões anteriores ignoram a lista; se gravarem o cofre, ela se perde e os anexos removidos antes disso ficam (nada se perde).
* **Testado:** 5 testes novos em `vault_security_tests.rs` (159 no Rust). Não conferido no app nem no celular.
* **Limite:** um aparelho que baixou o anexo depois da remoção, mas antes de saber dela, fica com o arquivo (sobra, não perda).

### ✅ Senha do arquivo-chave separada da senha-mestra (08/12/2026)
* **Antes:** o arquivo-chave "com senha" guarda uma senha própria, escolhida no cadastro, mas a tela de destravar chamava o campo de "Senha-Mestra" e o erro falava em "senha-mestra combinada". Quem trocava a senha-mestra achava que o arquivo-chave passaria a usar a nova, e ele continuava com a antiga, sem aviso.
* **Agora (saída escolhida pelo dono: deixar claro que são senhas independentes):** o campo de destravar se chama "Senha do arquivo-chave"; o erro diz que é a senha combinada no cadastro, não a senha-mestra; o cadastro avisa que ela não muda com a senha-mestra; e "Trocar a senha-mestra" lista os arquivos-chave com senha própria e diz que, para mudá-la, é preciso remover e cadastrar o arquivo-chave de novo. Nada mudou na criptografia.
* **Testado:** testes no front (`ProtectionTab.test.tsx`); não conferido no app.

### ✅ Aviso de cópia recusada (08/12/2026)
* **Antes:** num cofre criptografado em pasta sincronizada por outro programa, uma versão sem criptografia vinda de um aparelho que ainda não sabia da criptografia era recusada em silêncio: o `vault.snote` virava `vault.snote.rejected-*`, e a cópia de conflito (`vault (1).snote`) ficava ignorada na pasta. As edições feitas nela sumiam do cofre sem aviso.
* **Agora:** enquanto houver uma dessas cópias na pasta, Configurações > Sincronização mostra um aviso com o nome de cada uma, o motivo e o botão "Mostrar na pasta", e o cofre ganha um sinal de atenção na lista. O app não apaga nem traz as notas sozinho (nada prova quem as escreveu); o aviso some quando o arquivo é apagado. O resumo do cofre traz `refusedCopies` (`vault::refused_copies_in`); o monitor de pasta avisa a tela quando a lista muda (`vault:refused-copies`); `reveal_refused_copy` só abre nomes dessa lista.
* **Testado:** testes no Rust (`vault_security_tests.rs`) e no front (`VaultSyncTab.test.tsx`); no `pnpm tauri dev` com perfil isolado, a cópia de conflito e a sobrescrita do `vault.snote` fizeram o aviso aparecer sozinho, e apagar os arquivos o tirou.
* **Continua:** as edições da cópia recusada não entram no cofre; trazê-las com segurança faz parte das falhas grandes.

### ✅ Mensagens de erro em inglês (08/12/2026)
* **Antes:** cerca de 230 mensagens do backend (Rust) e dos ajudantes do Android (Kotlin) estavam só em português, e quem usa o app em inglês as via assim: cofre trancado, arquivo-chave, Windows Hello, biometria, YubiKey, backup, nuvem, rede local, atalhos e post-its.
* **Agora:** todas têm versão em inglês, pelo `tr(pt, en)` e pela nova macro `trf!(pt, en, valores)` para textos com valores (`i18n.rs`); os tipos de erro (`VaultError`, `CryptoError`) também. Os rótulos que o app grava (forma de abrir "Senha Mestra"/"Master password", "Chave de Recuperação"/"Recovery Key", "Cofre Importado"/"Imported vault") saem no idioma em uso quando são criados. A interface já estava traduzida.
* **No Android:** os textos do `BiometricHelper`, `AttachmentExport`, `PickedFile` e `LocalSecretCipher` seguem o idioma do celular (`AppText.kt`), porque o Rust não lhes passa o idioma; só diferem do app se o idioma for escolhido nas Configurações. O `Fido2Helper` e o leitor de QR code já recebiam o idioma do app.
* **Proteção:** o teste `no_message_is_only_in_portuguese` (`i18n.rs`) lê o código Rust e falha se aparecer texto em português fora de `tr`/`trf!`, de um ramo para português ou de um log.
* **Testado:** 153 testes no Rust e 119 no front; o Rust compila para Android (`cargo check --target aarch64-linux-android`) e o Kotlin compila (`compileUniversalDebugKotlin`). Não conferido no app nem no celular.

### ✅ Abrir a pasta de um cofre que já está na lista (08/12/2026)
* **Antes:** "Abrir pasta de cofre neste computador" procurava o cofre pelo id gravado no `vault.snote`. A cópia restaurada de um backup, tirada da lista e aberta de novo, devolvia o cofre original sem aviso e não acrescentava nada.
* **Agora:** a mesma pasta, mesmo escrita de outro jeito, abre a entrada que já existe; uma cópia (a pasta do cofre da lista ainda tem o cofre) entra como cofre próprio, com id novo, como o restaurar já fazia; e um cofre da lista cuja pasta não tem mais o cofre é tomado como movido: a entrada passa a apontar para a pasta nova e mantém nome e vínculos de nuvem e rede local. Trazer da nuvem ou de um computador pareado continua recusando o cofre que já está aqui. Testes em `vault.rs`.
* **Limite:** se a pasta do cofre da lista estiver num disco desconectado, abrir uma cópia dele a toma como a pasta movida. Nada se perde: reabrir a pasta original, com o disco de volta, a acrescenta como cópia.

### ✅ Decidido — sem ML Kit no leitor de QR code (07/12/2026)
* **Por quê:** a página de divulgação de dados do ML Kit para Android (developers.google.com/ml-kit/android-data-disclosure) diz que os SDKs enviam ao Google informações do aparelho, do app e métricas de uso, sem opção para desligar; a licença (Termos de Serviço do ML Kit) não é livre; o leitor dependia do Google Play Services; e as bibliotecas traziam cerca de 3,3 MB de textos de licença (o `third-party-notices.json` foi de 1 MB para 4,4 MB).
* **No lugar:** zxing-cpp (Apache-2.0), que decodifica no aparelho, com CameraX numa tela própria (`QrScanner.kt`). Testado no Galaxy S23 em 07/12/2026: a tela abre, o Cancelar volta sem erro e a leitura do QR do computador pareou de novo.

### 🔍 Em reavaliação — TLS pós-quântico na sincronização com a nuvem
> **Status:** não implementado. Registrado em 05/12/2026, depois do aviso conjunto NSA/CISA/ONCD (02/12/2026) pedindo aceleração da migração para criptografia pós-quântica. Reavaliar quando houver detalhes públicos do que motivou o aviso, ou na próxima atualização de dependências.

* **Situação atual:** o `reqwest` 0.12 usa o rustls 0.23 com o provedor `ring`, que só negocia troca de chaves clássica (X25519/ECDHE). As conexões com o Google Drive e o OneDrive não usam o modo híbrido `X25519MLKEM768`.
* **O que fica exposto ("harvest now, decrypt later"):** o conteúdo do cofre não, porque já viaja cifrado com XChaCha20-Poly1305 (simétrico, resistente a computador quântico). Ficariam legíveis no futuro, para quem gravar o tráfego hoje: os tokens OAuth (o *refresh token* pode valer por anos se não for revogado) e metadados (nomes, tamanhos e datas dos arquivos).
* **O resto da criptografia não depende disso:** Argon2id, XChaCha20-Poly1305, SHA-256, DPAPI, Android Keystore e FIDO2 hmac-secret são simétricos ou locais. O A Note não usa ML-KEM/ML-DSA nem criptografia de chave pública para guardar as notas.
* **Caminho provável:** atualizar para o `reqwest` 0.13 ou trocar o provedor do rustls para o `aws-lc-rs`, que oferece `X25519MLKEM768` e volta sozinho ao clássico quando o servidor não aceita. Não muda nada para o usuário nem exige configuração no Google Cloud ou no cadastro do app na Microsoft.
* **Riscos a testar antes:** compilação do `aws-lc-sys` (código C) no Windows e, principalmente, no build cruzado do Android; tamanho do executável; mudanças de API no `cloud.rs`; confirmar, numa conexão real, qual grupo de troca de chaves foi negociado com cada provedor.
* **Enquanto isso:** desconectar a conta do Google Drive no app revoga o *refresh token* no Google (desde a 0.2.5; antes só apagava o registro local, e o token continuava válido). No OneDrive não há revogação por token para cliente público: é preciso remover o acesso do app na página da conta Microsoft.

### ✅ Otimização Aplicada — Desativação de GPU no WebView2 (`--disable-gpu`)
> **Status:** Ativada em `src-tauri/src/lib.rs` (facilmente reversível).

* **Onde foi feito:** início de `run()` em `src-tauri/src/lib.rs`, definindo `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--disable-gpu"` no Windows antes da criação das janelas (garantindo que o mural principal e os Post-its flutuantes compartilhem os mesmos argumentos do WebView2, sem conflito `ERROR_INVALID_STATE`).
* **Resultado real medido no executável `release` (`anote-e-note.exe`):**
  * `gpu-process`: caiu de **45,32 MB** para **12,79 MB** (**-72%**).
  * **Total em memória (Gerenciador de Tarefas):** caiu de **108,13 MB** para **73,64 MB** (**-34,5 MB / -32%**).
* **Como testar/desfazer se houver impacto visual** (ex.: lentidão ao arrastar Post-its transparentes ou *blur* do tema *Moderno*):
  * **Teste temporário sem recompilar:** rodar com `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=""` definido no ambiente.
  * **Reverter definitivamente:** remover o bloco `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` no início de `run()` em `src-tauri/src/lib.rs`.

### ✅ Otimização de Memória na Bandeja — Descarregamento do WebView2 (*Tray Hibernate*)
> **Status:** Implementada como opção configurável em *Configurações → Post-its & Borda → Inicialização & Bandeja do Windows* (**"Modo econômico na bandeja (liberar memória ao ocultar)"**).

**Contexto e medição real (build `release`, `anote-e-note.exe` de 5,98 MB):**
* No modo padrão instantâneo (`hibernateInTray: false`), ao minimizar o mural principal para a bandeja (`minimize_to_tray`), o app executa apenas `main_win.hide()`, mantendo o WebView2 carregado em memória (~73,6 MB com `--disable-gpu`, antes ~108 MB) com reabertura instantânea (`<50 ms`).
* Com o **Modo econômico na bandeja** ativado (`hibernateInTray: true`):
  * Ao fechar o mural para a bandeja (`X`) ou alternar pelo atalho global (`toggleBoard`), a geometria (posição, tamanho e estado maximizado) e o cofre ativo são preservados e a janela WebView2 principal (`main`) é destruída, enquanto `RunEvent::ExitRequested` (`api.prevent_exit()`) mantém vivo apenas o núcleo Rust (~4–10 MB de RAM quando não houver Post-its flutuantes abertos), o ícone da bandeja, os atalhos globais e os *watchers*. No início automático com o Windows (`--autostart`), graças a `"create": false` em `tauri.conf.json`, o WebView2 nem sequer chega a ser instanciado no boot.
  * Ao clicar na bandeja, usar o atalho global ou clicar em "Expandir no mural" a partir de um Post-it flutuante, a janela `main` é recriada fora da thread principal (evitando deadlock do WebView2 no Windows) na mesma geometria e já entrega qualquer ação pendente (como abrir a nota específica ou exibir aviso de desbloqueio).
  * Os cronômetros de **bloqueio automático por inatividade (`autoLockMinutes`)**, **sincronização periódica na nuvem** e **sincronização ao salvar (`sync_on_save`)** foram migrados para o backend Rust (`src-tauri/src/background.rs`), com *heartbeat* leve de atividade do mural e dos Post-its flutuantes, continuando ativos mesmo com o WebView2 hibernado.
  * Clicar em **"Sair"** na bandeja (ou fechar com `minimizeToTray: false`) encerra o processo normalmente.
