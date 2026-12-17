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
* **Sincronize do seu jeito (*Bring Your Own Storage*):** aponte seu cofre para qualquer pasta sincronizada pelo **Syncthing**, **Nextcloud**, **OwnCloud**, seu **NAS / rede local**, **Dropbox**, **Google Drive Desktop**, **OneDrive** ou pen drive. Um monitor em segundo plano detecta alterações externas e cópias de conflito automaticamente, fazendo *merge* nota por nota. Quando a mesma nota foi editada em dois dispositivos em paralelo, a edição mais recente fica no lugar e a outra é guardada como uma nota separada "(Conflito/Conflict)", de modo que nenhum dos textos se perde.
* **Sincronização direta em nuvem opcional (BYOC):** conecte diretamente ao seu próprio **Google Drive** ou **OneDrive** usando [seu próprio Client ID OAuth 2.0](docs/cloud-client-id.pt-BR.md) (PKCE + loopback local) — sempre com criptografia *zero-knowledge*, de modo que, num cofre criptografado, a nuvem armazena apenas arquivos cifrados (veja [o que continua visível](#limitações-de-segurança)). No Google, publique o seu projeto: enquanto ele estiver "Em teste", a autorização expira a cada 7 dias e a sincronização para até você reconectar. Cada cofre usa uma nuvem por vez: dá para trocar, mas a cópia antiga fica parada e os outros aparelhos precisam trocar também. A sincronização não substitui o backup `.sbackup`, porque o que você apaga também some da nuvem.
* **Sincronização pela rede local, sem nuvem (nova, veja [o que falta testar](#limitações-de-segurança)):** um computador com o A Note aberto atende, por HTTPS na sua própria rede, os aparelhos que você pareou com ele por um QR code, lido pelo próprio A Note no celular, ou por um código colado (Configurações > Contas e aparelhos > Rede local). O aparelho só aceita o certificado daquele computador, e o computador guarda apenas um resumo do token do aparelho. Funciona sozinha ou junto com a nuvem: cada vínculo sincroniza por conta própria, com o mesmo *merge* nota por nota. Os dois precisam estar abertos na mesma rede ao mesmo tempo, e o Firewall do Windows precisa permitir o A Note em redes privadas.
* **Backups portáteis cifrados (`.sbackup`):** exporte e restaure qualquer cofre em um único arquivo `.sbackup` com manifesto SHA-256 (detecta corrupção, não adulteração proposital), `vault.snote` e `blobs/*.sblob`, preservando 100% da criptografia.
* **Recuperável sem o aplicativo:** o formato é aberto e documentado. Se o A Note um dia parar de funcionar, [um guia curto, uma página offline que abre em qualquer navegador e um script em Python](docs/recovery.pt-BR.md) decifram um cofre ou `.sbackup` com a senha, a chave de recuperação ou o arquivo-chave.

### Arquitetura Criptográfica Zero-Knowledge
* **Criptografia moderna:** derivação de chave com **Argon2id** (64 MiB de memória, 3 iterações) combinada com criptografia autenticada **XChaCha20-Poly1305**.
* **Metadados também cifrados:** não apenas o texto das notas — títulos, tags, checklists e nomes de anexos permanecem cifrados dentro de `vault.snote`. Imagens e anexos são cifrados individualmente em `blobs/<sha256>.sblob`.
* **Separação DEK / KEK com *Key Slots*:** uma chave aleatória de dados (DEK) cifra o cofre, enquanto *Key Slots* independentes protegem essa chave. Assim você pode trocar a senha-mestra ou adicionar/revogar métodos de desbloqueio instantaneamente, sem precisar re-cifrar notas ou anexos. A revogação é sincronizada com os seus outros dispositivos, mas não alcança cópias feitas antes: um backup antigo ou uma versão anterior guardada pelo provedor de nuvem ainda abre com a senha que tinha na época. A chave dos dados em si não é trocada; por isso revogar uma senha não protege contra quem já tinha essa senha e uma cópia do cofre. Para esse caso existe **Trocar a senha e a chave do cofre**, que cria um cofre novo com chave nova (veja [Limitações de segurança](#limitações-de-segurança)).
* **Múltiplos métodos de desbloqueio (*Key Slots*):**
  * **Senha-mestra** + **Chave de Recuperação (*Recovery Key*)** gerada automaticamente
  * **Arquivo-Chave (*Keyfile*)** (`.skey` ou qualquer arquivo, sozinho ou como 2FA combinado com senha)
  * **Windows Hello** (PIN/biometria nativa selada por dispositivo via Windows DPAPI)
  * **Chave física FIDO2 / YubiKey** (`hmac-secret` 100% offline via `webauthn.dll` nativa do Windows)
* **Higiene de memória e execução:** a chave do cofre é zerada na memória ao ser descartada (`zeroize`); o texto das notas e as senhas digitadas ficam em memória comum enquanto o cofre está destravado. No Windows, tokens OAuth locais são protegidos via Windows DPAPI, há bloqueio automático por inatividade e atalho global para trancar todos os cofres — ocultando/destruindo imediatamente todos os post-its flutuantes abertos ao trancar.
* **Cofres abertos quando desejar:** também é possível criar cofres sem senha para anotações rápidas não sensíveis, com opção de ativar criptografia depois a qualquer momento.

---

## Funcionalidades

* **Múltiplos Cofres Independentes:** separe trabalho, vida pessoal e dados sensíveis em cofres distintos (criptografados ou abertos), cada um na pasta que preferir.
* **Post-its Flutuantes e Ancoragem na Borda:**
  * Destaque qualquer nota em uma janela flutuante minimalista sem moldura, sincronizada em tempo real com o mural principal.
  * Modo **Sempre no Topo (*Always on Top*)** e controle de **opacidade** global ou por nota.
  * **Ancoragem na borda da tela** (inspirada no Stiki): recolha o post-it para uma aba discreta na borda esquerda ou direita do monitor, deslizando para fora ao passar o mouse.
* **Editor Rico (TipTap):** títulos, formatação de texto, checklists interativas, blocos de código, links, colagem instantânea de prints (`Ctrl+V`), anexos cifrados, tags, fixar notas, arquivo, lixeira e busca instantânea.
* **Escrita à Mão:** escreva ou desenhe numa folha em tela cheia com caneta (como a S Pen), dedo ou mouse. A pressão da caneta muda a espessura do traço, a mão apoiada na tela não risca, e a página entra na nota como imagem, cifrada como os outros anexos. No Android, segurar o botão lateral da S Pen ao encostar apaga.
* **Arrastar e Soltar & Menus de Contexto Nativos:** reorganize notas, arquive ou mova para a lixeira arrastando e soltando, além de menus nativos de botão direito para notas e cofres.
* **Temas e Personalização:** alterne entre **Post-it Clássico**, **Minimalista** e **Moderno (Vidro)**, cadastre cores personalizadas (HEX) e escolha fonte global (`Sans`, `Manuscrita`, `Monoespaçada`) e tamanho do texto.
* **Atalhos Globais Personalizáveis:** grave suas próprias combinações no sistema (Abrir/Ocultar Mural, Nova Nota Rápida Flutuante, Trancar Todos os Cofres) com detecção automática de conflitos no Windows.
* **Leve e Nativo:** feito em Tauri v2 (Rust + WebView2 nativo) com bandeja do sistema (*minimizar para a bandeja*) e opção de iniciar com o Windows.
* **Interface Bilíngue:** detecção automática do idioma do sistema com troca instantânea entre **Português (Brasil)** e **English**.

---

## Instalação

Os instaladores do Windows (`.exe` e `.msi`) e o APK do Android (`A.Note_<versão>_android-arm64.apk`) ficam na [release mais recente](../../releases/latest). Use sempre a versão mais recente: as etiquetas antigas continuam no histórico só como registro, e as versões anteriores não têm as correções de segurança feitas depois delas.

* **Windows:** os instaladores não têm assinatura digital, porque o projeto não tem um certificado de assinatura de código. Por isso, ao abrir o instalador, o Windows SmartScreen mostra "O Windows protegeu o computador": clique em **Mais informações** e depois em **Executar assim mesmo**. Antes disso, confira se o arquivo é o que foi publicado, comparando o SHA-256 dele com o que está nas notas da release:
  ```powershell
  Get-FileHash ".\A.Note_<versão>_x64-setup.exe" -Algorithm SHA256
  ```
* **Android:** o APK é instalado fora de uma loja, então o Android pede para você permitir "instalar apps desconhecidos" ao aplicativo que abrir o arquivo (o navegador ou o gerenciador de arquivos). O APK é assinado com a chave própria do projeto; o SHA-256 do certificado é `0f57d02c3191eaa5573995b68dd9d735c509befa4c423ced36dbf4f27b05723e`, e dá para conferi-lo com `apksigner verify --print-certs` antes de instalar.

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
pnpm release
```

`pnpm release` executa o `tauri build` tirando dos binários as pastas da máquina que compilou (`C:\Users\<nome>\...`, a pasta do projeto); um `pnpm tauri build` direto as deixa embutidas.

*(Ou execute `gerar-instalador.bat` no Windows. Os instaladores são gerados em `src-tauri/target/release/bundle/`.)*

---

## Roadmap

* **Windows Desktop (v0.1.0):** Concluído — múltiplos cofres criptografados, *Key Slots* (Senha, *Recovery Key*, *Keyfile*, Windows Hello, FIDO2/YubiKey), post-its flutuantes com ancoragem na borda, atalhos globais, backup `.sbackup`, sync/merge de pastas e sync direto Google Drive / OneDrive.
* **Android (Beta):** o código está neste repositório e compila; o app é um cliente Tauri v2 que compartilha o mesmo núcleo criptográfico em Rust e o mesmo motor de sincronização. Foi testado em dezembro de 2026 num celular (Galaxy S23, Android 16), com o build de release assinado com a chave própria do projeto: criar cofres com e sem senha, destravar por senha, Chave de Recuperação, arquivo-chave, biometria (Android Keystore) e chave física (YubiKey / FIDO2) por NFC e USB, anexos, backups, login e sincronização com o Google Drive e o OneDrive, e sincronização pela rede local com um computador Windows. A chave física é compatível com as cadastradas no Windows, nos dois sentidos. O cofre com duas chaves físicas também foi testado, assim como a foto tirada pela câmera como anexo e a função Trocar a senha e a chave do cofre. A foto tirada pela câmera passa por um arquivo na pasta do app em Android/data, fora do cofre, até entrar na nota: o app apaga esse arquivo quando sai da tela, e o que tiver sobrado ali quando abre. Também testados no celular: digital nova cadastrada (o app avisa que a biometria do cofre foi invalidada; o cofre abre por outra forma e a biometria pode ser cadastrada de novo) e uma chave física com PIN cadastrada no Windows sem a opção de exigir o PIN (o celular pede o PIN e o cofre abre). A escrita à mão com a S Pen também foi testada nesse celular (é um Galaxy S23 Ultra), inclusive apagar segurando o botão lateral ao encostar.

---

## Limitações de segurança

Limites conhecidos da versão atual, para você decidir o que confiar a ela:

* **O que continua visível fora da cifra.** Num cofre criptografado, quem consegue ler a pasta do cofre ou a pasta na nuvem vê: o identificador do cofre; o tamanho e a data do `vault.snote`, que dão ideia de quanto texto há e de quando ele mudou pela última vez; quantos anexos existem e o tamanho de cada um; o nome de arquivo de cada anexo, que é o SHA-256 do conteúdo sem cifra (o bastante para confirmar que você tem um arquivo que essa pessoa já possui); e, de cada método de desbloqueio, o tipo (senha, Chave de Recuperação, arquivo-chave, chave física, Windows Hello ou biometria), o rótulo e a data de criação, o custo do Argon2id, se o arquivo-chave pede também a senha, se a chave física é usada com PIN, o identificador da credencial da chave física e o nome do dispositivo gravado com um slot do Windows Hello ou da biometria (o nome do computador ou o modelo do celular). Cofres abertos são gravados exatamente como são.
* **A lista de cofres do próprio app não é criptografada.** Ela fica no aparelho, fora da pasta do cofre e fora da nuvem (`%APPDATA%\ANote\registry.json` no Windows; o armazenamento privado do app no Android). Quem consegue ler os seus arquivos nesse aparelho vê nela: o nome e a pasta de cada cofre, se ele é criptografado e quando foi criado e aberto pela última vez; a nuvem com que ele sincroniza, o nome da pasta nela e a data e o resultado da última sincronização; os aparelhos e computadores pareados (nome, endereços na rede, data); as configurações do app, inclusive o Client ID e o client secret do Google, se você informou os seus; e a posição de cada post-it flutuante na tela, pelo identificador da nota. Nenhum texto de nota está ali. Os tokens das contas e os segredos da rede local ficam à parte, protegidos pelo Windows DPAPI ou pelo Android Keystore. Ao lado dessa lista, na pasta `last-saved`, fica a cópia própria do app do último arquivo que ele gravou de cada cofre criptografado: cifrada com a chave do cofre, como o próprio cofre, com o texto das notas e sem os anexos. Ela é apagada quando você remove o cofre da lista no app, não quando apaga a pasta do cofre à mão.
* **Revogar não é trocar a chave; para isso há uma função própria.** Mudar a senha ou remover um método de desbloqueio não muda a chave que cifra os dados. Quem tinha a senha antiga *e* uma cópia do arquivo do cofre continua lendo versões posteriores que conseguir obter, e poderia forjar alterações nele. Se você acha que alguém descobriu a senha, use Configurações > Proteção > **Trocar a senha e a chave do cofre**: o app cria um cofre novo com chave nova, copia as notas e os anexos conferindo um a um, e aposenta o antigo, que fica só para conferência e deixa de aceitar alterações em todos os aparelhos. Nenhuma forma de abrir passa para o cofre novo: ele nasce com a senha nova e uma nova Chave de Recuperação. Depois é com você: ligar a sincronização no cofre novo, trazê-lo nos outros aparelhos, cadastrar de novo arquivo-chave, chave física e biometria, e apagar o cofre antigo, as cópias dele na nuvem e os backups antigos. O que estiver só em outro aparelho na hora da troca não vai para o cofre novo: sincronize antes. E o que alguém já copiou continua legível para essa pessoa: se as notas guardavam senhas, troque-as também. Versões até a 0.2.7 se recusam a abrir um cofre aposentado.
* **Com o cofre destravado, as formas de abri-lo mudam sem confirmar a senha atual.** Quem estiver diante do app pode trocar a senha, cadastrar ou remover um arquivo-chave, uma chave física ou a biometria e gerar uma Chave de Recuperação nova. Isso é proposital: é o caminho de quem esqueceu a senha e destravou de outro jeito. Use o bloqueio automático e tranque o cofre ao sair de perto. As formas de abrir e as datas de cadastro ficam visíveis em Configurações > Proteção.
* **Trancar o cofre fecha os post-its flutuantes na hora.** É de propósito: nenhum texto decifrado fica na tela de um cofre trancado. O post-it salva sozinho meio segundo depois da última tecla; por isso, antes de trancar, o app pede aos post-its abertos que salvem o que ainda têm e espera por eles, por até um segundo e meio; só então tranca e os fecha. O que um post-it não conseguir salvar nesse tempo se perde: é o caso de o salvamento estar falhando, e o post-it então mostra o motivo e um ponto vermelho.
* **Um script dentro da janela principal poderia fazer tudo o que a tela faz.** A janela principal pode chamar todos os comandos internos: ler as notas dos cofres destravados, trocar a senha, apagar notas. A janela de um post-it flutuante só chama os treze de que precisa (ler e salvar uma nota de que tem o identificador, anexos, a própria janela, as configurações com que é desenhada): um script ali não conseguiria listar as notas, mudar as formas de abrir o cofre, exportar um backup, excluir um cofre nem chegar à nuvem. O que nenhuma janela consegue é indicar um arquivo ou uma pasta: um arquivo-chave, um backup ou um cofre só é lido ou gravado num lugar que você escolheu numa janela do sistema aberta pela parte interna do app, e a página não abre essa janela sozinha. O que impede um script estranho de rodar ali são duas barreiras: o texto das notas é limpo antes de ir para a tela (só passam marcações de texto simples), e a política de conteúdo do app só aceita os scripts dele mesmo. Não há uma terceira barreira depois delas. Notas podem chegar de backups importados, de cofres compartilhados e de pastas sincronizadas; num cofre sem criptografia, quem grava na pasta escreve nelas o que quiser.
* **Quem consegue gravar na pasta do cofre** não lê um cofre criptografado nem acrescenta notas a ele, mas pode danificá-lo: apagar arquivos ou pôr versões antigas no lugar deles. Um `vault.snote` antigo não desfaz o que um aparelho tinha gravado: de cada cofre criptografado o app guarda, fora da pasta do cofre, uma cópia própria do último arquivo que gravou, e a junta de volta quando você destrava. As notas mais novas voltam, uma senha que você já tinha trocado continua recusada, a pasta recebe de novo o cofre inteiro, e o app avisa que o arquivo estava mais antigo. Com o cofre destravado, o app junta o arquivo antigo com o que tem e grava de novo a versão atual. Os limites: essa cópia fica na pasta de configuração do próprio app, então não detém quem usa a sua conta no aparelho; um aparelho que nunca teve a versão nova não tem com o que comparar; cofres abertos não têm essa cópia; e os anexos também não (um arquivo de anexo apagado só volta de outro aparelho ou da nuvem). Isso também quer dizer que pôr um arquivo antigo de volta por conta própria não faz o cofre voltar no tempo: para isso, restaure um backup, que entra como outro cofre. Um anexo posto no lugar de outro é recusado quando você o abre, porque o conteúdo é conferido com o nome do arquivo. E um `vault.snote` que a chave do cofre não abre (danificado, ou gravado com outra chave) não é sobrescrito numa pasta sincronizada por outro programa: o app o guarda como `vault.snote.unreadable-*` e avisa em Configurações > Sincronização. O mesmo vale para uma cópia de conflito (`vault (1).snote`) que a chave não abre. O app não consegue ler o que está nesses arquivos; eles ficam guardados para você decidir.
* **Ativar a criptografia não apaga as cópias antigas.** Cópias feitas enquanto o cofre ainda era aberto (backups antigos, histórico de versões ou lixeira do provedor) continuam legíveis. Se o app fechar no meio da ativação, os anexos que ainda não tinham sido cifrados ficam em claro na pasta até o cofre ser destravado de novo, quando o app termina de cifrá-los. E a primeira sincronização depois de ativar ainda traz as notas da cópia sem criptografia que está na nuvem ou no computador pareado: é assim que entra o que outro aparelho escreveu antes de saber da criptografia. Elas entram sem substituir nada do que é seu: a nota que você não tem é acrescentada, e a que é diferente da sua entra como cópia "(Conflito)", ao lado dela; assim, quem conseguia gravar nessa cópia não consegue, por ela, trocar o texto de uma nota sua. Exclusões e formas de abrir que estejam nela são ignoradas, e depois dessa sincronização cópias sem criptografia são recusadas.
* **Um aparelho que ainda não sabe da criptografia tem as edições recusadas.** Depois de ativar a criptografia, sincronize e destrave o cofre nos outros aparelhos antes de voltar a editar neles. Se um deles continuar gravando o cofre sem criptografia numa pasta sincronizada por outro programa, o app recusa essa versão, porque nada prova quem a escreveu: ela fica na pasta como `vault.snote.rejected-*` ou como cópia de conflito (`vault (1).snote`), e Configurações > Sincronização avisa, com o nome do arquivo. As edições feitas nela não entram no cofre sozinhas. Para recuperá-las, use **Ver as notas desta cópia** nesse aviso: o app mostra quais notas o arquivo traria e, se você confirmar, acrescenta as notas que o cofre não tem e põe as que são diferentes como cópias "(Conflito)", ao lado das suas. Nada do que o cofre tem é substituído ou apagado; o que o arquivo diz sobre exclusões e formas de abrir é ignorado; um anexo só vem junto se o arquivo dele está na pasta do cofre e confere com o nome; e o arquivo recusado, que guarda as notas sem criptografia, é apagado no fim. Nada prova quem escreveu esse arquivo: traga as notas só se forem suas. Um arquivo que a chave do cofre não abre (`vault.snote.unreadable-*`) não pode ser lido assim.
* **O OneDrive guarda a cópia sem cifra.** Depois de ativar a criptografia num cofre sincronizado com o OneDrive, o `vault.snote` e os anexos anteriores vão para a lixeira do OneDrive, onde continuam legíveis. Esvazie a lixeira em onedrive.com depois. O Google Drive os apaga de vez.
* **Cofre criptografado sem senha.** Ao criar um cofre você pode escolher "Chave física ou biometria": ele nasce só com a Chave de Recuperação e abre no dia a dia com chave física (FIDO2, no Windows ou, no Android, por NFC/USB), Windows Hello ou biometria. Sem senha não há o que adivinhar a partir de uma cópia do arquivo; em troca, perder a chave física e a Chave de Recuperação é perder o cofre. O app não deixa remover o último método que funciona fora do aparelho (o Windows Hello e a biometria ficam presos a ele).
* **Métodos de desbloqueio forjados são ignorados, com uma exceção.** A lista de métodos fica fora da cifra, mas o conteúdo cifrado guarda um selo de cada um: o que alguém acrescentar ou alterar na pasta do cofre ou na nuvem, sem ter a chave, é descartado. Cofres gravados antes da v0.2.5 ainda não têm esses selos; na primeira vez que são abertos, os métodos do arquivo são aceitos como estão. Um método forjado não abre o cofre: o máximo que faz é atrasar uma tentativa de desbloqueio.
* **A senha mínima tem 4 caracteres.** Use uma longa: o arquivo do cofre pode ser atacado offline. Ao escolher a senha, o app mostra uma estimativa da força dela, mas não impede nenhuma.
* **Cópias antigas mantêm o custo antigo.** Cofres criados até a v0.2.4 usavam Argon2id com 32 MiB. A senha passa para 64 MiB na primeira vez que você destrava o cofre com ela; a chave de recuperação, na primeira vez que você a usa. A mudança chega aos seus outros dispositivos pela sincronização. Cópias anteriores do `vault.snote` (backups, histórico de versões da nuvem) continuam com o custo antigo. Depois dessa atualização, dispositivos com a v0.2.4 ou anterior não abrem mais o cofre até serem atualizados.
* **A conexão com o Google Drive e o OneDrive usa TLS clássico** (sem troca de chaves pós-quântica). As notas já viajam cifradas; o que alguém que grave o tráfego hoje poderia ler no futuro são os tokens OAuth e os nomes e tamanhos dos arquivos. Desconectar a conta do Google Drive no A Note cancela a autorização no Google, e os tokens antigos deixam de valer. No OneDrive o app não consegue cancelá-la: depois de desconectar, remova o acesso do A Note em account.live.com/consent/Manage.
* **Windows Hello** é uma confirmação na tela; o segredo que ele libera é protegido pelo Windows DPAPI (a sua conta do Windows), não por hardware biométrico.
* **Android:** os tokens OAuth são cifrados com uma chave AES-256-GCM do Android Keystore, sem pedir digital, para a sincronização continuar com o app em segundo plano; os gravados pela v0.2.5 ou anterior são cifrados na próxima leitura. Testado num celular: o arquivo de tokens fica cifrado, e depois de fechar o app à força e abri-lo de novo a sincronização segue sem novo login. O A Note não sincroniza com o app fechado, porque para isso a chave do cofre teria de ficar fora da memória do app: ele sincroniza quando sai da tela e quando você volta a ele. O que não pôde ser enviado fica marcado na lista de cofres e em Configurações > Sincronização, e sobe assim que o cofre é destravado.
* **A sincronização pela rede local** foi testada por testes automáticos (um servidor e um aparelho no mesmo computador, por HTTPS de verdade) e entre um computador Windows e um celular no mesmo Wi-Fi: leitura do QR code pelo app, pareamento, sincronização de um cofre criptografado nos dois sentidos, um cofre do computador trazido ao celular, anexos nos dois sentidos, uma sincronização com o cofre trancado no computador (as edições dos dois lados apareceram ao destravar, sem cópia de conflito) e o computador sem responder, com o servidor do A Note parado nele (a nota fica no celular, o app avisa, e ela chega sozinha quando o servidor volta). Também testados: a troca de rede no celular (do Wi-Fi para os dados móveis e de volta) e o computador fora da rede por alguns minutos, com o Wi-Fi dele desligado; nos dois casos, a nota escrita nesse meio-tempo chegou sozinha ao computador depois que a rede voltou. Ainda não testados: o computador desligado de fato ou reiniciado, e a mudança de endereço do computador (o celular o procura nos endereços do pareamento e pelo `nome.local`). Na primeira vez que a rede local é ligada, o Firewall do Windows pergunta se libera o A Note; o app não avisa antes disso. Todo aparelho pareado vê todos os cofres do computador. O leitor de QR code do Android decodifica no próprio aparelho com o zxing-cpp (Apache-2.0), sem o Google Play Services e sem enviar nada a ninguém. Um aparelho pareado lê os cofres do computador como estão no disco: um cofre sem criptografia vai em claro para ele. Com o cofre destravado no computador, tudo o que o aparelho envia é conferido com a chave do cofre; com o cofre trancado não há como conferir, e o `vault.snote` enviado toma o lugar do que está lá, desde que o aparelho tenha partido da versão atual dele. A troca de chaves desse HTTPS é a clássica (X25519).
* **A sincronização com a nuvem** foi testada com contas reais do Google Drive e do OneDrive (v0.2.3), no Windows e num celular. A sincronização entre dois dispositivos na mesma conta foi testada no Google Drive (dois computadores, v0.2.3); no OneDrive, só contra um provedor simulado. Trazer um cofre de volta à conta depois de trocar de conta ou de Client ID foi testado no Google Drive, num celular; no OneDrive, não. Duas correções só rodaram contra o provedor simulado: a troca de um anexo danificado na nuvem pela cópia boa de outro aparelho, e a regra pela qual as notas da cópia sem criptografia entram sem substituir nada na primeira sincronização depois de ativar a criptografia.
* **Compatibilidade:** os cofres gravados pela v0.2.0 ou posterior usam uma assinatura de arquivo nova. A v0.1.0 se recusa a abri-los; atualize todos os dispositivos. A regra vale para toda mudança de formato: quando um aparelho com app mais novo grava o cofre num formato que o app de outro aparelho não conhece, esse outro aparelho se recusa a ler esse arquivo ou a gravar por cima dele, e pede a atualização, em vez de estragar o que o app novo gravou. Pela nuvem e pela rede local, o cofre do aparelho desatualizado continua como estava, e tudo é juntado depois da atualização. Numa pasta sincronizada por outro programa, o arquivo novo chega por cima do antigo: o cofre não abre mais ali até atualizar, e uma nota que estiver sendo editada nessa hora não é salva (o app mostra o motivo e mantém a nota aberta, para você copiar o texto).

---

## Licença

Copyright (C) 2026 Ricardo Campos

Este programa é software livre: você pode redistribuí-lo e/ou modificá-lo sob os termos da **Licença Pública Geral GNU (GPL)** conforme publicada pela Free Software Foundation, na **versão 3** da Licença ou (a seu critério) qualquer versão posterior.

Este programa é distribuído na esperança de que seja útil, mas SEM NENHUMA GARANTIA; sem mesmo a garantia implícita de COMERCIALIZAÇÃO ou ADEQUAÇÃO A UM DETERMINADO PROPÓSITO. Consulte o arquivo [LICENSE](LICENSE) para o texto completo.

Os componentes de terceiros que vão dentro do app, cada um sob a sua licença, estão listados com os avisos e os textos das licenças em [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) e no próprio app, em Configurações → Sobre & Licenças.
