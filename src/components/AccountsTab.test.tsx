// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import {
  DEFAULT_SETTINGS,
  type AppSettings,
  type CloudFolderInfo,
  type CloudProvider,
  type VaultSummary,
} from "../types";
import { AccountsTab } from "./AccountsTab";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const HERE: CloudFolderInfo = { provider: "googleDrive", id: "g-here", name: "Pessoal", hasVaultFile: true };
const AWAY: CloudFolderInfo = { provider: "googleDrive", id: "g-away", name: "Trabalho", hasVaultFile: true };
const EMPTY: CloudFolderInfo = { provider: "googleDrive", id: "g-empty", name: "Vazia", hasVaultFile: false };

const linkedVault = {
  id: "v1",
  name: "Pessoal",
  encrypted: true,
  unlocked: true,
  cloudSync: { provider: "googleDrive", remoteFolderId: "g-here", remoteFolderName: "Pessoal" },
} as VaultSummary;

let root: Root;
let el: HTMLDivElement;
let saved: ReturnType<typeof vi.fn>;
let changed: ReturnType<typeof vi.fn>;

const accountsWith = (connected: CloudProvider[], withClientId: CloudProvider[] = ["googleDrive", "oneDrive"]) =>
  (["googleDrive", "oneDrive"] as const).map((provider) => ({
    provider,
    connected: connected.includes(provider),
    accountEmail: null,
    accountName: null,
    hasClientId: withClientId.includes(provider),
  }));

const render = async (draft: AppSettings = DEFAULT_SETTINGS, vaults: VaultSummary[] = [linkedVault]) => {
  let current = draft;
  const Harness = () => (
    <AccountsTab
      savedSettings={DEFAULT_SETTINGS}
      draft={current}
      setDraft={(next) => {
        current = typeof next === "function" ? next(current) : next;
        void act(async () => root.render(<Harness />));
      }}
      activeVault={vaults[0] ?? null}
      vaults={vaults}
      onSaveSettings={saved as never}
      onVaultsChanged={changed as never}
    />
  );
  await act(async () => root.render(<Harness />));
};

const button = (label: string | RegExp, within: ParentNode = el) => {
  const found = [...within.querySelectorAll("button")].find((b) =>
    typeof label === "string" ? b.textContent?.trim() === label : label.test(b.textContent ?? "")
  );
  if (!found) throw new Error(`no button ${label} in: ${el.textContent}`);
  return found;
};
const click = (label: string | RegExp, within?: ParentNode) => act(async () => button(label, within).click());
const card = (provider: CloudProvider) => el.querySelector(`[data-account="${provider}"]`)!;
const dialog = () => el.querySelector('[role="alertdialog"]');

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(api, "lanGetStatus").mockRejectedValue("outside the app");
  vi.spyOn(api, "cloudListFolders").mockResolvedValue([HERE, AWAY, EMPTY]);
  saved = vi.fn(async (settings: AppSettings) => ({ settings, shortcutStatuses: [] }));
  changed = vi.fn();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("cloud accounts", () => {
  it("lists the vaults of an account, marks the ones already here and brings the others", async () => {
    vi.spyOn(api, "cloudGetAccountStatuses").mockResolvedValue(accountsWith(["googleDrive"]));
    const bring = vi
      .spyOn(api, "cloudImportVault")
      .mockResolvedValue({ ...linkedVault, id: "v2", name: "Trabalho" });
    await render();
    expect(api.cloudListFolders).not.toHaveBeenCalled();

    await click("Ver cofres", card("googleDrive"));
    const list = card("googleDrive").querySelector("[data-cloud-vaults]")!;
    expect(list.querySelectorAll("li")).toHaveLength(2);
    expect(list.textContent).toContain('Já está aqui: "Pessoal"');

    await click("Trazer para este aparelho", list);
    expect(bring).toHaveBeenCalledExactlyOnceWith({
      provider: "googleDrive",
      folderId: "g-away",
      folderName: "Trabalho",
    });
    expect(changed).toHaveBeenCalledWith("v2");
  });

  it("knows its own vault in a folder it does not sync with, and does not offer to bring it", async () => {
    // A new Client ID cannot see the folder the vault syncs with: another device put the same
    // vault in a new folder, and only the vault's id says it is this one
    vi.spyOn(api, "cloudGetAccountStatuses").mockResolvedValue(accountsWith(["googleDrive"]));
    const moved: CloudFolderInfo = { ...AWAY, id: "g-new", name: "A-Note", vaultId: "v1" };
    vi.spyOn(api, "cloudListFolders").mockResolvedValue([moved, EMPTY]);
    const bring = vi.spyOn(api, "cloudImportVault");
    await render();

    await click("Ver cofres", card("googleDrive"));
    const list = card("googleDrive").querySelector("[data-cloud-vaults]")!;
    expect(list.textContent).toContain('Já está aqui: "Pessoal", guardado em outra pasta');
    expect(list.textContent).toContain("Trocar de nuvem");
    expect(() => button("Trazer para este aparelho", list)).toThrow();
    expect(bring).not.toHaveBeenCalled();
  });

  it("after connecting, does not count as missing a vault that is here under another folder", async () => {
    const statuses = vi
      .spyOn(api, "cloudGetAccountStatuses")
      .mockResolvedValue(accountsWith([]));
    vi.spyOn(api, "cloudConnectAccount").mockImplementation(async (provider) => {
      statuses.mockResolvedValue(accountsWith([provider]));
      return accountsWith([provider])[0];
    });
    vi.spyOn(api, "cloudListFolders").mockResolvedValue([
      { ...AWAY, id: "g-new", name: "A-Note", vaultId: "v1" },
    ]);
    await render();
    await click("Conectar Google Drive");
    expect(el.querySelector('[role="status"]')!.textContent).not.toContain("Encontramos");
  });

  it("after connecting, says which vaults of the account are not on this device", async () => {
    const statuses = vi
      .spyOn(api, "cloudGetAccountStatuses")
      .mockResolvedValue(accountsWith([]));
    vi.spyOn(api, "cloudConnectAccount").mockImplementation(async (provider) => {
      statuses.mockResolvedValue(accountsWith([provider]));
      return accountsWith([provider])[0];
    });
    await render();
    await click("Conectar Google Drive");
    expect(el.querySelector('[role="status"]')!.textContent).toContain(
      "Encontramos 1 cofre(s) no Google Drive que não estão neste aparelho"
    );
    expect(card("googleDrive").querySelector("[data-cloud-vaults]")).not.toBeNull();
  });

  it("opens the Client ID form in the card and saves only the Client IDs", async () => {
    vi.spyOn(api, "cloudGetAccountStatuses").mockResolvedValue(accountsWith([], ["googleDrive"]));
    const connect = vi.spyOn(api, "cloudConnectAccount");
    // A change on another tab, not saved yet, must not be saved with the Client ID
    await render({ ...DEFAULT_SETTINGS, fontSize: 99 });
    const onedrive = card("oneDrive");
    expect(onedrive.textContent).toContain("Antes de conectar, falta o Client ID");

    const field = onedrive.querySelector('input[placeholder^="OneDrive"]') as HTMLInputElement;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, "id-123");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Salvar Client ID", card("oneDrive"));
    expect(connect).not.toHaveBeenCalled();
    const sent = saved.mock.calls[0][0] as AppSettings;
    expect(sent.oauth.onedriveClientId).toBe("id-123");
    expect(sent.fontSize).toBe(DEFAULT_SETTINGS.fontSize);
  });

  it("warns which vaults stop syncing before disconnecting an account", async () => {
    vi.spyOn(api, "cloudGetAccountStatuses").mockResolvedValue(accountsWith(["googleDrive"]));
    const disconnect = vi.spyOn(api, "cloudDisconnectAccount").mockResolvedValue(true);
    await render();
    await click("Desconectar", card("googleDrive"));
    expect(disconnect).not.toHaveBeenCalled();
    expect(dialog()!.textContent).toContain("Pessoal");
    await click("Desconectar", dialog()!);
    expect(disconnect).toHaveBeenCalledExactlyOnceWith("googleDrive");
  });
});
