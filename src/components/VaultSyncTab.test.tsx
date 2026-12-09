// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { splitError } from "../cloud";
import type { CloudFolderInfo, CloudProvider, CloudSyncConfig, VaultSummary } from "../types";
import { VaultSyncTab } from "./VaultSyncTab";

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

const render = async (vault: VaultSummary, connected: CloudProvider[] = ["googleDrive", "oneDrive"]) => {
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
      <VaultSyncTab
        vault={vault}
        vaults={[vault]}
        onVaultsChanged={() => {}}
        onOpenAccounts={() => {}}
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
  vi.spyOn(api, "cloudVaultsToReattach").mockResolvedValue([]);
  vi.spyOn(api, "lanGetStatus").mockRejectedValue("outside the app");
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

  it("closes the question when the new folder is refused, and keeps the folders to pick another", async () => {
    const refusal =
      "Esta pasta da nuvem guarda outro cofre. Nada foi alterado. Escolha outra pasta ou crie uma nova.";
    vi.spyOn(api, "cloudLinkVault").mockRejectedValue(refusal);
    await render(vaultWith(linkTo(GOOGLE_FOLDER)));
    await click("Trocar de nuvem");
    await click("OneDrive", picker());
    await answer("oneDrive", [ONEDRIVE_FOLDER]);

    await click("Usar esta pasta");
    await click("Passar para o OneDrive");
    expect(api.cloudLinkVault).toHaveBeenCalledOnce();
    expect(dialog()).toBeNull();
    expect(el.textContent).toContain("Esta pasta da nuvem guarda outro cofre.");
    expect(picker().textContent).toContain("Usar esta pasta");
  });

  it("asks before creating a folder for a vault already in a cloud, and cancelling creates nothing", async () => {
    const created: CloudFolderInfo = { provider: "oneDrive", id: "NEW!id", name: "Teste", hasVaultFile: false };
    vi.spyOn(api, "cloudCreateFolder").mockResolvedValue(created);
    await render(vaultWith(linkTo(GOOGLE_FOLDER)));
    await click("Trocar de nuvem");
    await click("OneDrive", picker());
    await answer("oneDrive", []);

    await click("Criar e usar");
    expect(dialog()!.textContent).toContain("Este cofre está no Google Drive. Passar para o OneDrive?");
    await click("Cancelar", dialog()!);
    expect(dialog()).toBeNull();
    expect(api.cloudCreateFolder).not.toHaveBeenCalled();
    expect(api.cloudLinkVault).not.toHaveBeenCalled();

    await click("Criar e usar");
    await click("Passar para o OneDrive", dialog()!);
    expect(api.cloudCreateFolder).toHaveBeenCalledExactlyOnceWith("oneDrive", "Teste");
    expect(dialog()).toBeNull();
    expect(api.cloudLinkVault).toHaveBeenCalledExactlyOnceWith({
      vaultId: "v1",
      provider: "oneDrive",
      folderId: "NEW!id",
      replace: true,
    });
  });

  it("names the new folder when it would replace the one in the same cloud", async () => {
    vi.spyOn(api, "cloudCreateFolder").mockResolvedValue({ ...GOOGLE_FOLDER, id: "new-google" });
    await render(vaultWith(linkTo(GOOGLE_FOLDER)));
    await click("Trocar de nuvem");
    await answer("googleDrive", [GOOGLE_FOLDER]);
    await click("Criar e usar");
    expect(dialog()!.textContent).toContain("Trocar a pasta deste cofre no Google Drive?");
    expect(button('Criar e usar a pasta "Teste"', dialog()!)).toBeTruthy();
    expect(api.cloudCreateFolder).not.toHaveBeenCalled();
  });

  it("creates the folder right away for a vault that is in no cloud yet", async () => {
    vi.spyOn(api, "cloudCreateFolder").mockResolvedValue({ ...GOOGLE_FOLDER, id: "new-google" });
    await render(vaultWith(null));
    await click("Guardar também numa nuvem");
    await answer("googleDrive", []);
    await click("Criar e usar");
    expect(dialog()).toBeNull();
    expect(api.cloudCreateFolder).toHaveBeenCalledExactlyOnceWith("googleDrive", "Teste");
    expect(api.cloudLinkVault).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ folderId: "new-google", replace: false })
    );
  });

  it("shows why the folders could not be listed instead of saying there are none", async () => {
    await render(vaultWith(null));
    await click("Guardar também numa nuvem");
    await act(async () => pending[0].fail("Não foi possível falar com o Google Drive.\ndns error"));
    expect(picker().textContent).toContain("Não foi possível falar com o Google Drive.");
    expect(picker().textContent).not.toContain("Ainda não há nenhuma pasta");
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

  it("a vault whose folder the account lost gets one button instead of the error", async () => {
    const check = vi.spyOn(api, "cloudVaultsToReattach").mockResolvedValue([
      { vaultId: "v1", vaultName: "Teste", folder: { ...GOOGLE_FOLDER, id: "g-new", name: "A-Note", vaultId: "v1" } },
    ]);
    const relink = vi.mocked(api.cloudLinkVault);
    vi.spyOn(api, "cloudSyncVault").mockResolvedValue({} as never);
    await render(
      vaultWith(
        linkTo(GOOGLE_FOLDER, {
          lastSyncFailed: true,
          lastSyncStatus: "A pasta deste cofre não foi encontrada no Google Drive.",
          lastSyncedAt: "2026-12-04T12:44:13Z",
        })
      )
    );
    expect(check).toHaveBeenCalledExactlyOnceWith("googleDrive", "v1");
    expect(panel().textContent).not.toContain("A última sincronização falhou.");
    expect(panel().textContent).toContain('"Teste" já está nesta conta do Google Drive, na pasta "A-Note"');
    await click("Sincronizar com ele", panel());
    expect(relink).toHaveBeenCalledExactlyOnceWith({
      vaultId: "v1",
      provider: "googleDrive",
      folderId: "g-new",
      replace: true,
    });
  });

  it("does not look for a lost folder when the last sync worked", async () => {
    const check = vi.mocked(api.cloudVaultsToReattach);
    await render(vaultWith(linkTo(GOOGLE_FOLDER, { lastSyncedAt: "2026-12-04T12:44:13Z" })));
    expect(check).not.toHaveBeenCalled();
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

describe("copies of the vault the app refused", () => {
  const refused = (refusedCopies: string[]) => ({ ...vaultWith(null), refusedCopies });

  it("says nothing when there is none", async () => {
    await render(refused([]));
    expect(el.querySelector('[role="alert"]')).toBeNull();
  });

  it("names the refused file and shows it in its folder", async () => {
    const reveal = vi.spyOn(api, "revealRefusedCopy").mockResolvedValue();
    await render(refused(["vault.snote.rejected-1a2b3c4d"]));

    const notice = el.querySelector('[role="alert"]')!;
    expect(notice.textContent).toContain("Um arquivo deste cofre foi recusado");
    expect(notice.textContent).toContain("vault.snote.rejected-1a2b3c4d");
    await click("Mostrar na pasta", notice);
    expect(reveal).toHaveBeenCalledExactlyOnceWith("v1", "vault.snote.rejected-1a2b3c4d");
  });

  it("counts several files, conflict copies included", async () => {
    await render(refused(["vault (1).snote", "vault.snote.rejected-1a2b3c4d"]));
    const notice = el.querySelector('[role="alert"]')!;
    expect(notice.textContent).toContain("2 arquivos deste cofre foram recusados");
    expect(notice.textContent).toContain("vault (1).snote");
  });

  it("says that a file the vault's key did not open was kept, not written over", async () => {
    await render(refused(["vault.snote.unreadable-9f8e7d6c"]));
    const notice = el.querySelector('[role="alert"]')!;
    expect(notice.textContent).toContain("Um arquivo deste cofre foi recusado");
    expect(notice.textContent).toContain("não abriu com a chave deste cofre");
    expect(notice.textContent).toContain("Em vez de gravar por cima");
    expect(notice.textContent).not.toContain("sem criptografia");
  });

  it("tells both kinds apart when they are there together", async () => {
    await render(refused(["vault.snote.rejected-1a2b3c4d", "vault.snote.unreadable-9f8e7d6c"]));
    const notice = el.querySelector('[role="alert"]')!;
    expect(notice.textContent).toContain("2 arquivos deste cofre foram recusados");
    expect(notice.textContent).toContain("Ele estava sem criptografia");
    expect(notice.textContent).toContain("não abriu com a chave deste cofre");
  });

  it("shows why it could not open the folder", async () => {
    vi.spyOn(api, "revealRefusedCopy").mockRejectedValue("Este arquivo não está mais na pasta do cofre.");
    await render(refused(["vault (1).snote"]));
    await click("Mostrar na pasta");
    expect(el.textContent).toContain("Este arquivo não está mais na pasta do cofre.");
  });
});

describe("the cloud of a vault that was replaced by a new one", () => {
  const labels = () => [...el.querySelectorAll("button")].map((b) => b.textContent?.trim());

  it("is not offered a cloud: that belongs to the new vault", async () => {
    await render({ ...vaultWith(null), retired: true });

    expect(labels()).not.toContain("Guardar também numa nuvem");
    expect(el.textContent).toContain("ligue a sincronização no cofre novo");
  });

  it("keeps syncing where it already was, so the other devices learn of it, but does not move", async () => {
    await render({ ...vaultWith(linkTo(GOOGLE_FOLDER)), retired: true });

    expect(labels()).toContain("Sincronizar agora");
    expect(labels()).toContain("Parar de sincronizar");
    expect(labels()).not.toContain("Trocar de nuvem");
    expect(el.textContent).toContain("ligue a sincronização no cofre novo");
  });
});

describe("bringing in the notes of a copy the app refused", () => {
  const COPY = "vault (1).snote";
  const refused = (refusedCopies: string[], extra: Partial<VaultSummary> = {}) => ({
    ...vaultWith(null),
    refusedCopies,
    ...extra,
  });
  const notes = (extra: object = {}) => ({
    fileName: COPY,
    newNotes: ["Nova em B"],
    changedNotes: ["Comum"],
    alreadyThere: 3,
    attachmentsLeftOut: 1,
    ...extra,
  });

  it("shows what the copy would bring, and brings it only after the user says so", async () => {
    const preview = vi.spyOn(api, "previewRefusedCopy").mockResolvedValue(notes());
    const bringIn = vi.spyOn(api, "importRefusedCopy").mockResolvedValue(notes({ copyDeleted: true }));
    await render(refused([COPY]));

    await click("Ver as notas desta cópia");
    expect(preview).toHaveBeenCalledExactlyOnceWith("v1", COPY);
    const box = dialog()!;
    expect(box.textContent).toContain("Notas que o cofre não tem (1)");
    expect(box.textContent).toContain("Nova em B");
    expect(box.textContent).toContain('entram como cópias "(Conflito)"');
    expect(box.textContent).toContain("Comum");
    expect(box.textContent).toContain("3 nota(s) o cofre já tem");
    expect(box.textContent).toContain("1 anexo(s) dessas notas ficam de fora");
    expect(box.textContent).toContain("Nenhuma nota do cofre é substituída ou apagada");
    expect(bringIn).not.toHaveBeenCalled();

    await click("Trazer as notas e apagar a cópia", box);
    expect(bringIn).toHaveBeenCalledExactlyOnceWith("v1", COPY);
    expect(dialog()).toBeNull();
    expect(el.textContent).toContain("2 notas foram trazidas para o cofre. A cópia foi apagada.");
  });

  it("brings nothing when the user gives up", async () => {
    vi.spyOn(api, "previewRefusedCopy").mockResolvedValue(notes());
    const bringIn = vi.spyOn(api, "importRefusedCopy");
    await render(refused([COPY]));
    await click("Ver as notas desta cópia");
    await click("Cancelar", dialog()!);
    expect(dialog()).toBeNull();
    expect(bringIn).not.toHaveBeenCalled();
  });

  it("only offers to delete a copy that has nothing the vault lacks", async () => {
    vi.spyOn(api, "previewRefusedCopy").mockResolvedValue(notes({ newNotes: [], changedNotes: [], attachmentsLeftOut: 0 }));
    const bringIn = vi
      .spyOn(api, "importRefusedCopy")
      .mockResolvedValue(notes({ newNotes: [], changedNotes: [], copyDeleted: true }));
    await render(refused([COPY]));
    await click("Ver as notas desta cópia");
    expect(dialog()!.textContent).toContain("não tem nada que o cofre já não tenha");
    await click("Apagar a cópia", dialog()!);
    expect(bringIn).toHaveBeenCalledOnce();
    expect(el.textContent).toContain("Nenhuma nota precisou ser trazida. A cópia foi apagada.");
  });

  it("says so when the copy could not be deleted", async () => {
    vi.spyOn(api, "previewRefusedCopy").mockResolvedValue(notes({ changedNotes: [] }));
    vi.spyOn(api, "importRefusedCopy").mockResolvedValue(notes({ changedNotes: [], copyDeleted: false }));
    await render(refused([COPY]));
    await click("Ver as notas desta cópia");
    await click("Trazer as notas e apagar a cópia", dialog()!);
    expect(el.textContent).toContain("1 nota foi trazida para o cofre.");
    expect(el.textContent).toContain(`apague o arquivo ${COPY} à mão`);
  });

  it("shows why the copy could not be read", async () => {
    vi.spyOn(api, "previewRefusedCopy").mockRejectedValue("Este arquivo é a cópia de outro cofre.");
    await render(refused([COPY]));
    await click("Ver as notas desta cópia");
    expect(dialog()).toBeNull();
    expect(el.textContent).toContain("Este arquivo é a cópia de outro cofre.");
  });

  it("is not offered for a file the vault's key did not open", async () => {
    await render(refused(["vault.snote.unreadable-9f8e7d6c", COPY]));
    const offers = [...el.querySelectorAll("button")].filter((b) => b.textContent?.includes("Ver as notas desta cópia"));
    expect(offers).toHaveLength(1);
    expect(offers[0].getAttribute("aria-label")).toContain(COPY);
  });

  it("is not offered in a vault that takes no changes", async () => {
    await render(refused([COPY], { retired: true }));
    expect(el.textContent).not.toContain("Ver as notas desta cópia");
  });
});
