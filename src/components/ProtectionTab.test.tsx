// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { confirmDialog } from "../dialogs";
import type { KeySlotInfo, KeySlotKind, ReplaceVaultKeyResponse, VaultSummary } from "../types";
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
let keyReplaced: ReturnType<typeof vi.fn>;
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
        onVaultKeyReplaced={keyReplaced as never}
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
const type = (placeholder: string, value: string) =>
  act(async () => {
    const input = el.querySelector<HTMLInputElement>(`input[placeholder="${placeholder}"]`);
    if (!input) throw new Error(`no field ${placeholder}`);
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
const typeNewPassword = async (password: string, confirmation = password) => {
  await type("Nova senha-mestra", password);
  await type("Confirmar senha", confirmation);
};

const NEW_VAULT = { id: "v2", name: "Pessoal", encrypted: true, unlocked: true, keySlotKinds: [] } as unknown as VaultSummary;
const replacedBy = (extra: Partial<ReplaceVaultKeyResponse> = {}): ReplaceVaultKeyResponse => ({
  summary: NEW_VAULT,
  recoveryKey: "ANOTE-NEW-VAULT",
  oldVaultName: "Pessoal (antigo)",
  attachmentsCopied: 0,
  brokenAttachments: [],
  ...extra,
});

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(api, "getAuthCapabilities").mockRejectedValue("outside the app");
  encrypted = vi.fn();
  regenerated = vi.fn();
  keyReplaced = vi.fn();
  autoLock = vi.fn();
  vi.mocked(confirmDialog).mockClear();
  vi.mocked(confirmDialog).mockResolvedValue(true);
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

  it("says that changing only the password does not shut out who already had it", async () => {
    await render(vaultWith({}));
    expect(el.textContent).toContain("Alguém pode ter descoberto a senha?");
    expect(el.textContent).toContain(
      "Trocar só a senha não protege contra quem já tinha a senha antiga e uma cópia do cofre"
    );
  });

  it("replaces the vault key along with the password and hands over the new vault", async () => {
    const replace = vi.spyOn(api, "replaceVaultKey").mockResolvedValue(replacedBy());
    const change = vi.spyOn(api, "changeVaultPassword").mockResolvedValue();
    await render(vaultWith({}), ["password", "recoveryKey", "fido2Hmac"]);
    await typeNewPassword("senha-nova-123");
    await click("Trocar a senha e a chave do cofre");

    const asked = vi.mocked(confirmDialog).mock.calls[0][1];
    expect(asked).toContain('Trocar a senha e a chave do cofre "Pessoal"?');
    expect(asked).toContain("As outras formas de abrir");
    expect(asked).toContain("sincronize os outros aparelhos");
    expect(replace).toHaveBeenCalledExactlyOnceWith("v1", "senha-nova-123");
    expect(change).not.toHaveBeenCalled();
    expect(keyReplaced).toHaveBeenCalledExactlyOnceWith(NEW_VAULT, "ANOTE-NEW-VAULT", {
      passwordless: false,
      oldVaultName: "Pessoal (antigo)",
    });
  });

  it("does not replace the key without a new password typed twice", async () => {
    const replace = vi.spyOn(api, "replaceVaultKey").mockResolvedValue(replacedBy());
    await render(vaultWith({}));
    await typeNewPassword("senha-nova-123", "outra-coisa");
    await click("Trocar a senha e a chave do cofre");
    expect(el.textContent).toContain("As senhas não conferem.");
    expect(confirmDialog).not.toHaveBeenCalled();
    expect(replace).not.toHaveBeenCalled();
  });

  it("does nothing when the replacement is not confirmed", async () => {
    vi.mocked(confirmDialog).mockResolvedValue(false);
    const replace = vi.spyOn(api, "replaceVaultKey").mockResolvedValue(replacedBy());
    await render(vaultWith({}));
    await typeNewPassword("senha-nova-123");
    await click("Trocar a senha e a chave do cofre");
    expect(replace).not.toHaveBeenCalled();
    expect(keyReplaced).not.toHaveBeenCalled();
  });

  it("replaces the key of a vault without a password, which stays without one", async () => {
    const replace = vi.spyOn(api, "replaceVaultKey").mockResolvedValue(replacedBy());
    await render(vaultWith({}), ["fido2Hmac", "recoveryKey"]);
    expect(el.textContent).toContain("Alguém pode ter uma das formas de abrir?");
    await click("Trocar a chave do cofre");
    expect(replace).toHaveBeenCalledExactlyOnceWith("v1", null);
    expect(keyReplaced).toHaveBeenCalledWith(NEW_VAULT, "ANOTE-NEW-VAULT", {
      passwordless: true,
      oldVaultName: "Pessoal (antigo)",
    });
  });

  it("names the attachments that cannot be copied and goes on only if allowed", async () => {
    const broken = [{ noteTitle: "Recibos", filename: "nota-fiscal.pdf" }];
    const replace = vi
      .spyOn(api, "replaceVaultKey")
      .mockResolvedValueOnce(replacedBy({ summary: null, recoveryKey: null, oldVaultName: null, brokenAttachments: broken }))
      .mockResolvedValueOnce(replacedBy({ brokenAttachments: broken }));
    await render(vaultWith({}));
    await typeNewPassword("senha-nova-123");
    await click("Trocar a senha e a chave do cofre");

    const asked = vi.mocked(confirmDialog).mock.calls[1][1];
    expect(asked).toContain("1 anexo(s) não puderam ser copiados");
    expect(asked).toContain("- nota-fiscal.pdf (Recibos)");
    expect(replace).toHaveBeenNthCalledWith(1, "v1", "senha-nova-123");
    expect(replace).toHaveBeenNthCalledWith(2, "v1", "senha-nova-123", true);
    expect(keyReplaced).toHaveBeenCalledOnce();
  });

  it("leaves everything as it was when the missing attachments are not accepted", async () => {
    vi.mocked(confirmDialog).mockResolvedValueOnce(true).mockResolvedValueOnce(false);
    const replace = vi.spyOn(api, "replaceVaultKey").mockResolvedValue(
      replacedBy({ summary: null, recoveryKey: null, brokenAttachments: [{ noteTitle: "", filename: "foto.png" }] })
    );
    await render(vaultWith({}));
    await typeNewPassword("senha-nova-123");
    await click("Trocar a senha e a chave do cofre");
    expect(vi.mocked(confirmDialog).mock.calls[1][1]).toContain("- foto.png (nota sem título)");
    expect(replace).toHaveBeenCalledOnce();
    expect(keyReplaced).not.toHaveBeenCalled();
  });

  it("shows the reason when the key cannot be replaced", async () => {
    vi.spyOn(api, "replaceVaultKey").mockRejectedValue("A senha nova é igual à atual.");
    await render(vaultWith({}));
    await typeNewPassword("senha-nova-123");
    await click("Trocar a senha e a chave do cofre");
    expect(el.textContent).toContain("A senha nova é igual à atual.");
    expect(keyReplaced).not.toHaveBeenCalled();
  });

  it("drops the complaint about the password once another one is typed", async () => {
    await render(vaultWith({ keySlotKinds: ["password", "recoveryKey"] }));
    await click("Trocar senha");
    expect(el.textContent).toContain("A senha deve ter pelo menos 4 caracteres.");

    await type("Nova senha-mestra", "uma senha bem longa");

    expect(el.textContent).not.toContain("A senha deve ter pelo menos 4 caracteres.");
  });

  it("offers nothing to change in a vault that was replaced", async () => {
    await render(vaultWith({ retired: true }));
    expect(el.textContent).toContain("Cofre substituído");
    expect(el.textContent).not.toContain("Formas de abrir este cofre");
    expect(el.textContent).not.toContain("Trocar a senha-mestra");
  });
});
