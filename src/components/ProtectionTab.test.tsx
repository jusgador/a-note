// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import type { KeySlotInfo, KeySlotKind, VaultSummary } from "../types";
import { ProtectionTab } from "./ProtectionTab";

vi.mock("../dialogs", () => ({ confirmDialog: vi.fn(async () => true) }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const slot = (kind: KeySlotKind): KeySlotInfo =>
  ({ id: kind, kind, label: kind, createdAt: "2026-12-07T10:00:00Z", requiresPassword: false, fido2RequiresPin: null }) as KeySlotInfo;

const vaultWith = (extra: Partial<VaultSummary>): VaultSummary =>
  ({ id: "v1", name: "Pessoal", encrypted: true, unlocked: true, keySlotKinds: [], ...extra }) as VaultSummary;

let root: Root;
let el: HTMLDivElement;
let encrypted: ReturnType<typeof vi.fn>;
let regenerated: ReturnType<typeof vi.fn>;
let autoLock: ReturnType<typeof vi.fn>;

const render = async (
  vault: VaultSummary | null,
  slots: (KeySlotKind | KeySlotInfo)[] = ["password", "recoveryKey"]
) => {
  vi.spyOn(api, "listVaultKeySlots").mockResolvedValue(
    slots.map((s) => (typeof s === "string" ? slot(s) : s))
  );
  await act(async () =>
    root.render(
      <ProtectionTab
        vault={vault}
        autoLockMinutes={15}
        onAutoLockChange={autoLock as never}
        onEncryptionEnabled={encrypted as never}
        onRecoveryKeyRegenerated={regenerated as never}
        onVaultsChanged={() => {}}
      />
    )
  );
};

const button = (label: string) => {
  const found = [...el.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`no button ${label} in: ${el.textContent}`);
  return found;
};
const click = (label: string) => act(async () => button(label).click());

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(api, "getAuthCapabilities").mockRejectedValue("outside the app");
  encrypted = vi.fn();
  regenerated = vi.fn();
  autoLock = vi.fn();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("ProtectionTab", () => {
  it("encrypts an open vault without a password and asks for the methods next", async () => {
    const enable = vi.spyOn(api, "enableVaultEncryption").mockResolvedValue("ANOTE-KEY");
    await render(vaultWith({ encrypted: false }), []);
    await click("Chave física ou biometriaAbre com YubiKey ou Windows Hello, sem senha para digitar.");
    await click("Criptografar agora");
    expect(enable).toHaveBeenCalledExactlyOnceWith("v1", null);
    expect(encrypted).toHaveBeenCalledWith(expect.objectContaining({ id: "v1" }), "ANOTE-KEY", true);
  });

  it("says that a new master password does not change a keyfile's own password", async () => {
    const keyfile = { ...slot("keyfile"), label: "chave.skey + Senha", requiresPassword: true };
    await render(vaultWith({}), ["password", "recoveryKey", keyfile]);
    expect(el.textContent).toContain(
      'O arquivo-chave "chave.skey + Senha" tem uma senha própria, combinada com ele no cadastro. Trocar a senha-mestra não a muda'
    );
  });

  it("says nothing about keyfiles without a password of their own", async () => {
    await render(vaultWith({}), ["password", "recoveryKey", "keyfile"]);
    expect(el.textContent).not.toContain("tem uma senha própria");
  });

  it("offers to add a password to a vault that has none", async () => {
    await render(vaultWith({}), ["fido2Hmac", "recoveryKey"]);
    expect(el.textContent).toContain("Adicionar uma senha");
    expect(el.textContent).not.toContain("Trocar a senha-mestra");
  });

  it("replaces the Recovery Key and hands the new one to be shown", async () => {
    const regenerate = vi.spyOn(api, "regenerateRecoveryKey").mockResolvedValue("ANOTE-NEW");
    await render(vaultWith({}));
    await click("Gerar nova");
    expect(regenerate).toHaveBeenCalledExactlyOnceWith("v1");
    expect(regenerated).toHaveBeenCalledWith(expect.objectContaining({ id: "v1" }), "ANOTE-NEW");
  });

  it("warns when the vault has no Recovery Key and lets one be created", async () => {
    vi.spyOn(api, "regenerateRecoveryKey").mockResolvedValue("ANOTE-NEW");
    await render(vaultWith({}), ["password"]);
    expect(el.textContent).toContain("Este cofre não tem Chave de Recuperação");
    await click("Criar Chave de Recuperação");
    expect(regenerated).toHaveBeenCalledOnce();
  });

  it("shows only what is for all vaults when the vault is locked", async () => {
    await render(vaultWith({ unlocked: false }));
    expect(el.textContent).not.toContain("Formas de abrir este cofre");
    const select = el.querySelector("select")!;
    await act(async () => {
      select.value = "30";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(autoLock).toHaveBeenCalledWith(30);
  });
});
