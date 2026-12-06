// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { splitError } from "../cloud";
import {
  DEFAULT_SETTINGS,
  type CloudFolderInfo,
  type CloudProvider,
  type CloudSyncConfig,
  type VaultSummary,
} from "../types";
import { CloudBackupTab } from "./CloudBackupTab";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const GOOGLE_FOLDER: CloudFolderInfo = {
  provider: "googleDrive",
  id: "google-id",
  name: "Teste",
  hasVaultFile: true,
};
const ONEDRIVE_FOLDER: CloudFolderInfo = {
  provider: "oneDrive",
  id: "ONEDRIVE!id",
  name: "Teste",
  hasVaultFile: false,
};

const linkTo = (folder: CloudFolderInfo, extra: Partial<CloudSyncConfig> = {}): CloudSyncConfig => ({
  provider: folder.provider,
  remoteFolderId: folder.id,
  remoteFolderName: folder.name,
  autoSync: true,
  syncIntervalSeconds: 300,
  syncOnSave: true,
  lastSyncedAt: null,
  lastSyncStatus: null,
  remoteVaultFileId: null,
  ...extra,
});

const vaultWith = (cloudSync: CloudSyncConfig | null): VaultSummary =>
  ({ id: "v1", name: "Teste", encrypted: true, unlocked: true, cloudSync }) as VaultSummary;

/** Folder requests still without an answer, so that each test decides the order they arrive in. */
let pending: { provider: CloudProvider; answer: (f: CloudFolderInfo[]) => void; fail: (e: string) => void }[];
let root: Root;
let el: HTMLDivElement;

const render = async (vault: VaultSummary | null, connected: CloudProvider[] = ["googleDrive", "oneDrive"]) => {
  vi.spyOn(api, "cloudGetAccountStatuses").mockResolvedValue(
    (["googleDrive", "oneDrive"] as const).map((provider) => ({
      provider,
      connected: connected.includes(provider),
      accountEmail: null,
      accountName: null,
      hasClientId: true,
    }))
  );
  await act(async () =>
    root.render(
      <CloudBackupTab
        draft={DEFAULT_SETTINGS}
        setDraft={() => {}}
        activeVault={vault}
        vaults={vault ? [vault] : []}
        onSaveSettings={async (settings) => ({ settings }) as never}
        onVaultsChanged={() => {}}
        onOpenImportBackupModal={() => {}}
      />
    )
  );
};

const button = (label: string | RegExp, within: ParentNode = el) => {
  const found = [...within.querySelectorAll("button")].find((b) =>
    typeof label === "string" ? b.textContent?.trim() === label : label.test(b.textContent ?? "")
  );
  if (!found) throw new Error(`no button ${label} in: ${el.textContent}`);
  return found;
};
const click = (label: string | RegExp, within?: ParentNode) =>
  act(async () => button(label, within).click());
const picker = () => el.querySelector('[role="radiogroup"]')!.parentElement!;
const dialog = () => el.querySelector('[role="alertdialog"]');
const answer = (provider: CloudProvider, folders: CloudFolderInfo[]) =>
  act(async () => pending.find((p) => p.provider === provider)!.answer(folders));

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  pending = [];
  vi.spyOn(api, "cloudListFolders").mockImplementation(
    (provider) =>
      new Promise((resolve, reject) => pending.push({ provider, answer: resolve, fail: reject }))
  );
  vi.spyOn(api, "cloudLinkVault").mockResolvedValue(vaultWith(null));
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("choosing the cloud of a vault", () => {
  it("ignores a late list from the provider that is no longer selected", async () => {
    await render(vaultWith(null));
    await click("Guardar também numa nuvem");
    await click("OneDrive", picker());
    await click("Google Drive", picker());

    await act(async () => pending[2].answer([GOOGLE_FOLDER]));
    await answer("oneDrive", [{ ...ONEDRIVE_FOLDER, name: "Do OneDrive" }]);
    await act(async () => pending[0].answer([{ ...GOOGLE_FOLDER, name: "Lista velha" }]));

    expect(picker().textContent).not.toContain("Do OneDrive");
    expect(picker().textContent).not.toContain("Lista velha");
    await click("Usar esta pasta");
    expect(api.cloudLinkVault).toHaveBeenCalledExactlyOnceWith({
      vaultId: "v1",
      provider: "googleDrive",
      folderId: "google-id",
      replace: false,
    });
  });

  it("never shows one provider's folders while the other one is loading", async () => {
    await render(vaultWith(null));
    await click("Guardar também numa nuvem");
    await answer("googleDrive", [GOOGLE_FOLDER]);
    await click("OneDrive", picker());
    expect(picker().textContent).toContain("Carregando pastas");
    expect(picker().textContent).not.toContain("Usar esta pasta");
  });

  it("links with the provider the folder came from, whatever is selected on screen", async () => {
    await render(vaultWith(null));
    await click("Guardar também numa nuvem");
    await answer("googleDrive", [ONEDRIVE_FOLDER]);
    await click("Usar esta pasta");
    expect(api.cloudLinkVault).toHaveBeenCalledWith(
      expect.objectContaining({ provider: "oneDrive", folderId: "ONEDRIVE!id" })
    );
  });

  it("opens on the provider the vault uses and marks its folder", async () => {
    await render(vaultWith(linkTo(ONEDRIVE_FOLDER)));
    await click("Trocar de nuvem");
    expect(pending.map((p) => p.provider)).toEqual(["oneDrive"]);
    await answer("oneDrive", [ONEDRIVE_FOLDER]);
    expect(picker().textContent).toContain("Pasta atual");
  });

  it("asks before leaving the current cloud, and cancelling changes nothing", async () => {
    await render(vaultWith(linkTo(GOOGLE_FOLDER)));
    await click("Trocar de nuvem");
    await click("OneDrive", picker());
    await answer("oneDrive", [ONEDRIVE_FOLDER]);

    await click("Usar esta pasta");
    expect(api.cloudLinkVault).not.toHaveBeenCalled();
    expect(dialog()!.textContent).toContain("Este cofre está no Google Drive. Passar para o OneDrive?");
    expect(dialog()!.textContent).toContain("fica parada");
    expect(dialog()!.textContent).toContain("outros aparelhos");
    await click("Cancelar");
    expect(dialog()).toBeNull();
    expect(api.cloudLinkVault).not.toHaveBeenCalled();

    await click("Usar esta pasta");
    await click("Passar para o OneDrive");
    expect(api.cloudLinkVault).toHaveBeenCalledExactlyOnceWith({
      vaultId: "v1",
      provider: "oneDrive",
      folderId: "ONEDRIVE!id",
      replace: true,
    });
  });

  it("shows why the folders could not be listed instead of saying there are none", async () => {
    await render(vaultWith(null));
    await click("Guardar também numa nuvem");
    await act(async () => pending[0].fail("Não foi possível falar com o Google Drive.\ndns error"));
    expect(picker().textContent).toContain("Não foi possível falar com o Google Drive.");
    expect(picker().textContent).not.toContain("Ainda não há nenhuma pasta");
  });

  it("imports with the provider the folder came from", async () => {
    const importVault = vi
      .spyOn(api, "cloudImportVault")
      .mockResolvedValue({ ...vaultWith(null), id: "v2" });
    await render(null);
    await click(/^Trazer para este aparelho/);
    await answer("googleDrive", [GOOGLE_FOLDER, { ...GOOGLE_FOLDER, id: "vazia", hasVaultFile: false }]);
    expect(picker().querySelectorAll("li")).toHaveLength(1);
    await click("Trazer este cofre");
    expect(importVault).toHaveBeenCalledWith({
      provider: "googleDrive",
      folderId: "google-id",
      folderName: "Teste",
    });
  });
});

describe("state of the vault's cloud", () => {
  const panel = () => el.querySelector("[data-sync-state]")!;

  it("a failed sync is not shown as a success, and its JSON stays collapsed", async () => {
    const status = 'A pasta deste cofre não foi encontrada no Google Drive.\nHTTP 404: {"error":{}}';
    await render(
      vaultWith(
        linkTo(GOOGLE_FOLDER, {
          lastSyncFailed: true,
          lastSyncStatus: status,
          lastSyncedAt: "2026-12-04T12:44:13Z",
        })
      )
    );
    expect(panel().getAttribute("data-sync-state")).toBe("failed");
    expect(panel().textContent).toContain("A última sincronização falhou.");
    expect(panel().textContent).toContain("Última vez que deu certo");
    const details = [...panel().querySelectorAll("details")].find((d) => d.textContent!.includes("404"))!;
    expect(details.open).toBe(false);
  });

  it("tells a vault that synced from one that never did", async () => {
    await render(vaultWith(linkTo(GOOGLE_FOLDER)));
    expect(panel().getAttribute("data-sync-state")).toBe("never");
    await render(vaultWith(linkTo(GOOGLE_FOLDER, { lastSyncedAt: "2026-12-04T12:44:13Z" })));
    expect(panel().getAttribute("data-sync-state")).toBe("ok");
  });

  it("says when changes are only on this device", async () => {
    const unsent = () => el.querySelector("[data-unsent-changes]");
    await render(vaultWith(linkTo(GOOGLE_FOLDER, { lastSyncedAt: "2026-12-04T12:44:13Z" })));
    expect(unsent()).toBeNull();
    await render(
      vaultWith(
        linkTo(GOOGLE_FOLDER, { lastSyncedAt: "2026-12-04T12:44:13Z", hasUnsentChanges: true })
      )
    );
    expect(unsent()!.textContent).toContain("ainda não enviadas ao Google Drive");
  });

  it("says when the account of the vault is disconnected", async () => {
    await render(vaultWith(linkTo(GOOGLE_FOLDER, { lastSyncedAt: "2026-12-04T12:44:13Z" })), ["oneDrive"]);
    expect(panel().getAttribute("data-sync-state")).toBe("failed");
    expect(panel().textContent).toContain("desconectada");
  });

  it("warns which vaults stop syncing before disconnecting an account", async () => {
    const disconnect = vi.spyOn(api, "cloudDisconnectAccount").mockResolvedValue(true);
    await render(vaultWith(linkTo(GOOGLE_FOLDER)));
    await click("Desconectar"); // the Google Drive card comes first
    expect(disconnect).not.toHaveBeenCalled();
    expect(dialog()!.textContent).toContain("Teste");
    await click("Desconectar", dialog()!);
    expect(disconnect).toHaveBeenCalledExactlyOnceWith("googleDrive");
  });
});

describe("splitError", () => {
  it("separates what the user reads from the technical detail", () => {
    expect(splitError("Sem espaço.\nHTTP 507: {\n}")).toEqual({
      message: "Sem espaço.",
      detail: "HTTP 507: {\n}",
    });
    expect(splitError(new Error("x")).detail).toBeNull();
  });
});
