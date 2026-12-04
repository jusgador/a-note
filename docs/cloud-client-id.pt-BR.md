# Como criar o seu Client ID (Google Drive e OneDrive)

*[English](cloud-client-id.md)*

A sincronização direta com a nuvem do A Note não passa por servidor nenhum do projeto: o app fala
direto com a sua conta. Para isso, o Google e a Microsoft exigem que o aplicativo se identifique
com um **Client ID**, um cadastro gratuito que você faz uma vez no painel de cada provedor.

Você só precisa disso para a sincronização direta. Um cofre guardado numa pasta sincronizada por
outro programa (Syncthing, OneDrive Desktop, Google Drive Desktop etc.) não usa Client ID.

Antes de começar:

* **Use o mesmo Client ID em todos os seus dispositivos.** No Google Drive o app só enxerga os
  arquivos criados com o mesmo Client ID; com outro, o segundo dispositivo não encontra o cofre.
* Os painéis mudam de nome e de lugar com frequência. Se uma tela não bater com o texto, procure
  pelo nome do item.
* Estes passos foram escritos a partir do código do app e da documentação dos provedores e ainda
  não foram conferidos de ponta a ponta numa conta real.

## Google Drive

1. Abra <https://console.cloud.google.com> e crie um projeto (qualquer nome).
2. Em **APIs e serviços → Biblioteca**, procure **Google Drive API** e clique em **Ativar**.
3. Em **APIs e serviços → Tela de permissão OAuth** (em contas novas aparece como **Google Auth
   Platform**):
   * tipo de usuário **Externo**;
   * preencha o nome do app e os e-mails pedidos;
   * em **Público-alvo → Usuários de teste**, adicione o seu próprio e-mail.
4. Em **Credenciais → Criar credenciais → ID do cliente OAuth**, escolha o tipo **App para
   computador**.
5. Copie o **ID do cliente** (termina em `.apps.googleusercontent.com`) e a **chave secreta do
   cliente**.
6. No A Note, abra a aba de nuvem, clique em **Configurar Client ID**, cole os dois valores, salve
   e clique para conectar. O navegador abre a tela de login do Google.

O que saber:

* **Reconectar a cada 7 dias.** Enquanto o projeto estiver com status de publicação **Em teste**, o
  Google faz a autorização expirar em 7 dias. Para evitar, publique o app em **Público-alvo →
  Publicar app** (status "Em produção"). O A Note só pede a permissão `drive.file`, que dá acesso
  apenas aos arquivos que o próprio app criou.
* **Tela "O Google não verificou este app".** É esperada num Client ID pessoal: clique em
  **Avançado** e continue.
* **A chave secreta** de um app para computador não é tratada pelo Google como segredo de verdade,
  mas não a publique. O A Note a guarda no arquivo de configuração do seu perfil.
* O app cria uma pasta **A Note** no seu Drive e só mexe dentro dela.

## OneDrive

Para registrar um aplicativo, a Microsoft pede uma conta com acesso ao Microsoft Entra (uma conta
gratuita do Azure serve).

1. Abra <https://portal.azure.com> e vá em **Microsoft Entra ID → Registros de aplicativo → Novo
   registro**.
2. Dê um nome qualquer. Em **Tipos de conta com suporte**, escolha **Contas em qualquer diretório
   organizacional e contas pessoais da Microsoft**.
3. Deixe o URI de redirecionamento em branco e clique em **Registrar**.
4. No registro criado, abra **Manifesto** e acrescente o endereço de retorno do app à lista
   `replyUrlsWithType`:

   ```json
   "replyUrlsWithType": [
     { "url": "http://127.0.0.1/callback", "type": "InstalledClient" }
   ]
   ```

   Salve. A caixa de texto de URI de redirecionamento do portal não aceita endereços `http` com
   `127.0.0.1`; por isso a edição é pelo manifesto.
5. Na **Visão geral**, copie o **ID do aplicativo (cliente)**.
6. No A Note, abra a aba de nuvem, clique em **Configurar Client ID**, cole o valor, salve e clique
   para conectar.

O que saber:

* O A Note usa o endereço `http://127.0.0.1:<porta>/callback`, com uma porta diferente a cada
  conexão. Pela documentação da Microsoft, a porta é desconsiderada na comparação, mas o caminho
  (`/callback`) precisa ser igual ao registrado.
* Se a Microsoft responder com erro de *redirect URI* (código `AADSTS50011`), o endereço registrado
  não bateu com o que o app enviou: confira o passo 4.
* O app não usa segredo de cliente no OneDrive.
* O app cria uma pasta **A Note** no seu OneDrive e sincroniza dentro dela. A permissão pedida
  (`Files.ReadWrite`) alcança todos os seus arquivos; o app não lê nada fora da pasta dele.

## Desconectar e revogar

No A Note, desconectar a conta apaga a autorização guardada no dispositivo. Para revogar pelo lado
do provedor:

* Google: <https://myaccount.google.com/permissions>
* Microsoft: <https://account.microsoft.com/privacy/app-access>
