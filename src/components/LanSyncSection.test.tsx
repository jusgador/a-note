// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import * as qrScanner from "../qrScanner";
import type { LanPeerInfo, LanStatus, LanSyncConfig, VaultSummary } from "../types";
import { LanDevicesSection, LanPairPrompt, LanVaultLink, QrImage } from "./LanSyncSection";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const PC: LanPeerInfo = {
  id: "pc-1",
  name: "PC da sala",
  address: "192.168.0.10",
  pairedAt: "2026-12-07T10:00:00Z",
};

const statusOf = (extra: Partial<LanStatus> = {}): LanStatus => ({
  canServe: false,
  serverEnabled: false,
  serverRunning: false,
  serverError: null,
  deviceName: "Celular",
  addresses: [],
  port: 0,
  devices: [],
  peers: [],
  ...extra,
});

const vaultWith = (lanSync: LanSyncConfig | null): VaultSummary =>
  ({ id: "v1", name: "Pessoal", encrypted: true, unlocked: true, lanSync }) as VaultSummary;

let root: Root;
let el: HTMLDivElement;
let changed: ReturnType<typeof vi.fn>;
let opened: ReturnType<typeof vi.fn>;

const render = async (
  status: LanStatus,
  vault: VaultSummary | null = vaultWith(null),
  isMobile = false
) => {
  vi.spyOn(api, "lanGetStatus").mockResolvedValue(status);
  await act(async () =>
    root.render(
      <LanDevicesSection
        isMobile={isMobile}
        activeVault={vault}
        vaults={vault ? [vault] : []}
        onVaultsChanged={changed as never}
      />
    )
  );
};

/** The open vault's part, under Settings > Vault > Sync. */
const renderLink = async (status: LanStatus, vault: VaultSummary = vaultWith(null)) => {
  vi.spyOn(api, "lanGetStatus").mockResolvedValue(status);
  await act(async () =>
    root.render(
      <LanVaultLink vault={vault} onVaultsChanged={changed as never} onOpenAccounts={opened as never} />
    )
  );
};

const button = (text: string) =>
  [...el.querySelectorAll("button")].find((b) => b.textContent?.includes(text)) as
    | HTMLButtonElement
    | undefined;

const click = async (text: string) => {
  const target = button(text);
  expect(target, `button "${text}"`).toBeTruthy();
  await act(async () => target!.click());
};

beforeEach(() => {
  el = document.createElement("div");
  document.body.appendChild(el);
  root = createRoot(el);
  changed = vi.fn();
  opened = vi.fn();
});

afterEach(() => {
  act(() => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("LanDevicesSection", () => {
  it("offers the server switch only on a device that can be the computer", async () => {
    await render(statusOf());
    expect(el.querySelector('input[type="checkbox"]')).toBeNull();
    expect(button("Pair")).toBeTruthy();
  });

  it("does not offer a pairing code before the server is on", async () => {
    await render(statusOf({ canServe: true }));
    expect(el.querySelector('input[type="checkbox"]')).not.toBeNull();
    expect(button("Pair a device"), "not before the server is on").toBeUndefined();
  });

  it("shows the pairing code as a QR code and withdraws it when closed", async () => {
    vi.spyOn(api, "lanStartPairing").mockResolvedValue({
      code: "anote://pair?d=abc",
      qr: ["101", "010", "111"],
      expiresInSeconds: 600,
    });
    const cancel = vi.spyOn(api, "lanCancelPairing").mockResolvedValue();
    await render(
      statusOf({ canServe: true, serverEnabled: true, serverRunning: true, port: 50123 })
    );
    await click("Pair a device");
    const qr = el.querySelector("[data-lan-offer] svg path");
    // Six dark modules, each one a square
    expect(qr?.getAttribute("d")?.match(/M/g)).toHaveLength(6);

    await click("Close");
    expect(cancel).toHaveBeenCalledOnce();
    expect(el.querySelector("[data-lan-offer]")).toBeNull();
  });

  it("pairs with a pasted code and says which vaults started syncing", async () => {
    const pair = vi.spyOn(api, "lanPair").mockResolvedValue({
      peer: PC,
      linkedVaults: ["Pessoal"],
      otherVaults: 2,
    });
    await render(statusOf());
    expect(button("Pair")!.disabled, "nothing to pair with yet").toBe(true);

    const box = el.querySelector("textarea")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
        box,
        "anote://pair?d=abc"
      );
      box.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Pair");
    expect(pair).toHaveBeenCalledWith("anote://pair?d=abc");
    const said = el.querySelector('[role="status"]')!.textContent!;
    expect(said).toContain("PC da sala");
    expect(said).toContain("Pessoal");
    expect(said).toContain("2 vault(s)");
    expect(changed).toHaveBeenCalled();
  });

  it("lists the computer's vaults and brings one that is not here", async () => {
    const list = vi.spyOn(api, "lanListPeerVaults").mockResolvedValue([
      { id: "v1", name: "Pessoal", encrypted: true, localVaultId: "v1", linked: true },
      { id: "v2", name: "Trabalho", encrypted: true, localVaultId: null, linked: false },
    ]);
    const bring = vi
      .spyOn(api, "lanImportVault")
      .mockResolvedValue({ ...vaultWith(null), id: "v2", name: "Trabalho" });
    await render(
      statusOf({ peers: [PC] }),
      vaultWith({ peerId: PC.id, peerName: PC.name })
    );
    await click("Vaults on the computer");
    expect(el.textContent).toContain("Syncing with this device");
    await click("Bring to this device");
    expect(bring).toHaveBeenCalledWith({ peerId: "pc-1", remoteVaultId: "v2", name: "Trabalho" });
    expect(changed).toHaveBeenCalledWith("v2");
    expect(list).toHaveBeenCalledTimes(2);
  });

  it("asks before forgetting a computer", async () => {
    const forget = vi.spyOn(api, "lanRemovePeer").mockResolvedValue(statusOf());
    await render(statusOf({ peers: [PC] }));
    await click("Forget this computer");
    expect(forget).not.toHaveBeenCalled();
    await click("Forget computer");
    expect(forget).toHaveBeenCalledWith("pc-1");
    expect(el.querySelector("[data-lan-peer]")).toBeNull();
  });
});

describe("LanVaultLink", () => {
  it("tells a computer that is away from a sync that failed", async () => {
    const away: LanSyncConfig = {
      peerId: PC.id,
      peerName: PC.name,
      lastSyncedAt: "2026-12-07T10:00:00Z",
      lastSyncStatus: 'The computer "PC da sala" was not found on this network.',
      lastSyncFailed: false,
      hasUnsentChanges: true,
    };
    await renderLink(statusOf({ peers: [PC] }), vaultWith(away));
    expect(el.querySelector("[data-lan-state]")!.getAttribute("data-lan-state")).toBe("ok");
    expect(el.querySelector("[data-unsent-changes]")).not.toBeNull();

    await renderLink(
      statusOf({ peers: [PC] }),
      vaultWith({ ...away, lastSyncFailed: true, lastSyncStatus: "Refused\nHTTP 401: " })
    );
    expect(el.querySelector("[data-lan-state]")!.getAttribute("data-lan-state")).toBe("failed");
    expect(el.querySelector("details")!.textContent).toContain("HTTP 401");
  });

  it("links the open vault to a paired computer", async () => {
    const link = vi.spyOn(api, "lanLinkVault").mockResolvedValue(vaultWith(null));
    await renderLink(statusOf({ peers: [PC] }));
    await click('Sync "Pessoal" with "PC da sala"');
    expect(link).toHaveBeenCalledWith("v1", "pc-1");
    expect(changed).toHaveBeenCalledWith("v1");
  });

  it("sends to Accounts & devices when there is no computer to sync with", async () => {
    await renderLink(statusOf());
    expect(el.textContent).toContain("No paired computer");
    await click("Open Accounts & devices");
    expect(opened).toHaveBeenCalledOnce();
  });
});

describe("reading the QR code on a phone", () => {
  it("is offered only on a phone", async () => {
    await render(statusOf());
    expect(button("Read the computer's QR code")).toBeUndefined();
    await render(statusOf(), vaultWith(null), true);
    expect(button("Read the computer's QR code")).toBeTruthy();
  });

  it("pairs with the code read, and keeps the button off while the camera is open", async () => {
    let finish: (r: qrScanner.QrScanResult) => void = () => {};
    vi.spyOn(qrScanner, "scanQrCode").mockReturnValue(new Promise((ok) => (finish = ok)));
    const pair = vi
      .spyOn(api, "lanPair")
      .mockResolvedValue({ peer: PC, linkedVaults: [], otherVaults: 0 });
    await render(statusOf(), vaultWith(null), true);
    await click("Read the computer's QR code");
    expect(button("Read the computer's QR code")!.disabled).toBe(true);

    await act(async () => finish({ kind: "read", text: " anote://pair?d=abc " }));
    expect(pair).toHaveBeenCalledWith("anote://pair?d=abc");
    expect(el.querySelector('[role="status"]')!.textContent).toContain("PC da sala");
  });

  it("does nothing when the reading is cancelled", async () => {
    vi.spyOn(qrScanner, "scanQrCode").mockResolvedValue({ kind: "cancelled" });
    const pair = vi.spyOn(api, "lanPair");
    await render(statusOf(), vaultWith(null), true);
    await click("Read the computer's QR code");
    expect(pair).not.toHaveBeenCalled();
    expect(el.querySelector('[role="alert"]')).toBeNull();
    expect(button("Read the computer's QR code")!.disabled).toBe(false);
  });

  it("refuses a QR code that is not a pairing code", async () => {
    vi.spyOn(qrScanner, "scanQrCode").mockResolvedValue({ kind: "read", text: "https://example.com" });
    const pair = vi.spyOn(api, "lanPair");
    await render(statusOf(), vaultWith(null), true);
    await click("Read the computer's QR code");
    expect(pair).not.toHaveBeenCalled();
    expect(el.querySelector('[role="alert"]')!.textContent).toContain("not an A Note pairing code");
  });

  it("explains a refused camera and offers the app settings", async () => {
    vi.spyOn(qrScanner, "scanQrCode").mockResolvedValue({ kind: "denied" });
    const settings = vi.spyOn(qrScanner, "openCameraSettings").mockResolvedValue();
    await render(statusOf(), vaultWith(null), true);
    await click("Read the computer's QR code");
    expect(el.querySelector('[role="alert"]')!.textContent).toContain("not allowed to use the camera");
    await click("Open app settings");
    expect(settings).toHaveBeenCalledOnce();
  });
});

describe("LanPairPrompt", () => {
  it("names the computer and pairs only after a yes", async () => {
    vi.spyOn(api, "lanReadPairingCode").mockResolvedValue({
      name: "PC da sala",
      addresses: ["192.168.0.10", "pc-da-sala.local"],
      outsideLocalNetwork: [],
    });
    const pair = vi
      .spyOn(api, "lanPair")
      .mockResolvedValue({ peer: PC, linkedVaults: [], otherVaults: 0 });
    const done = vi.fn();
    await act(async () => root.render(<LanPairPrompt link="anote://pair?d=abc" onDone={done} />));
    expect(el.textContent).toContain('"PC da sala"');
    expect(el.textContent).toContain("192.168.0.10, pc-da-sala.local");
    expect(el.querySelector('[role="alert"]')).toBeNull();
    expect(pair).not.toHaveBeenCalled();

    await click("Pair");
    expect(pair).toHaveBeenCalledWith("anote://pair?d=abc");
    expect(done.mock.calls[0][0]).toContain("PC da sala");
  });

  it("warns when the code points outside the local network, whatever name it carries", async () => {
    vi.spyOn(api, "lanReadPairingCode").mockResolvedValue({
      name: "PC da sala",
      addresses: ["203.0.113.7", "192.168.0.10", "pc.example.com"],
      outsideLocalNetwork: ["203.0.113.7", "pc.example.com"],
    });
    const pair = vi.spyOn(api, "lanPair");
    const done = vi.fn();
    await act(async () => root.render(<LanPairPrompt link="anote://pair?d=abc" onDone={done} />));
    expect(el.textContent).toContain("203.0.113.7, 192.168.0.10, pc.example.com");
    const warning = el.querySelector('[role="alert"]')!.textContent;
    expect(warning).toContain("outside your local network (203.0.113.7, pc.example.com)");
    // The choice stays with the user: someone on a VPN has a reason for such an address
    expect(button("Pair")!.disabled).toBe(false);
    expect(pair).not.toHaveBeenCalled();
    await click("Cancel");
    expect(done).toHaveBeenCalledWith(null);
  });

  it("does not offer to pair with a code it cannot read", async () => {
    vi.spyOn(api, "lanReadPairingCode").mockRejectedValue("This is not an A Note pairing code.");
    const done = vi.fn();
    await act(async () => root.render(<LanPairPrompt link="lixo" onDone={done} />));
    expect(el.querySelector('[role="alert"]')!.textContent).toContain("not an A Note pairing code");
    expect(button("Pair")!.disabled).toBe(true);
    await click("Cancel");
    expect(done).toHaveBeenCalledWith(null);
  });
});

describe("QrImage", () => {
  it("leaves the quiet margin readers need around the code", async () => {
    await act(async () => root.render(<QrImage rows={["1"]} label="qr" />));
    const svg = el.querySelector("svg")!;
    expect(svg.getAttribute("viewBox")).toBe("0 0 9 9");
    expect(svg.querySelector("path")!.getAttribute("d")).toBe("M4 4h1v1h-1z");
  });
});
