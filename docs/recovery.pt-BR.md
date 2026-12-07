# Recuperar um cofre sem o A Note

> 🇺🇸 **[Read in English](recovery.md)**

Se o aplicativo sumir, parar de funcionar ou não instalar mais, as notas de um cofre criptografado
continuam recuperáveis. O formato é aberto e usa só algoritmos públicos (Argon2id e
XChaCha20-Poly1305), sem servidor e sem nada guardado pelo autor. Para abrir o cofre bastam
**o arquivo do cofre** e **um segredo que você tenha** (a senha-mestra, a chave de recuperação ou
o arquivo-chave).

Este guia tem três partes: o que guardar desde já, como recuperar, e o formato completo para
quem quiser escrever a própria ferramenta.

---

## 1. O que guardar desde já

A recuperação só funciona se você tiver, fora do aparelho, estas três coisas:

1. **Uma cópia do cofre.** Pode ser qualquer uma destas:
   * a pasta do cofre (`vault.snote` + a pasta `blobs/`, se houver anexos). No Windows ela
     fica, por padrão, em `Documentos\A Note\<nome do cofre>`;
   * um backup `.sbackup` (*Configurações > Backup*);
   * a pasta na nuvem, se o cofre sincroniza com Google Drive, OneDrive, Syncthing, Nextcloud etc.

   No Android o cofre fica na área privada do app: se o telefone se perder e o cofre não
   sincronizava com a nuvem nem tinha um `.sbackup` exportado, não há o que recuperar.
2. **A chave de recuperação** (`ANOTE-XXXX-XXXX-...`), anotada em papel ou num gerenciador de
   senhas. É o caminho que sempre funciona: a senha você pode esquecer, e a biometria não sai do
   aparelho (veja a [seção 4](#4-métodos-que-não-servem-fora-do-app)).
3. **Uma cópia da ferramenta de recuperação e deste guia**, junto do backup: basta o arquivo
   [`recovery/anote-recovery.html`](../recovery/anote-recovery.html) (uma página só, que
   funciona sem internet) e este guia; se quiser, a pasta [`recovery/`](../recovery/) inteira.
   Assim você não depende de o repositório continuar no ar.

Vale fazer o teste uma vez: abra o cofre de exemplo na página (seção 2) e depois uma cópia do
seu cofre.

---

## 2. Como recuperar

### Caminho 1: instalar o A Note de novo

O mais simples, se for possível: instale o A Note (a mesma versão ou uma mais nova) em qualquer
computador com Windows, escolha *Adicionar cofre > Abrir pasta de cofre neste computador* e aponte para a pasta do cofre, ou
restaure o `.sbackup`. O código é livre (GPL-3.0), então também dá para compilá-lo a partir do
código-fonte, seguindo o [README](../README.pt-BR.md).

### Caminho 2: página offline no navegador (sem instalar nada)

[`recovery/anote-recovery.html`](../recovery/anote-recovery.html) é uma página única, com tudo
dentro dela. Abre em qualquer navegador atual (Firefox, Chrome, Edge, Safari), também no celular,
e funciona sem internet: ela é proibida de acessar a rede, então nada do que você abre sai do
aparelho.

1. Baixe o arquivo (no GitHub, botão *Download raw file*) ou use a cópia que você guardou, e
   abra-o com um duplo clique. Ela segue o idioma do navegador; os botões PT/EN no topo trocam.
2. Escolha o cofre: o `.sbackup`, o `vault.snote` ou, com *Escolher pasta do cofre*, a pasta
   inteira (assim os anexos da pasta `blobs/` vêm junto). Também dá para arrastar para a página.
3. Digite a senha-mestra **ou** a chave de recuperação (maiúsculas, espaços e hífens da chave não
   importam), ou escolha o arquivo-chave. Cada tentativa leva alguns segundos, de propósito.
4. As notas aparecem na tela, separadas em ativas, arquivadas e lixeira, com busca. Cada anexo
   tem um botão para baixar, e *Baixar tudo (.zip)* entrega tudo de uma vez, na mesma
   organização do script do caminho 3.

A página é gerada a partir de [`recovery/web/`](../recovery/web/) com `pnpm build:recovery`. Usa
três bibliotecas abertas (licença MIT): `@noble/ciphers` (XChaCha20-Poly1305), `hash-wasm`
(Argon2id) e `fflate` (ZIP).

### Caminho 3: script em Python (sem o aplicativo)

[`recovery/anote_recovery.py`](../recovery/anote_recovery.py) lê o cofre e grava cada nota,
decifrada, numa pasta comum. Funciona no Windows, macOS e Linux.

1. Instale o [Python 3](https://www.python.org/downloads/) (no Windows, marque *Add python.exe
   to PATH*).
2. Instale a única biblioteca de que o script precisa:
   ```powershell
   python -m pip install pynacl
   ```
3. Rode o script apontando para a pasta do cofre, para o `vault.snote` ou para o `.sbackup`:
   ```powershell
   python anote_recovery.py "D:\Backup\Meu cofre" -o "D:\Notas recuperadas"
   ```
   Ele lista os métodos de desbloqueio do cofre e pede a senha-mestra **ou** a chave de
   recuperação (tanto faz qual; maiúsculas, espaços e hífens da chave não importam). Cada
   tentativa leva alguns segundos, de propósito.

   Com arquivo-chave:
   ```powershell
   python anote_recovery.py "D:\Backup\Meu cofre" --keyfile "E:\minha.skey"
   ```
   Se o arquivo-chave foi cadastrado junto com uma senha, o script pede essa senha.

O resultado:

```text
Notas recuperadas/
├── notes.json                 # tudo o que o cofre guarda, em JSON legível
├── notes/                     # notas ativas
│   ├── 001 - Título.txt       # título, etiquetas, datas e o texto
│   ├── 001 - Título.html      # a nota formatada (abre no navegador)
│   └── 001 - Título/          # os anexos da nota, com o nome original
├── archived/                  # notas arquivadas
└── trash/                     # notas na lixeira
```

**Para testar antes de precisar:** a pasta [`recovery/sample/`](../recovery/sample/) tem um
cofre de exemplo e, em `credentials.json`, a senha (`exemplo de recuperação`), a chave de
recuperação e o arquivo-chave que o abrem. Abra `exemplo.sbackup` na página, ou:

```powershell
python anote_recovery.py sample\exemplo.sbackup -o teste
```

> ⚠️ O que sai da página ou do script **não é cifrado**. Recupere num computador de confiança, copie o que
> precisar e apague a pasta depois.

### Caminho 4: qualquer outra linguagem

A [seção 5](#5-o-formato-em-detalhe) descreve o formato inteiro. Qualquer linguagem com Argon2id
e XChaCha20-Poly1305 (libsodium, por exemplo, que existe para quase todas) abre o cofre em
algumas dezenas de linhas. O script Python e [`recovery/web/core.ts`](../recovery/web/core.ts)
servem de referência, e o cofre de exemplo traz os valores esperados em cada passo, para conferir
a sua ferramenta (veja [Conferindo a sua ferramenta](#conferindo-a-sua-ferramenta)).

---

## 3. Se a recuperação falhar

* **"Não abriu"**: a senha distingue maiúsculas, acentos e espaços, exatamente como foi
  digitada ao criar. Tente a chave de recuperação.
* **Cópia antiga:** uma senha trocada depois da cópia não abre a cópia; a senha da época,
  sim. Uma senha revogada continua abrindo cópias feitas antes da revogação.
* **Anexo ausente:** a cópia tem o `vault.snote`, mas não a pasta `blobs/`. As notas saem
  completas; só aquele anexo fica de fora.
* **Arquivo corrompido:** se o `vault.snote` foi danificado, nenhuma chave o abre. Procure outra
  cópia: o histórico de versões da nuvem, um `.sbackup` mais antigo, outro aparelho
  sincronizado, ou uma cópia de conflito criada pelo serviço de sincronização (`vault (1).snote`, `vault-NOMEDOPC.snote` e parecidos).

---

## 4. Métodos que não servem fora do app

| Método | Fora do A Note |
| --- | --- |
| Senha-mestra | ✅ funciona |
| Chave de recuperação | ✅ funciona |
| Arquivo-chave (sozinho ou com senha) | ✅ funciona, se você tiver o arquivo **idêntico** (um byte diferente já não serve) |
| Windows Hello | ❌ o segredo fica selado no Windows daquele computador e daquela conta |
| Biometria do Android | ❌ o segredo fica no Keystore daquele telefone |
| Chave FIDO2 / YubiKey | ⚠️ em tese, sim: com a mesma chave física e uma ferramenta FIDO2 (como a `python-fido2`), pedindo o `hmac-secret` da credencial `credentialIdB64` com o sal `hmacSaltB64`, no RP `a-note.local`. Não há ferramenta pronta para isso; prefira a chave de recuperação |

Um cofre criado com "chave física ou biometria" não tem senha: lá, a chave de recuperação é a
única saída independente.

---

## 5. O formato em detalhe

### Arquivos

| Arquivo | O que é |
| --- | --- |
| `vault.snote` | JSON (UTF-8) com os métodos de desbloqueio e as notas cifradas |
| `blobs/<sha256>.sblob` | um anexo (cifrado, se o cofre for cifrado); o nome é o SHA-256 do conteúdo **decifrado** |
| `*.sbackup` | um ZIP comum com `manifest.json`, `vault.snote` e `blobs/<sha256>.sblob` |

O `manifest.json` do `.sbackup` serve para conferir se a cópia está inteira: `magic` é
`ANOTE_BACKUP_V1`, `vaultSha256` é o SHA-256 do `vault.snote` que está no ZIP e `blobHashes` lista
os anexos. Ele não é necessário para abrir o cofre.

### `vault.snote`

```json
{
  "magic": "ANOTE_VAULT_V2",
  "version": 3,
  "vaultId": "…",
  "encrypted": true,
  "keySlots": [ { …slot… }, … ],
  "nonceB64": "…24 bytes em base64…",
  "ciphertextB64": "…notas cifradas, em base64…"
}
```

Um cofre **aberto** (sem criptografia) tem `"encrypted": false`, `keySlots` vazio e as notas em
claro no campo `plaintextPayload`, no mesmo formato do passo 5 abaixo. Os anexos dele também estão
em claro: o `.sblob` é o próprio arquivo, sem cabeçalho. `ANOTE_VAULT_V1` é o formato anterior,
igual para efeito de leitura.

Todo o base64 é o padrão (RFC 4648, com `+`, `/` e `=`).

### Slots (métodos de desbloqueio)

Cada método guarda a mesma **chave do cofre** (32 bytes aleatórios), cifrada com uma chave
derivada do segredo daquele método:

```json
{
  "kind": "password",
  "label": "Senha Mestra",
  "saltB64": "…16 bytes…",
  "nonceB64": "…24 bytes…",
  "wrappedDekB64": "…48 bytes: 32 da chave + 16 de autenticação…",
  "kdf": { "memoryKib": 65536, "iterations": 3, "parallelism": 1 },
  "requiresPassword": false
}
```

Sem o campo `kdf` (cofres da versão 0.2.4 ou anteriores), use `memoryKib` 32768, `iterations` 3,
`parallelism` 1.

**Segredo de cada tipo (`kind`)**, em bytes:

| `kind` | Segredo |
| --- | --- |
| `password` | a senha em UTF-8, exatamente como digitada (sem cortar espaços nem normalizar) |
| `recoveryKey` | a chave em maiúsculas, só com `A-Z`, `0-9` e `-` (o resto removido), em ASCII: `ANOTE-XXXX-…` |
| `keyfile` sem senha | `SHA256("ANOTE_KEYFILE_ONLY_V1\0" ‖ SHA256(arquivo))` |
| `keyfile` com `requiresPassword: true` | `SHA256("ANOTE_KEYFILE_PLUS_PASSWORD_V1\0" ‖ SHA256(arquivo) ‖ "\0" ‖ senha em UTF-8)` |
| `windowsHello`, `fido2Hmac` | segredo de 32 bytes que só o aparelho ou a chave física produzem (seção 4) |

(`‖` é concatenação; `\0` é o byte zero.)

### Passo a passo

1. Leia o `vault.snote` como JSON (num `.sbackup`, tire-o do ZIP primeiro).
2. Escolha os slots do tipo que corresponde ao segredo que você tem.
3. `kek = Argon2id(senha = segredo, sal = saltB64, memória = memoryKib KiB,
   passadas = iterations, paralelismo = parallelism, saída = 32 bytes)`, versão 0x13, sem
   segredo nem dados associados.
4. `chave_do_cofre = XChaCha20-Poly1305-Decifra(chave = kek, nonce = nonceB64 do slot,
   texto = wrappedDekB64)`, sem dados associados. Se a autenticação falhar, o segredo não é
   deste slot: tente o próximo.
5. `notas = XChaCha20-Poly1305-Decifra(chave = chave_do_cofre, nonce = nonceB64 do envelope,
   texto = ciphertextB64)`. O resultado é JSON:
   ```json
   {
     "notes": [
       {
         "id": "…", "title": "…", "contentHtml": "<p>…</p>", "plainText": "…",
         "tags": ["…"], "color": "yellow", "pinned": false, "archived": false,
         "deletedAt": null, "createdAt": "…", "updatedAt": "…",
         "attachments": [
           { "hash": "<sha256>", "filename": "foto.png", "mimeType": "image/png", "size": 1234 }
         ]
       }
     ]
   }
   ```
   `deletedAt` preenchido quer dizer que a nota está na lixeira; `archived: true`, que está
   arquivada. `contentHtml` é a nota formatada (HTML do editor) e `plainText`, o mesmo texto sem
   formatação. As imagens coladas na nota são anexos, não ficam dentro do HTML.

   O JSON tem outros campos, que servem à sincronização entre aparelhos e **podem ser ignorados**
   numa recuperação: no topo, `version`, `vaultId`, `updatedAt`, `deletedNotes` (notas apagadas
   de vez, só o id e a data), `revokedKeySlots` (métodos revogados) e `keySlotSeals` (impressões
   dos slots legítimos); em cada nota, `revision`, `edits`, `sortOrder` e `layoutAt`; em cada
   anexo, `id`, `isImage` e `createdAt`. Uma versão futura pode acrescentar campos: ignore o que
   não conhecer.
6. Cada anexo está em `blobs/<hash>.sblob`. Se o arquivo começa com os 8 bytes `ANOBLOB1`, os 24
   seguintes são o nonce e o resto é o texto cifrado: decifre com XChaCha20-Poly1305 e a chave do
   cofre, sem dados associados. Se não começa, é um anexo que ficou em claro, comum numa pasta da
   nuvem que já tinha o cofre antes de ele ser cifrado, ou depois de uma criptografia
   interrompida (a sincronização do app cifra esses anexos quando os encontra): use o arquivo
   como está. Nos dois casos, o SHA-256 do resultado tem de ser igual a `hash`; se não for, o anexo
   está danificado.

### Conferindo a sua ferramenta

A pasta [`recovery/sample/`](../recovery/sample/) é um cofre gravado pelo próprio app, com dados
fictícios. O `credentials.json` dela traz os segredos que o abrem e, em `expected`, o resultado
de cada passo, para você descobrir em qual passo a sua ferramenta erra:

| Campo de `expected` | O que deve dar |
| --- | --- |
| `passwordSlotId` | o `id` do slot `password` em `vault/vault.snote` |
| `passwordKekHex` | o passo 3 nesse slot, com a senha `password` |
| `keyfileSecretHex` | o segredo do arquivo `exemplo.skey` sozinho |
| `keyfilePlusPasswordSecretHex` | o segredo do arquivo com a senha `keyfilePassword` |
| `vaultKeyHex` | a chave do cofre (passo 4), a mesma em todos os slots |
| `noteTitle`, `attachmentFilename`, `attachmentSha256` | a nota com anexo e o anexo, depois dos passos 5 e 6; o conteúdo do anexo é `attachmentText` |

O mesmo cofre está em `exemplo.sbackup`, para testar a leitura do ZIP. A chave de recuperação
`recoveryKey` também abre o cofre; experimente digitá-la em minúsculas e com espaços.

Os testes em
[`src-tauri/src/recovery_recipe_tests.rs`](../src-tauri/src/recovery_recipe_tests.rs) seguem
estes passos, com as bibliotecas de criptografia e o JSON cru, sobre um cofre gravado pelo
próprio app. Se uma versão futura mudar o formato, esses testes falham, e este guia, a página e
o script precisam ser atualizados junto. A página e o script também têm testes próprios contra o
cofre de exemplo (`recovery/web/core.test.ts`).
