# Creating your own Client ID (Google Drive and OneDrive)

*[Português](cloud-client-id.pt-BR.md)*

A Note's direct cloud sync does not go through any server of the project: the app talks straight to
your account. For that, Google and Microsoft require the application to identify itself with a
**Client ID**, a free registration you make once in each provider's console.

You only need this for direct sync. A vault kept in a folder synced by another program (Syncthing,
OneDrive Desktop, Google Drive Desktop and so on) uses no Client ID.

Before you start:

* **Use the same Client ID on all your devices.** On Google Drive the app only sees files created
  with the same Client ID; with a different one, the second device cannot find the vault. To change
  account or Client ID later, see [Changing account or Client ID](#changing-account-or-client-id).
* The consoles change names and places often. If a screen does not match the text, search for the
  item's name.
* Both registrations described here were used to connect real personal accounts in December 2026.
  The Google one was followed end to end, with the vault syncing on a Windows computer and on an
  Android phone.

## Google Drive

1. Open <https://console.cloud.google.com> and create a project **for A Note only** (any name). Do
   not reuse another app's project: Google's sign-in page would show that app's name, and publishing
   (step 4) would apply to both.
2. Under **APIs & Services → Library**, find **Google Drive API** and click **Enable**.
3. Under **APIs & Services → OAuth consent screen** (shown as **Google Auth Platform** on newer
   accounts, with a **Get started** button):
   * fill in the app name and the support e-mail;
   * audience **External**. **Internal** only exists for Google Workspace accounts of an
     organization; on a personal Gmail account it is disabled;
   * fill in the contact e-mail and accept the Google API Services user data policy;
   * **do not upload a logo**: with a logo, publishing requires Google's brand verification (your own
     domain, home page and privacy policy).
4. Under **Audience**, click **Publish app**, so that the status goes from **Testing** to **In
   production**. Without this, sync stops every 7 days (see below). If the button is disabled with a
   note to finish the setup on the Branding page, even with the required fields filled in, try again
   later: in December 2026 this happened right after the setup, and the button became available some
   time later, without it being clear what enabled it.
5. Under **Clients → Create client** (on older consoles, **Credentials → Create credentials → OAuth
   client ID**), choose the type **Desktop app**. It also serves the phone: A Note signs in through
   the browser on both.
6. Copy the **Client ID** (it ends in `.apps.googleusercontent.com`) and the **Client secret** from
   the window shown right after creating it: the secret is not shown in full again.
7. In A Note, open **Settings → Accounts & devices**. While Google Drive has no Client ID, its
   card shows the form: paste both values and click **Save Client ID** (later, to change them, use
   **Advanced: Client IDs** at the end of the tab). Then click **Connect Google Drive**. The
   browser opens Google's sign-in page.

Good to know:

* **Why publish (step 4).** While the project is in **Testing**, Google makes the authorization expire
  7 days after sign-in. Sync then fails until you disconnect and connect again. Your notes stay on
  the device, and whatever changed in the meantime is uploaded once you reconnect.
* **If you had already connected before publishing,** disconnect and connect again on each device:
  the old authorization was issued with the 7-day limit.
* **Publishing does not expose your files.** The app does not go to any store, and nobody gains access
  to your Drive. It only becomes possible for other accounts to sign in with your Client ID, each to
  its own Drive. A Note only asks for the `drive.file` permission, which gives access only to files
  the app itself created.
* **If you would rather stay in Testing,** add your e-mail address under **Audience → Test users**;
  without it, Google refuses the sign-in. You will have to reconnect every 7 days.
* **"Google hasn't verified this app" screen.** Expected for a personal Client ID: click
  **Advanced** and continue.
* **The client secret** of a desktop app is not treated by Google as a real secret, but do not
  publish it. A Note keeps it in the configuration file of your user profile.
* The app creates an **A Note** folder in your Drive and only works inside it.

## OneDrive

To register an application, Microsoft asks for an account with access to Microsoft Entra (a free
Azure account is enough).

1. Open <https://portal.azure.com> and go to **Microsoft Entra ID → App registrations → New
   registration**.
2. Give it any name. Under **Supported account types**, choose **Accounts in any organizational
   directory and personal Microsoft accounts**.
3. Leave the redirect URI empty and click **Register**.
4. In the new registration, open **Manifest**, find `publicClient` and add the app's return address
   to its `redirectUris` list (`web` and `spa` have a list with the same name; leave those alone):

   ```json
   "publicClient": {
     "redirectUris": ["http://127.0.0.1/callback"]
   },
   ```

   Save. The portal's redirect URI text box does not accept `http` addresses with `127.0.0.1`,
   which is why this goes through the manifest.
5. On the **Overview** page, copy the **Application (client) ID**.
6. In A Note, open **Settings → Accounts & devices**. While OneDrive has no Client ID, its card
   shows the form: paste the value and click **Save Client ID** (later, to change it, use
   **Advanced: Client IDs** at the end of the tab). Then click **Connect OneDrive**.

Good to know:

* A Note uses the address `http://127.0.0.1:<port>/callback`, with a different port on each
  connection. According to Microsoft's documentation the port is left out of the comparison, but
  the path (`/callback`) has to equal the registered one.
* If Microsoft answers with a redirect URI error (code `AADSTS50011`), the registered address did
  not match what the app sent: check step 4.
* The app uses no client secret with OneDrive.
* The app creates an **A Note** folder in your OneDrive and syncs inside it. The permission it asks
  for (`Files.ReadWrite`) reaches all your files; the app reads nothing outside its own folder.

## Choosing where each vault is kept

Connecting an account does not move any vault. Open the vault and, under **Settings → Sync**, click
**Also keep it in a cloud**, choose the cloud and the folder, and click **Sync now**.

On another device, to bring a vault that is already in the cloud, use **Add vault → Bring from the
cloud** (the **+** button of the vault list), or **See vaults** in the account's card under
**Settings → Accounts & devices**.

Each vault uses one cloud at a time. With **Switch cloud**, the old copy stops where it is, without
being deleted, and your other devices keep using the old place until you make the same switch on each.

## Changing account or Client ID

When you connect another account, or change the Client ID, the connected account cannot see the
folder the vault used: on Google Drive, a Client ID from another project is another application and
only sees the folders it created itself. The notes stay on the devices and nothing is lost. A Note
notices this by itself and offers one button:

1. **On the first device**, save the new Client ID (if that is the change) and connect the account
   under **Settings → Accounts & devices**. The account's card says the vault "is not in this
   account yet". Tap **Send to this account**: the app creates a folder named after the vault and
   sends the notes.
2. **On the other devices**, do the same. Now the notice says the vault "is already in this
   account", sent by another device. Tap **Sync with it**: the vault starts using that folder and the
   notes are merged, without any being deleted.
3. If you like, delete the old folder on the provider's website. A Note cannot delete it, since the
   connected account cannot see it. On Google Drive, with a new Client ID, it sits inside another
   **A Note** folder, since Drive accepts two with the same name.

The same notice shows in the vault's red **Sync** card, for those who get there first. A locked vault
gets its folder, but its notes only sync once it is unlocked.

## Disconnecting and revoking

In A Note, disconnecting the account deletes the authorization stored on the device. To revoke it
on the provider's side:

* Google: <https://myaccount.google.com/permissions>
* Microsoft: <https://account.microsoft.com/privacy/app-access>
