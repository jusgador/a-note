// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import type { CloudFolderInfo, VaultSummary } from "../types";
import { CloudImportModal, LanImportModal } from "./ImportVaultModals";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const HERE: CloudFolderInfo = { provider: "googleDrive", id: "g-here", name: "Pessoal", hasVaultFile: true };
const AWAY: CloudFolderInfo = { provider: "oneDrive", id: "ONE!away", name: "Trabalho", hasVaultFile: true };
const EMPTY: CloudFolderInfo = { provider: "googleDrive", id: "g-empty", name: "Vazia", hasVaultFile: false };

const here = {
  id: "v1",
  name: "Pessoal",
  cloudSync: { provider: "googleDrive", remoteFolderId: "g-here", remoteFolderName: "Pessoal" },
} as VaultSummary;

let root: Root;
let el: HTMLDivElement;

const button = (label: string) => {
  const found = [...el.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`no button ${label} in: ${el.textContent}`);
  return found;
};
const click = (label: string) => act(async () => button(label).click());

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(api, "cloudGetAccountStatuses").mockResolvedValue(
    (["googleDrive", "oneDrive"] as const).map((provider) => ({
      provider,
      connected: true,
      accountEmail: null,
      accountName: null,
      hasClientId: true,
    }))
  );
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("CloudImportModal", () => {
  it("offers only the vaults not here, and imports with the provider the folder came from", async () => {
    // The list answers with a folder of the other provider: the folder decides, not the screen
    vi.spyOn(api, "cloudListFolders").mockResolvedValue([HERE, AWAY, EMPTY]);
    const bring = vi.spyOn(api, "cloudImportVault").mockResolvedValue({ ...here, id: "v2", name: "Trabalho" });
    const imported = vi.fn();
    await act(async () =>
      root.render(
        <CloudImportModal vaults={[here]} onClose={() => {}} onImported={imported} onOpenAccounts={() => {}} />
      )
    );
    const rows = el.querySelectorAll("li");
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain('Já está aqui: "Pessoal"');

    await click("Trazer este cofre");
    expect(bring).toHaveBeenCalledExactlyOnceWith({
      provider: "oneDrive",
      folderId: "ONE!away",
      folderName: "Trabalho",
    });
    expect(imported).toHaveBeenCalledWith(
      expect.objectContaining({ id: "v2" }),
      expect.stringContaining("Trabalho")
    );
  });
});

describe("LanImportModal", () => {
  it("sends to Accounts & devices when no computer is paired", async () => {
    vi.spyOn(api, "lanGetStatus").mockResolvedValue({
      canServe: false,
      serverEnabled: false,
      serverRunning: false,
      serverError: null,
      deviceName: "Celular",
      addresses: [],
      port: 0,
      devices: [],
      peers: [],
    });
    const opened = vi.fn();
    await act(async () =>
      root.render(
        <LanImportModal
          vaults={[]}
          activeVaultId={null}
          onClose={() => {}}
          onVaultsChanged={() => {}}
          onOpenAccounts={opened}
        />
      )
    );
    expect(el.textContent).toContain("ainda não foi pareado");
    await click("Abrir Contas e aparelhos");
    expect(opened).toHaveBeenCalledOnce();
  });
});
