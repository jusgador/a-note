// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { handleAndroidBack, resetAndroidBackForTests, setAndroidBackEnabled } from "../androidBack";
import { api } from "../api";
import { DEFAULT_SETTINGS, type AppSettings, type VaultSummary } from "../types";
import { SettingsModal, type SettingsTab } from "./SettingsModal";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const PESSOAL = { id: "v1", name: "Pessoal", encrypted: true, unlocked: true, keySlotKinds: [] } as unknown as VaultSummary;
const TRABALHO = { ...PESSOAL, id: "v2", name: "Trabalho" } as VaultSummary;

let root: Root;
let el: HTMLDivElement;
let saved: ReturnType<typeof vi.fn>;
let tabs: ReturnType<typeof vi.fn>;
let selected: ReturnType<typeof vi.fn>;
let closed: ReturnType<typeof vi.fn>;

const render = async (
  initialTab: SettingsTab,
  vault: VaultSummary | null = PESSOAL,
  phone: { startOnMenu?: boolean } | null = null
) => {
  await act(async () =>
    root.render(
      <SettingsModal
        settings={DEFAULT_SETTINGS}
        activeVault={vault}
        vaults={[PESSOAL, TRABALHO]}
        initialTab={initialTab}
        isMobile={phone !== null}
        startOnMenu={phone?.startOnMenu}
        onSaveSettings={saved as never}
        onTabChange={tabs as never}
        onSelectVault={selected as never}
        onEncryptionEnabled={() => {}}
        onRecoveryKeyRegenerated={() => {}}
        onVaultKeyReplaced={() => {}}
        onVaultsChanged={() => {}}
        onOpenImportBackupModal={() => {}}
        onClose={closed as never}
      />
    )
  );
};

const button = (label: string) => {
  const found = [...el.querySelectorAll("button")].find((b) => b.textContent?.trim().startsWith(label));
  if (!found) throw new Error(`no button ${label} in: ${el.textContent}`);
  return found;
};
const click = (label: string) => act(async () => button(label).click());
const hasSaveButton = () =>
  [...el.querySelectorAll("button")].some((b) => b.textContent?.includes("Salvar Preferências"));

beforeEach(() => {
  resetAndroidBackForTests();
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  for (const name of [
    "getShortcutStatuses",
    "cloudGetAccountStatuses",
    "lanGetStatus",
    "listVaultKeySlots",
    "getAuthCapabilities",
  ] as const) {
    vi.spyOn(api, name).mockRejectedValue("outside the app");
  }
  saved = vi.fn(async (settings: AppSettings) => ({ settings, shortcutStatuses: [] }));
  tabs = vi.fn();
  selected = vi.fn();
  closed = vi.fn();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("SettingsModal", () => {
  it("groups the tabs of the open vault apart from the app's", async () => {
    await render("sync");
    const side = el.querySelector("aside")!.textContent!;
    expect(side.indexOf("Cofre")).toBeLessThan(side.indexOf("Sincronização"));
    expect(side.indexOf("Proteção")).toBeLessThan(side.indexOf("Aplicativo"));
    expect(side.indexOf("Aplicativo")).toBeLessThan(side.indexOf("Contas e aparelhos"));
    expect(side).not.toContain("Nuvem & Backup");
  });

  it("shows Save only on the tabs whose changes wait for it, and remembers the tab", async () => {
    await render("sync");
    expect(hasSaveButton()).toBe(false);
    await click("Aparência & Idioma");
    expect(hasSaveButton()).toBe(true);
    expect(tabs).toHaveBeenLastCalledWith("appearance");
    await click("Contas e aparelhos");
    expect(hasSaveButton()).toBe(false);
  });

  it("switches the open vault from the vault group", async () => {
    await render("backup");
    const select = el.querySelector("aside select") as HTMLSelectElement;
    await act(async () => {
      select.value = "v2";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(selected).toHaveBeenCalledWith("v2");
  });

  it("asks to unlock a locked vault instead of showing what needs it", async () => {
    await render("protection", { ...PESSOAL, unlocked: false });
    const notice = el.querySelector("[data-vault-locked]")!;
    expect(notice.textContent).toContain('Destrave "Pessoal"');
    expect(el.textContent).not.toContain("Formas de abrir este cofre");
    await act(async () => (notice.querySelector("button") as HTMLButtonElement).click());
    expect(closed).toHaveBeenCalledOnce();
  });

  it("lets a locked vault be backed up without asking to unlock it", async () => {
    await render("backup", { ...PESSOAL, unlocked: false });
    expect(el.querySelector("[data-vault-locked]")).toBeNull();
    expect(el.textContent).toContain('Exportar "Pessoal" (.sbackup)');
  });

  it("applies the auto-lock at once, without what other tabs have not saved", async () => {
    await render("appearance");
    // A font size changed on Appearance, not saved
    const size = el.querySelector('input[type="range"]') as HTMLInputElement;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(size, "19");
      size.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(el.textContent).toContain("19px");
    await click("Proteção");
    const select = [...el.querySelectorAll("select")].find((s) =>
      s.getAttribute("aria-label")?.startsWith("Trancar sozinho")
    )!;
    await act(async () => {
      select.value = "30";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(saved).toHaveBeenCalledOnce();
    expect(saved.mock.calls[0][0]).toEqual({ ...DEFAULT_SETTINGS, autoLockMinutes: 30 });
  });

  it("on a phone, lists the sections and opens each one on the whole screen", async () => {
    await render("sync", PESSOAL, {});
    const list = () => el.querySelector('nav[aria-label="Seções de configuração"]');
    expect(list()!.textContent).toContain("Sincronização");
    expect(list()!.textContent).toContain("Contas e aparelhos");
    expect(list()!.textContent).not.toContain("Atalhos Globais");
    expect(hasSaveButton()).toBe(false);

    await click("Aparência & Idioma");
    expect(list()).toBeNull();
    expect(hasSaveButton()).toBe(true);
    // Back, as the arrow in the header or Android's Back button does
    await act(async () => {
      (el.querySelector('[aria-label="Voltar às seções"]') as HTMLButtonElement).click();
      await new Promise((done) => setTimeout(done, 20));
    });
    expect(list()).not.toBeNull();
    expect(hasSaveButton()).toBe(false);
  });

  it("on a phone, opens straight on a section when sent to it", async () => {
    await render("accounts", PESSOAL, { startOnMenu: false });
    expect(el.querySelector('nav[aria-label="Seções de configuração"]')).toBeNull();
    expect(el.querySelector('[aria-label="Voltar às seções"]')!.textContent).toContain("Contas e aparelhos");
  });

  it("on a phone, Android's Back returns from a section to the list", async () => {
    setAndroidBackEnabled(true);
    await render("sync", PESSOAL, {});
    await click("Proteção");
    let handled = false;
    await act(async () => {
      handled = handleAndroidBack();
    });
    expect(handled).toBe(true);
    expect(el.querySelector('nav[aria-label="Seções de configuração"]')).not.toBeNull();
    setAndroidBackEnabled(false);
  });

  it("on a phone, leaves nothing for Back to close once closed from outside", async () => {
    setAndroidBackEnabled(true);
    await render("sync", PESSOAL, {});
    await click("Proteção");
    // As after encrypting the vault: the app closes Settings without its X
    await act(async () => root.render(<></>));
    expect(handleAndroidBack()).toBe(false);
    setAndroidBackEnabled(false);
  });
});
