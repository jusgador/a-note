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
  Para trocar depois, veja [Trocar de conta ou de Client ID](#trocar-de-conta-ou-de-client-id).
* Os painéis mudam de nome e de lugar com frequência. Se uma tela não bater com o texto, procure
  pelo nome do item.
* Os dois registros descritos aqui foram usados para conectar contas pessoais reais em dezembro de
  2026. O do Google foi seguido de ponta a ponta, com o cofre sincronizando num computador com
  Windows e num celular Android.

## Google Drive

1. Abra <https://console.cloud.google.com> e crie um projeto **só para o A Note** (qualquer nome).
   Não aproveite o projeto de outro app: a tela de login do Google mostraria o nome dele, e publicar
   (passo 4) valeria para os dois.
2. Em **APIs e serviços → Biblioteca**, procure **Google Drive API** e clique em **Ativar**.
3. Em **APIs e serviços → Tela de permissão OAuth** (em contas novas aparece como **Google Auth
   Platform**, com o botão **Vamos começar**):
   * preencha o nome do app e o e-mail de suporte;
   * público **Externo**. **Interno** só existe para contas do Google Workspace de uma organização;
     numa conta pessoal do Gmail ele aparece desativado;
   * preencha o e-mail de contato e aceite a política de dados de usuário das APIs do Google;
   * **não envie logotipo**: com logo, publicar passa a exigir a verificação da marca pelo Google
     (domínio próprio, página inicial e política de privacidade).
4. Em **Público-alvo**, clique em **Publicar app**, para o status passar de **Em teste** para **Em
   produção**. Sem isso, a sincronização para a cada 7 dias (veja abaixo). Se o botão aparecer
   desativado com o aviso para concluir a configuração na página de Branding, mesmo com os campos
   obrigatórios preenchidos, tente de novo mais tarde: em dezembro de 2026 isso aconteceu logo depois
   da configuração e o botão foi liberado algum tempo depois, sem que ficasse claro o que o liberou.
5. Em **Clientes → Criar cliente** (em painéis antigos, **Credenciais → Criar credenciais → ID do
   cliente OAuth**), escolha o tipo **App para computador**. Serve também para o celular: o A Note
   faz o login pelo navegador nos dois.
6. Copie o **ID do cliente** (termina em `.apps.googleusercontent.com`) e a **chave secreta do
   cliente** na janela que aparece logo depois de criar: a chave não volta a ser mostrada inteira.
7. No A Note, abra **Configurações → Contas e aparelhos**. Enquanto o Google Drive não tem Client
   ID, o cartão dele mostra o formulário: cole os dois valores e clique em **Salvar Client ID**
   (depois, para trocá-los, use **Avançado: Client IDs**, no fim da aba). Em seguida clique em
   **Conectar Google Drive**. O navegador abre a tela de login do Google.

O que saber:

* **Por que publicar (passo 4).** Enquanto o projeto estiver **Em teste**, o Google faz a autorização
  expirar 7 dias depois do login. A sincronização então dá erro até você desconectar e conectar de
  novo. As notas continuam no dispositivo, e o que mudou nesse período é enviado quando você
  reconectar.
* **Se você já tinha conectado antes de publicar,** desconecte e conecte de novo em cada dispositivo:
  a autorização antiga foi emitida com o prazo de 7 dias.
* **Publicar não expõe os seus arquivos.** O app não vai para nenhuma loja, e ninguém ganha acesso ao
  seu Drive. Só passa a ser possível que outras contas façam login com o seu Client ID, cada uma no
  próprio Drive. O A Note só pede a permissão `drive.file`, que dá acesso apenas aos arquivos que o
  próprio app criou.
* **Se preferir ficar em teste,** adicione o seu e-mail em **Público-alvo → Usuários de teste**; sem
  isso, o Google recusa o login. Você terá de reconectar a cada 7 dias.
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
4. No registro criado, abra **Manifesto**, procure `publicClient` e acrescente o endereço de retorno
   do app à lista `redirectUris` dele (`web` e `spa` têm uma lista com o mesmo nome; não mexa nelas):

   ```json
   "publicClient": {
     "redirectUris": ["http://127.0.0.1/callback"]
   },
   ```

   Salve. A caixa de texto de URI de redirecionamento do portal não aceita endereços `http` com
   `127.0.0.1`; por isso a edição é pelo manifesto.
5. Na **Visão geral**, copie o **ID do aplicativo (cliente)**.
6. No A Note, abra **Configurações → Contas e aparelhos**. Enquanto o OneDrive não tem Client ID,
   o cartão dele mostra o formulário: cole o valor e clique em **Salvar Client ID** (depois, para
   trocá-lo, use **Avançado: Client IDs**, no fim da aba). Em seguida clique em **Conectar
   OneDrive**.

O que saber:

* O A Note usa o endereço `http://127.0.0.1:<porta>/callback`, com uma porta diferente a cada
  conexão. Pela documentação da Microsoft, a porta é desconsiderada na comparação, mas o caminho
  (`/callback`) precisa ser igual ao registrado.
* Se a Microsoft responder com erro de *redirect URI* (código `AADSTS50011`), o endereço registrado
  não bateu com o que o app enviou: confira o passo 4.
* O app não usa segredo de cliente no OneDrive.
* O app cria uma pasta **A Note** no seu OneDrive e sincroniza dentro dela. A permissão pedida
  (`Files.ReadWrite`) alcança todos os seus arquivos; o app não lê nada fora da pasta dele.

## Escolher onde cada cofre é guardado

Conectar uma conta não move nenhum cofre. Abra o cofre e, em **Configurações → Sincronização**,
clique em **Guardar também numa nuvem**, escolha a nuvem e a pasta e clique em **Sincronizar
agora**.

Em outro aparelho, para trazer um cofre que já está na nuvem, use **Adicionar cofre → Trazer da
nuvem** (o botão **+** da lista de cofres), ou **Ver cofres** no cartão da conta, em
**Configurações → Contas e aparelhos**.

Cada cofre usa uma nuvem por vez. Em **Trocar de nuvem**, a cópia antiga fica parada, sem ser apagada,
e os seus outros aparelhos continuam usando o lugar antigo até você fazer a mesma troca em cada um.

## Trocar de conta ou de Client ID

Quando você conecta outra conta, ou troca o Client ID, a conta conectada não enxerga a pasta que o
cofre usava: no Google Drive, um Client ID de outro projeto é outro aplicativo e só vê as pastas que
ele mesmo criou. As notas continuam nos aparelhos e nada se perde. O A Note percebe isso sozinho e
oferece um botão:

1. **No primeiro aparelho**, salve o Client ID novo (se for o caso) e conecte a conta em
   **Configurações → Contas e aparelhos**. O cartão da conta avisa que o cofre "ainda não está nesta
   conta". Toque em **Enviar para esta conta**: o app cria uma pasta com o nome do cofre e envia as
   notas.
2. **Nos outros aparelhos**, faça o mesmo. Agora o aviso diz que o cofre "já está nesta conta",
   enviado por outro aparelho. Toque em **Sincronizar com ele**: o cofre passa a usar essa pasta e as
   notas são juntadas, sem que nenhuma seja apagada.
3. Se quiser, apague a pasta antiga pelo site do provedor. O A Note não consegue apagá-la, porque a
   conta conectada não a enxerga. No Google Drive, com um Client ID novo, ela fica dentro de outra
   pasta **A Note**, já que o Drive aceita duas com o mesmo nome.

O mesmo aviso aparece no cartão vermelho de **Sincronização** do cofre, para quem chegar por lá. Um
cofre trancado recebe a pasta, mas as notas só sincronizam depois que ele for destravado.

## Desconectar e revogar

No A Note, desconectar a conta apaga a autorização guardada no dispositivo. Para revogar pelo lado
do provedor:

* Google: <https://myaccount.google.com/permissions>
* Microsoft: <https://account.microsoft.com/privacy/app-access>
