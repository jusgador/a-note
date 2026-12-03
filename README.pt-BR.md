# A Note

[![Licença: GPL v3](https://img.shields.io/badge/Licen%C3%A7a-GPLv3-blue.svg)](LICENSE)
[![Plataforma: Windows](https://img.shields.io/badge/Plataforma-Windows-0078D6.svg)](#desenvolvimento-windows)
[![Feito com Tauri v2](https://img.shields.io/badge/Feito%20com-Tauri%20v2-FFC131.svg)](https://v2.tauri.app/)

> 🇺🇸 **[Read this README in English](README.md)**

**A Note** é um aplicativo desktop pessoal, leve, **self-hosted** e com **criptografia zero-knowledge** para notas rápidas, combinando a simplicidade visual dos **Post-its Clássicos** e **notas flutuantes ancoráveis na borda da tela** com a organização do **Google Keep** — construído com **Tauri v2 (Rust)** + **React + TypeScript + Tailwind CSS**.

---

## Por que o A Note? Controle Self-Hosted e Criptografia Zero-Knowledge

A maioria dos aplicativos de notas obriga você a depender de nuvens proprietárias, contas obrigatórias, assinaturas e servidores que podem ler o seu conteúdo. **O A Note foi projetado no sentido oposto: você controla seus arquivos, onde eles ficam armazenados e quem possui as chaves.**

### Realmente Self-Hosted e Local-First
* **Sem servidores de terceiros, sem contas e sem telemetria:** o A Note roda 100% localmente na sua máquina. Não existe nenhum backend central por trás do aplicativo.
* **Cofres portáteis baseados em pastas:** cada cofre é apenas uma pasta autossuficiente no disco:
  ```text
  MeuCofre/
  ├── vault.snote          # Arquivo único cifrado com todas as notas, checklists, tags e metadados
  └── blobs/               # Criada apenas quando há imagens ou anexos (arquivos imutáveis)
      └── <sha256>.sblob
  ```
* **Sincronize do seu jeito (*Bring Your Own Storage*):** aponte seu cofre para qualquer pasta sincronizada pelo **Syncthing**, **Nextcloud**, **OwnCloud**, seu **NAS / rede local**, **Dropbox**, **Google Drive Desktop**, **OneDrive** ou pen drive. Um monitor em segundo plano detecta alterações externas e cópias de conflito automaticamente, fazendo *merge* nota por nota sem perda de dados.
* **Sincronização direta em nuvem opcional (BYOC):** conecte diretamente ao seu próprio **Google Drive** ou **OneDrive** usando seu próprio Client ID OAuth 2.0 (PKCE + loopback local) — sempre com criptografia *zero-knowledge*, de modo que a nuvem armazena apenas arquivos cifrados.
* **Backups portáteis cifrados (`.sbackup`):** exporte e restaure qualquer cofre em um único arquivo `.sbackup` com manifesto de integridade SHA-256, `vault.snote` e `blobs/*.sblob`, preservando 100% da criptografia.

### Arquitetura Criptográfica Zero-Knowledge
* **Criptografia moderna:** derivação de chave com **Argon2id** (32 MiB de memória, 3 iterações) combinada com criptografia autenticada **XChaCha20-Poly1305**.
* **Metadados também cifrados:** não apenas o texto das notas — títulos, tags, checklists e nomes de anexos permanecem cifrados dentro de `vault.snote`. Imagens e anexos são cifrados individualmente em `blobs/<sha256>.sblob`.
* **Separação DEK / KEK com *Key Slots*:** uma chave aleatória de dados (DEK) cifra o cofre, enquanto *Key Slots* independentes protegem essa chave. Assim você pode trocar a senha-mestra ou adicionar/revogar métodos de desbloqueio instantaneamente, sem precisar re-cifrar notas ou anexos. A revogação é sincronizada com os seus outros dispositivos, mas não alcança cópias feitas antes: um backup antigo ou uma versão anterior guardada pelo provedor de nuvem ainda abre com a senha que tinha na época.
* **Múltiplos métodos de desbloqueio (*Key Slots*):**
  * **Senha-mestra** + **Chave de Recuperação (*Recovery Key*)** gerada automaticamente
  * **Arquivo-Chave (*Keyfile*)** (`.skey` ou qualquer arquivo, sozinho ou como 2FA combinado com senha)
  * **Windows Hello** (PIN/biometria nativa selada por dispositivo via Windows DPAPI)
  * **Chave física FIDO2 / YubiKey** (`hmac-secret` 100% offline via `webauthn.dll` nativa do Windows)
* **Higiene de memória e execução:** chaves sensíveis são zeradas na memória ao serem descartadas (`zeroize`), tokens OAuth locais são protegidos via Windows DPAPI, há bloqueio automático por inatividade e atalho global para trancar todos os cofres — ocultando/destruindo imediatamente todos os post-its flutuantes abertos ao trancar.
* **Cofres abertos quando desejar:** também é possível criar cofres sem senha para anotações rápidas não sensíveis, com opção de ativar criptografia depois a qualquer momento.

---

## Funcionalidades

* **Múltiplos Cofres Independentes:** separe trabalho, vida pessoal e dados sensíveis em cofres distintos (criptografados ou abertos), cada um na pasta que preferir.
* **Post-its Flutuantes e Ancoragem na Borda:**
  * Destaque qualquer nota em uma janela flutuante minimalista sem moldura, sincronizada em tempo real com o mural principal.
  * Modo **Sempre no Topo (*Always on Top*)** e controle de **opacidade** global ou por nota.
  * **Ancoragem na borda da tela** (inspirada no Stiki): recolha o post-it para uma aba discreta na borda esquerda ou direita do monitor, deslizando para fora ao passar o mouse.
* **Editor Rico (TipTap):** títulos, formatação de texto, checklists interativas, blocos de código, links, colagem instantânea de prints (`Ctrl+V`), anexos cifrados, tags, fixar notas, arquivo, lixeira e busca instantânea.
* **Arrastar e Soltar & Menus de Contexto Nativos:** reorganize notas, arquive ou mova para a lixeira arrastando e soltando, além de menus nativos de botão direito para notas e cofres.
* **Temas e Personalização:** alterne entre **Post-it Clássico**, **Minimalista** e **Moderno (Vidro)**, cadastre cores personalizadas (HEX) e escolha fonte global (`Sans`, `Manuscrita`, `Monoespaçada`) e tamanho do texto.
* **Atalhos Globais Personalizáveis:** grave suas próprias combinações no sistema (Abrir/Ocultar Mural, Nova Nota Rápida Flutuante, Trancar Todos os Cofres) com detecção automática de conflitos no Windows.
* **Leve e Nativo:** feito em Tauri v2 (Rust + WebView2 nativo) com bandeja do sistema (*minimizar para a bandeja*) e opção de iniciar com o Windows.
* **Interface Bilíngue:** detecção automática do idioma do sistema com troca instantânea entre **Português (Brasil)** e **English**.

---

## Desenvolvimento (Windows)

### Pré-requisitos
* [Node.js](https://nodejs.org/) + [`pnpm`](https://pnpm.io/)
* [Rust](https://www.rust-lang.org/tools/install) (`rustup`)
* [Microsoft Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (carga de trabalho *Desenvolvimento para desktop com C++*)

### Executar em modo de desenvolvimento
```powershell
pnpm install
pnpm tauri dev
```

*(No Windows, você também pode usar o script auxiliar `iniciar.bat`.)*

### Rodar testes e checagem de tipos
```powershell
pnpm build
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
```

### Gerar instalador de produção (`.exe` / `.msi`)
```powershell
pnpm tauri build
```

*(Ou execute `gerar-instalador.bat` no Windows. Os instaladores são gerados em `src-tauri/target/release/bundle/`.)*

---

## Roadmap

* **Windows Desktop (v0.1.0):** Concluído — múltiplos cofres criptografados, *Key Slots* (Senha, *Recovery Key*, *Keyfile*, Windows Hello, FIDO2/YubiKey), post-its flutuantes com ancoragem na borda, atalhos globais, backup `.sbackup`, sync/merge de pastas e sync direto Google Drive / OneDrive.
* **Android (Planejado):** Cliente mobile Tauri v2 compartilhando o mesmo núcleo criptográfico em Rust, motor de sincronização, desbloqueio por biometria (Android Keystore) e suporte a YubiKey NFC/USB.

---

## Licença

Copyright (C) 2026 Ricardo Campos

Este programa é software livre: você pode redistribuí-lo e/ou modificá-lo sob os termos da **Licença Pública Geral GNU (GPL)** conforme publicada pela Free Software Foundation, na **versão 3** da Licença ou (a seu critério) qualquer versão posterior.

Este programa é distribuído na esperança de que seja útil, mas SEM NENHUMA GARANTIA; sem mesmo a garantia implícita de COMERCIALIZAÇÃO ou ADEQUAÇÃO A UM DETERMINADO PROPÓSITO. Consulte o arquivo [LICENSE](LICENSE) para o texto completo.
