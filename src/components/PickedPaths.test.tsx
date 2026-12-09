// @vitest-environment jsdom
// The page never names a file or a folder: it asks the Rust side to open the dialog
// (`api.pickPath`) and hands back the token it got.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import type { BackupManifest, Picked, VaultSummary } from "../types";
import { ProtectionTab } from "./ProtectionTab";
import { VaultBackupTab } from "./VaultBackupTab";
import { CreateVaultModal, ImportBackupModal, OpenExistingVaultModal } from "./VaultModals";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const VAULT = { id: "v1", name: "Pessoal", encrypted: true, unlocked: true, keySlotKinds: [] } as unknown as VaultSummary;
const picked = (label: string): Picked => ({ token: `token-de-${label}`, label });

let root: Root;
let el: HTMLDivElement;
const spyOnPick = () => vi.spyOn(api, "pickPath");
let pick: ReturnType<typeof spyOnPick>;

const render = (ui: React.ReactElement) => act(async () => root.render(ui));
const button = (label: string | RegExp) => {
  const found = [...el.querySelectorAll("button")].find((b) => {
    const text = `${b.textContent?.trim() ?? ""} ${b.getAttribute("aria-label") ?? ""}`;
    return typeof label === "string" ? text.includes(label) : label.test(text);
  });
  if (!found) throw new Error(`no button ${label} in: ${el.textContent}`);
  return found;
};
const click = (label: string | RegExp) => act(async () => button(label).click());
const submit = () =>
  act(async () => {
    el.querySelector("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
const field = (value: string) =>
  [...el.querySelectorAll<HTMLInputElement>("input")].find((i) => i.value === value);
const type = (input: HTMLInputElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  pick = spyOnPick();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(() => {
  act(() => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("creating a vault", () => {
  const create = () =>
    vi.spyOn(api, "createVault").mockResolvedValue({ summary: VAULT, recoveryKey: null } as never);
  const open = async () => {
    await render(<CreateVaultModal defaultDir="C:\\Docs\\A Note" onClose={() => {}} onCreated={() => {}} />);
    const passwords = [...el.querySelectorAll<HTMLInputElement>('input[type="password"]')];
    for (const input of passwords) await type(input, "senha-longa-1");
  };

  it("uses the default folder when none is picked", async () => {
    const created = create();
    await open();
    await submit();
    expect(created.mock.calls[0][0]).toMatchObject({ folderToken: null });
    expect(pick).not.toHaveBeenCalled();
  });

  it("hands back the token of the folder picked, and the folder cannot be typed", async () => {
    const created = create();
    pick.mockResolvedValue(picked("D:\\Cofres\\Novo"));
    await open();
    await click("Pasta");
    expect(pick).toHaveBeenCalledExactlyOnceWith("newVaultFolder");
    const shown = field("D:\\Cofres\\Novo")!;
    expect(shown.readOnly).toBe(true);

    await submit();
    expect(created.mock.calls[0][0]).toMatchObject({ folderToken: "token-de-D:\\Cofres\\Novo" });
    expect(JSON.stringify(created.mock.calls[0][0])).not.toContain("folderPath");
  });

  it("goes back to the default folder when the pick is cleared", async () => {
    const created = create();
    pick.mockResolvedValue(picked("D:\\Cofres\\Novo"));
    await open();
    await click("Pasta");
    await click("Voltar à pasta padrão");
    expect(field("D:\\Cofres\\Novo")).toBeUndefined();
    await submit();
    expect(created.mock.calls[0][0]).toMatchObject({ folderToken: null });
  });
});

describe("opening a vault folder", () => {
  it("asks for the folder first, then opens it by its token", async () => {
    const opened = vi.spyOn(api, "openExistingVault").mockResolvedValue(VAULT);
    pick.mockResolvedValue(picked("D:\\OneDrive\\Trabalho"));
    await render(<OpenExistingVaultModal onClose={() => {}} onOpened={() => {}} />);

    await submit();
    expect(opened).not.toHaveBeenCalled();
    expect(el.textContent).toContain("Escolha a pasta onde está o arquivo vault.snote.");

    await click("Procurar");
    expect(pick).toHaveBeenCalledExactlyOnceWith("existingVaultFolder");
    expect(field("D:\\OneDrive\\Trabalho")!.readOnly).toBe(true);
    expect(field("Trabalho")).toBeDefined();

    await submit();
    expect(opened).toHaveBeenCalledExactlyOnceWith("Trabalho", "token-de-D:\\OneDrive\\Trabalho");
  });
});

describe("restoring a backup", () => {
  const manifest = { vaultName: "Do backup", encrypted: true, blobHashes: [], createdAt: "2026-12-09T10:00:00Z" } as unknown as BackupManifest;

  it("reads and restores the backup, and the destination, by their tokens", async () => {
    const inspected = vi.spyOn(api, "inspectVaultBackup").mockResolvedValue(manifest);
    const restored = vi.spyOn(api, "importVaultBackup").mockResolvedValue({ summary: VAULT } as never);
    pick.mockImplementation(async (purpose) =>
      purpose === "backupToRead" ? picked("D:\\Backups\\cofre.sbackup") : picked("D:\\Restaurado")
    );
    await render(<ImportBackupModal defaultDir="C:\\Docs\\A Note" onClose={() => {}} onRestored={() => {}} />);

    await click("Escolher");
    expect(inspected).toHaveBeenCalledExactlyOnceWith("token-de-D:\\Backups\\cofre.sbackup");
    await click("Pasta");
    expect(pick).toHaveBeenLastCalledWith("restoreFolder");
    expect(field("D:\\Restaurado")!.readOnly).toBe(true);

    await submit();
    expect(restored).toHaveBeenCalledExactlyOnceWith({
      backupToken: "token-de-D:\\Backups\\cofre.sbackup",
      targetFolderToken: "token-de-D:\\Restaurado",
      customName: "Do backup",
    });
  });
});

describe("exporting a backup", () => {
  it("offers a file name and writes where the user picked, by its token", async () => {
    const exported = vi
      .spyOn(api, "exportVaultBackup")
      .mockResolvedValue({ totalBytes: 10, blobCount: 0, backupPath: "D:\\Backups\\Pessoal.sbackup" } as never);
    pick.mockResolvedValue(picked("D:\\Backups\\Pessoal.sbackup"));
    await render(<VaultBackupTab vault={VAULT} onOpenImportBackupModal={() => {}} />);

    await click(/Exportar "Pessoal"/);
    expect(pick).toHaveBeenCalledOnce();
    const [purpose, name] = pick.mock.calls[0];
    expect(purpose).toBe("backupToSave");
    expect(name).toMatch(/^Pessoal_\d{4}-\d{2}-\d{2}\.sbackup$/);
    expect(exported).toHaveBeenCalledExactlyOnceWith("v1", "token-de-D:\\Backups\\Pessoal.sbackup");
  });

  it("writes nothing when the dialog is closed without a choice", async () => {
    const exported = vi.spyOn(api, "exportVaultBackup");
    pick.mockResolvedValue(null);
    await render(<VaultBackupTab vault={VAULT} onOpenImportBackupModal={() => {}} />);
    await click(/Exportar "Pessoal"/);
    expect(exported).not.toHaveBeenCalled();
  });
});

describe("a keyfile", () => {
  const protection = async () => {
    vi.spyOn(api, "listVaultKeySlots").mockResolvedValue([]);
    vi.spyOn(api, "getAuthCapabilities").mockResolvedValue({
      windowsHelloAvailable: false,
      fido2Available: false,
      deviceName: "PC",
    });
    await render(
      <ProtectionTab
        vault={VAULT}
        autoLockMinutes={15}
        onAutoLockChange={() => {}}
        onEncryptionEnabled={() => {}}
        onRecoveryKeyRegenerated={() => {}}
        onVaultKeyReplaced={() => {}}
        onVaultsChanged={() => {}}
      />
    );
  };

  it("is generated where the user picked and then added, by the same token", async () => {
    const generated = vi.spyOn(api, "generateKeyfile").mockResolvedValue();
    const added = vi.spyOn(api, "addKeyfileSlot").mockResolvedValue({ label: "Chave .skey gerada" } as never);
    pick.mockResolvedValue(picked("E:\\Pessoal_chave.skey"));
    await protection();

    await click("Gerar .skey");
    expect(pick).toHaveBeenCalledExactlyOnceWith("keyfileToSave", "Pessoal_chave.skey");
    expect(generated).toHaveBeenCalledExactlyOnceWith("token-de-E:\\Pessoal_chave.skey");
    expect(field("E:\\Pessoal_chave.skey")!.readOnly).toBe(true);

    await click("Cadastrar arquivo-chave");
    expect(added.mock.calls[0][0]).toMatchObject({ vaultId: "v1", keyfileToken: "token-de-E:\\Pessoal_chave.skey" });
  });

  it("that already exists is picked to be read", async () => {
    pick.mockResolvedValue(picked("E:\\foto.jpg"));
    await protection();
    await click("Escolher arquivo");
    expect(pick).toHaveBeenCalledExactlyOnceWith("keyfileToRead");
    expect(field("E:\\foto.jpg")!.readOnly).toBe(true);
  });
});
