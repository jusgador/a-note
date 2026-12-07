import React, { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  Camera,
  AlertTriangle,
  CheckCircle2,
  Copy,
  Download,
  Link2,
  Monitor,
  QrCode,
  RefreshCw,
  Smartphone,
  Unlink,
  Wifi,
} from "lucide-react";
import { api } from "../api";
import { cancelQrScan, openCameraSettings, scanQrCode } from "../qrScanner";
import { useI18n } from "../i18n";
import type {
  LanPairingOffer,
  LanPeerInfo,
  LanRemoteVaultInfo,
  LanStatus,
  VaultSummary,
} from "../types";
import { ConfirmBox, MessageText } from "./CloudMessages";

const SECTION_TITLE =
  "flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]";
const PLAIN_BUTTON =
  "px-3 py-1.5 rounded-lg bg-white hover:bg-stone-50 text-[#292524] border border-[#d6cfc2] text-xs font-semibold inline-flex items-center gap-1.5 disabled:opacity-45";
const MAIN_BUTTON =
  "px-3 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold inline-flex items-center gap-1.5 disabled:opacity-45";
const DANGER_LINK =
  "py-1 px-2.5 rounded-md border border-rose-200 text-rose-700 hover:bg-rose-50 text-[11px] font-semibold inline-flex items-center gap-1 disabled:opacity-45";
const CARD = "p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5 text-xs";

/** A QR code drawn from its rows of "0" and "1". Always dark on white, with the quiet margin
 *  readers need, whatever the app's theme. */
export const QrImage: React.FC<{ rows: string[]; label: string }> = ({ rows, label }) => {
  const margin = 4;
  const size = rows.length + margin * 2;
  const path = useMemo(
    () =>
      rows
        .map((row, y) =>
          [...row]
            .map((cell, x) => (cell === "1" ? `M${x + margin} ${y + margin}h1v1h-1z` : ""))
            .join("")
        )
        .join(""),
    [rows]
  );
  return (
    <svg
      role="img"
      aria-label={label}
      viewBox={`0 0 ${size} ${size}`}
      shapeRendering="crispEdges"
      className="w-56 h-56 max-w-full rounded-md border border-[#d6cfc2]"
    >
      <rect width={size} height={size} fill="#ffffff" />
      <path d={path} fill="#000000" />
    </svg>
  );
};

/** Drawn over the camera while a QR code is read: a frame to aim with and a way out. */
const QrScanOverlay: React.FC<{ onCancel: () => void }> = ({ onCancel }) => {
  const { t } = useI18n();
  // Leaving the app stops the camera
  useEffect(() => {
    const leave = () => {
      if (document.visibilityState === "hidden") onCancel();
    };
    document.addEventListener("visibilitychange", leave);
    return () => document.removeEventListener("visibilitychange", leave);
  }, [onCancel]);
  return createPortal(
    <div
      data-qr-scanning
      className="fixed inset-0 z-[90] flex flex-col items-center justify-between py-16 px-6 text-white select-none"
    >
      <p className="px-4 py-2 rounded-lg bg-black/60 text-sm font-semibold text-center">
        {t(
          "Aponte para o QR code na tela do computador",
          "Point at the QR code on the computer's screen"
        )}
      </p>
      <div
        aria-hidden
        className="w-64 h-64 max-w-[75vw] max-h-[75vw] rounded-2xl border-4 border-white/90 shadow-[0_0_0_100vmax_rgba(0,0,0,0.45)]"
      />
      <button
        type="button"
        onClick={onCancel}
        className="px-6 py-2.5 rounded-full bg-white text-[#292524] text-sm font-bold shadow-lg"
      >
        {t("Cancelar", "Cancel")}
      </button>
    </div>,
    document.body
  );
};

interface LanSyncSectionProps {
  /** On a phone the pairing code is read with the camera. */
  isMobile?: boolean;
  activeVault: VaultSummary | null;
  vaults: VaultSummary[];
  onVaultsChanged: (preferredVaultId?: string) => void;
}

type PendingConfirm =
  | { kind: "forget-peer"; peer: LanPeerInfo }
  | { kind: "remove-device"; id: string; name: string };

export const LanSyncSection: React.FC<LanSyncSectionProps> = ({
  isMobile = false,
  activeVault,
  vaults,
  onVaultsChanged,
}) => {
  const { t, locale } = useI18n();
  /** `null` until the first answer (and in a preview outside the app). */
  const [status, setStatus] = useState<LanStatus | null>(null);
  const [offer, setOffer] = useState<LanPairingOffer | null>(null);
  const [codeText, setCodeText] = useState("");
  const [remote, setRemote] = useState<{ peerId: string; vaults: LanRemoteVaultInfo[] } | null>(
    null
  );
  const [confirm, setConfirm] = useState<PendingConfirm | null>(null);
  const [scanning, setScanning] = useState(false);
  const [cameraDenied, setCameraDenied] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const feedbackRef = useRef<HTMLDivElement>(null);
  const offerOpen = useRef(false);

  const busy = busyAction !== null;
  const link = activeVault?.lanSync ?? null;

  const refresh = async () => {
    try {
      setStatus(await api.lanGetStatus());
    } catch {
      // ignore in non-tauri preview
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  useEffect(() => {
    offerOpen.current = offer !== null;
  }, [offer]);

  // The code on screen stops working when this screen goes away
  useEffect(
    () => () => {
      if (offerOpen.current) void api.lanCancelPairing().catch(() => {});
    },
    []
  );

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void api
      .onLanDevicePaired((deviceName) => {
        setOffer(null);
        setFeedback({
          kind: "ok",
          text: t(
            `"${deviceName}" foi pareado com este computador. Os cofres que já estão nos dois começam a sincronizar sozinhos.`,
            `"${deviceName}" was paired with this computer. The vaults already on both start syncing by themselves.`
          ),
        });
        void refresh();
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => unlisten?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (feedback) feedbackRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [feedback]);

  /** Runs one action at a time; `task` returns the message to show when it works. */
  const run = async (name: string, task: () => Promise<string | null>) => {
    setFeedback(null);
    setBusyAction(name);
    try {
      const text = await task();
      if (text) setFeedback({ kind: "ok", text });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const formatDate = (iso: string) => new Date(iso).toLocaleString(locale);

  // ---- This computer, for the other devices ----
  const handleToggleServer = (enabled: boolean) =>
    run("server", async () => {
      const next = await api.lanSetServerEnabled(enabled);
      setStatus(next);
      if (!enabled) setOffer(null);
      if (enabled && next.serverError) throw next.serverError;
      return enabled
        ? t(
            "Este computador agora atende os aparelhos pareados. Se o Windows perguntar, permita o A Note em redes privadas.",
            "This computer now answers its paired devices. If Windows asks, allow A Note on private networks."
          )
        : t(
            "Este computador deixou de atender outros aparelhos.",
            "This computer no longer answers other devices."
          );
    });

  const handleStartPairing = () =>
    run("offer", async () => {
      setOffer(await api.lanStartPairing());
      return null;
    });

  const handleCloseOffer = () => {
    setOffer(null);
    void api.lanCancelPairing().catch(() => {});
  };

  const handleCopyCode = () => {
    if (!offer) return;
    void navigator.clipboard.writeText(offer.code).then(() =>
      setFeedback({
        kind: "ok",
        text: t(
          "Código copiado. Ele vale por 10 minutos e para um aparelho só.",
          "Code copied. It works for 10 minutes and for one device only."
        ),
      })
    );
  };

  const removeDevice = (id: string) =>
    run("remove-device", async () => {
      setStatus(await api.lanRemoveDevice(id));
      setConfirm(null);
      return null;
    });

  // ---- The computers this device syncs with ----
  const handlePair = (code: string = codeText) =>
    run("pair", async () => {
      const result = await api.lanPair(code);
      setCodeText("");
      await refresh();
      onVaultsChanged(activeVault?.id);
      const linked = result.linkedVaults.length
        ? t(
            ` Já sincronizando: ${result.linkedVaults.join(", ")}.`,
            ` Already syncing: ${result.linkedVaults.join(", ")}.`
          )
        : "";
      const others = result.otherVaults
        ? t(
            ` O computador tem ${result.otherVaults} cofre(s) que não estão aqui: veja em "Cofres do computador".`,
            ` The computer has ${result.otherVaults} vault(s) that are not here: see "Vaults on the computer".`
          )
        : "";
      return (
        t(
          `Pareado com o computador "${result.peer.name}".`,
          `Paired with the computer "${result.peer.name}".`
        ) +
        linked +
        others
      );
    });

  const handleScan = async () => {
    setFeedback(null);
    setCameraDenied(false);
    setScanning(true);
    let result;
    try {
      result = await scanQrCode();
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
      return;
    } finally {
      setScanning(false);
    }
    if (result.kind === "denied") {
      setCameraDenied(true);
      return;
    }
    if (result.kind !== "read") return;
    const text = result.text.trim();
    if (!text.startsWith("anote://pair")) {
      setFeedback({
        kind: "err",
        text: t(
          "Este QR code não é um código de pareamento do A Note. Aponte para o QR mostrado em Rede local, no computador.",
          "This QR code is not an A Note pairing code. Point at the QR shown under Local network, on the computer."
        ),
      });
      return;
    }
    setCodeText(text);
    void handlePair(text);
  };

  const forgetPeer = (peer: LanPeerInfo) =>
    run("forget-peer", async () => {
      setStatus(await api.lanRemovePeer(peer.id));
      setConfirm(null);
      if (remote?.peerId === peer.id) setRemote(null);
      onVaultsChanged(activeVault?.id);
      return t(
        `Este aparelho não sincroniza mais com "${peer.name}". Os cofres continuam nos dois.`,
        `This device no longer syncs with "${peer.name}". The vaults stay on both.`
      );
    });

  const handleShowRemote = (peer: LanPeerInfo) =>
    run(`remote-${peer.id}`, async () => {
      setRemote({ peerId: peer.id, vaults: await api.lanListPeerVaults(peer.id) });
      return null;
    });

  const handleLink = (vault: { id: string; name: string }, peer: LanPeerInfo) =>
    run("link", async () => {
      await api.lanLinkVault(vault.id, peer.id);
      onVaultsChanged(activeVault?.id);
      if (remote?.peerId === peer.id) {
        setRemote({ peerId: peer.id, vaults: await api.lanListPeerVaults(peer.id) });
      }
      return t(
        `"${vault.name}" agora sincroniza com o computador "${peer.name}".`,
        `"${vault.name}" now syncs with the computer "${peer.name}".`
      );
    });

  const handleUnlink = () => {
    if (!activeVault || !link) return;
    const vault = activeVault;
    void run("unlink", async () => {
      await api.lanUnlinkVault(vault.id);
      onVaultsChanged(vault.id);
      if (remote) setRemote(null);
      return t(
        `"${vault.name}" não sincroniza mais com o computador "${link.peerName}". As notas continuam nos dois.`,
        `"${vault.name}" no longer syncs with the computer "${link.peerName}". The notes stay on both.`
      );
    });
  };

  const handleSyncNow = () => {
    if (!activeVault) return;
    const vault = activeVault;
    void run("sync-now", async () => {
      try {
        return (await api.cloudSyncVault(vault.id)).message;
      } finally {
        // Also after a failure: the reason is recorded in the vault's link
        onVaultsChanged(vault.id);
      }
    });
  };

  const handleImport = (vault: LanRemoteVaultInfo, peer: LanPeerInfo) =>
    run(`import-${vault.id}`, async () => {
      const summary = await api.lanImportVault({
        peerId: peer.id,
        remoteVaultId: vault.id,
        name: vault.name,
      });
      onVaultsChanged(summary.id);
      setRemote({ peerId: peer.id, vaults: await api.lanListPeerVaults(peer.id) });
      return t(
        `Cofre "${summary.name}" trazido do computador "${peer.name}". Ele continua sincronizando com ele.`,
        `Vault "${summary.name}" brought from the computer "${peer.name}". It keeps syncing with it.`
      );
    });

  const renderLinkState = () => {
    if (!link) return null;
    const failed = Boolean(link.lastSyncFailed);
    const synced = !failed && Boolean(link.lastSyncedAt);
    return (
      <div
        data-lan-state={failed ? "failed" : synced ? "ok" : "never"}
        className={`p-3 rounded-lg border space-y-1.5 ${
          failed
            ? "bg-rose-50 border-rose-300 text-rose-900"
            : synced
            ? "bg-emerald-50/70 border-emerald-300 text-emerald-950"
            : "bg-stone-50 border-[#d6cfc2] text-[#292524]"
        }`}
      >
        <div className="flex items-center gap-2 font-bold flex-wrap">
          {failed ? (
            <AlertTriangle className="w-4 h-4 text-rose-600 shrink-0" />
          ) : (
            <CheckCircle2
              className={`w-4 h-4 shrink-0 ${synced ? "text-emerald-600" : "text-stone-400"}`}
            />
          )}
          {t(
            `"${activeVault?.name}" sincroniza com este computador`,
            `"${activeVault?.name}" syncs with this computer`
          )}
        </div>
        {link.lastSyncStatus ? (
          <MessageText text={link.lastSyncStatus} />
        ) : (
          <p>{t("Ainda não sincronizou com ele.", "It has not synced with it yet.")}</p>
        )}
        {link.lastSyncedAt && (
          <p className="text-[11px] opacity-80">
            {t("Última vez que deu certo: ", "Last time it worked: ")}
            {formatDate(link.lastSyncedAt)}
          </p>
        )}
        {link.hasUnsentChanges && (
          <p data-unsent-changes className="font-bold text-amber-800">
            {t(
              "Há alterações só neste aparelho, ainda não recebidas pelo computador.",
              "Some changes are only on this device, not yet received by the computer."
            )}
          </p>
        )}
        <div className="flex flex-wrap gap-2 pt-0.5">
          <button
            type="button"
            disabled={busy || !activeVault?.unlocked}
            onClick={handleSyncNow}
            className={MAIN_BUTTON}
          >
            <RefreshCw
              className={`w-3.5 h-3.5 ${busyAction === "sync-now" ? "animate-spin" : ""}`}
            />
            {busyAction === "sync-now"
              ? t("Sincronizando...", "Syncing...")
              : t("Sincronizar agora", "Sync now")}
          </button>
          <button type="button" disabled={busy} onClick={handleUnlink} className={PLAIN_BUTTON}>
            <Unlink className="w-3.5 h-3.5" />
            {t("Deixar de sincronizar com ele", "Stop syncing with it")}
          </button>
        </div>
      </div>
    );
  };

  const renderPeer = (peer: LanPeerInfo) => {
    const linkedHere = vaults.filter((v) => v.lanSync?.peerId === peer.id).map((v) => v.name);
    const isActiveLink = link?.peerId === peer.id;
    const shown = remote?.peerId === peer.id ? remote.vaults : null;
    return (
      <div key={peer.id} data-lan-peer={peer.id} className={CARD}>
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <span className="flex items-center gap-2 font-bold text-[#292524]">
            <Monitor className="w-4 h-4 text-[#57534e]" />
            {peer.name}
          </span>
          <span className="text-[11px] text-[#57534e]">
            {peer.address ? `${peer.address} · ` : ""}
            {t("pareado em ", "paired on ")}
            {formatDate(peer.pairedAt)}
          </span>
        </div>
        <p className="text-[11px] text-[#57534e]">
          {linkedHere.length
            ? t(
                `Cofres que sincronizam com ele: ${linkedHere.join(", ")}`,
                `Vaults that sync with it: ${linkedHere.join(", ")}`
              )
            : t("Nenhum cofre sincroniza com ele ainda.", "No vault syncs with it yet.")}
        </p>

        {isActiveLink && renderLinkState()}
        {activeVault && !link && (
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleLink(activeVault, peer)}
            className={MAIN_BUTTON}
          >
            <Link2 className="w-3.5 h-3.5" />
            {t(
              `Sincronizar "${activeVault.name}" com este computador`,
              `Sync "${activeVault.name}" with this computer`
            )}
          </button>
        )}

        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleShowRemote(peer)}
            className={PLAIN_BUTTON}
          >
            <Download className="w-3.5 h-3.5" />
            {busyAction === `remote-${peer.id}`
              ? t("Procurando o computador...", "Looking for the computer...")
              : t("Cofres do computador", "Vaults on the computer")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => setConfirm({ kind: "forget-peer", peer })}
            className={DANGER_LINK}
          >
            <Unlink className="w-3 h-3" />
            {t("Esquecer este computador", "Forget this computer")}
          </button>
        </div>

        {shown && (
          <ul className="divide-y divide-[#e5dfd3] border border-[#e5dfd3] rounded-md">
            {shown.length === 0 && (
              <li className="p-2 text-[#57534e]">
                {t("O computador não tem cofres.", "The computer has no vaults.")}
              </li>
            )}
            {shown.map((vault) => {
              const local = vaults.find((v) => v.id === vault.localVaultId);
              return (
                <li
                  key={vault.id}
                  className="p-2 flex items-center justify-between gap-2 flex-wrap"
                >
                  <span className="font-semibold">{vault.name}</span>
                  {vault.linked ? (
                    <span className="text-emerald-700 font-semibold">
                      {t("Sincronizando com este aparelho", "Syncing with this device")}
                    </span>
                  ) : local ? (
                    <button
                      type="button"
                      disabled={busy || Boolean(local.lanSync)}
                      onClick={() => void handleLink(local, peer)}
                      className={PLAIN_BUTTON}
                    >
                      <Link2 className="w-3.5 h-3.5" />
                      {t("Já está aqui: sincronizar", "Already here: sync")}
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleImport(vault, peer)}
                      className={PLAIN_BUTTON}
                    >
                      <Download className="w-3.5 h-3.5" />
                      {busyAction === `import-${vault.id}`
                        ? t("Trazendo...", "Bringing...")
                        : t("Trazer para este aparelho", "Bring to this device")}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    );
  };

  return (
    <section className="space-y-2.5 pt-3 border-t border-[#e5dfd3]">
      <h3 className={SECTION_TITLE}>
        <Wifi className="w-4 h-4 text-amber-700" />
        {t("Rede local (sem nuvem)", "Local network (no cloud)")}
      </h3>
      <p className="text-[11px] text-[#57534e]">
        {t(
          "Sincroniza direto com um computador que esteja com o A Note aberto na mesma rede, sem passar pela internet. Funciona sozinha ou junto com a nuvem.",
          "Syncs directly with a computer that has A Note open on the same network, without going through the internet. It works on its own or together with the cloud."
        )}
      </p>

      {feedback && (
        <div
          ref={feedbackRef}
          role={feedback.kind === "err" ? "alert" : "status"}
          className={`p-3 rounded-lg text-xs border ${
            feedback.kind === "ok"
              ? "bg-emerald-50 border-emerald-200 text-emerald-900"
              : "bg-rose-50 border-rose-200 text-rose-800"
          }`}
        >
          <MessageText text={feedback.text} />
        </div>
      )}

      {status?.canServe && (
        <div className={CARD}>
          <label className="flex items-start gap-2 font-bold text-[#292524] cursor-pointer">
            <input
              type="checkbox"
              className="mt-0.5"
              checked={status.serverEnabled}
              disabled={busy}
              onChange={(e) => void handleToggleServer(e.target.checked)}
            />
            <span>
              {t(
                "Deixar meus outros aparelhos sincronizarem com este computador",
                "Let my other devices sync with this computer"
              )}
            </span>
          </label>
          {status.serverEnabled && status.serverError && (
            <div role="alert" className="p-2 rounded-md bg-rose-50 border border-rose-200 text-rose-800">
              <MessageText text={status.serverError} />
            </div>
          )}
          {status.serverRunning && (
            <>
              <p className="text-[11px] text-[#57534e]">
                {t(
                  `Atendendo como "${status.deviceName}"${
                    status.addresses.length ? ` em ${status.addresses.join(", ")}` : ""
                  }, porta ${status.port}. Só enquanto o A Note estiver aberto (pode ficar na bandeja).`,
                  `Answering as "${status.deviceName}"${
                    status.addresses.length ? ` at ${status.addresses.join(", ")}` : ""
                  }, port ${status.port}. Only while A Note is open (it can stay in the tray).`
                )}
              </p>
              {!offer && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleStartPairing()}
                  className={MAIN_BUTTON}
                >
                  <QrCode className="w-3.5 h-3.5" />
                  {t("Parear um aparelho", "Pair a device")}
                </button>
              )}
              {offer && (
                <div
                  data-lan-offer
                  className="p-3 rounded-lg bg-amber-50 border border-amber-400 space-y-2 text-[#422006]"
                >
                  <p className="font-bold">
                    {t(
                      "No outro aparelho, com o A Note instalado:",
                      "On the other device, with A Note installed:"
                    )}
                  </p>
                  <div className="flex flex-wrap gap-3 items-start">
                    <QrImage
                      rows={offer.qr}
                      label={t("QR code de pareamento", "Pairing QR code")}
                    />
                    <ol className="list-decimal pl-4 space-y-1 flex-1 min-w-[12rem] leading-relaxed">
                      <li>
                        {t(
                          "Conecte-o à mesma rede (Wi-Fi) deste computador.",
                          "Connect it to the same network (Wi-Fi) as this computer."
                        )}
                      </li>
                      <li>
                        {t(
                          'No A Note do celular, em Nuvem & Backup > Rede local, toque em "Ler QR code do computador" e aponte para este QR.',
                          'In A Note on the phone, under Cloud & Backup > Local network, tap "Read the computer\'s QR code" and point at this QR.'
                        )}
                      </li>
                      <li>
                        {t(
                          "Sem câmera, copie o código abaixo, leve-o até o aparelho e cole no mesmo lugar.",
                          "Without a camera, copy the code below, take it to the device and paste it in the same place."
                        )}
                      </li>
                    </ol>
                  </div>
                  <p className="text-[11px]">
                    {t(
                      "O código vale por 10 minutos e para um aparelho só. Quem o tiver nesse tempo pode parear: não o publique.",
                      "The code works for 10 minutes and for one device only. Whoever has it in that time can pair: do not publish it."
                    )}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    <button type="button" onClick={handleCopyCode} className={PLAIN_BUTTON}>
                      <Copy className="w-3.5 h-3.5" />
                      {t("Copiar código", "Copy code")}
                    </button>
                    <button type="button" onClick={handleCloseOffer} className={PLAIN_BUTTON}>
                      {t("Fechar", "Close")}
                    </button>
                  </div>
                </div>
              )}
            </>
          )}
          {status.devices.length > 0 && (
            <ul className="space-y-1">
              {status.devices.map((device) => (
                <li
                  key={device.id}
                  data-lan-device={device.id}
                  className="flex items-center justify-between gap-2 flex-wrap"
                >
                  <span className="flex items-center gap-1.5">
                    <Smartphone className="w-3.5 h-3.5 text-[#57534e]" />
                    <span className="font-semibold">{device.name}</span>
                    <span className="text-[11px] text-[#57534e]">
                      {t("pareado em ", "paired on ")}
                      {formatDate(device.pairedAt)}
                    </span>
                  </span>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      setConfirm({ kind: "remove-device", id: device.id, name: device.name })
                    }
                    className={DANGER_LINK}
                  >
                    {t("Remover", "Remove")}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      {confirm?.kind === "remove-device" && (
        <ConfirmBox
          title={t(
            `Deixar de aceitar "${confirm.name}" neste computador?`,
            `Stop accepting "${confirm.name}" on this computer?`
          )}
          confirmLabel={t("Remover aparelho", "Remove device")}
          busy={busy}
          onConfirm={() => void removeDevice(confirm.id)}
          onCancel={() => setConfirm(null)}
        >
          <p>
            {t(
              "Ele para de sincronizar com este computador na hora. As notas que já estão nele continuam lá.",
              "It stops syncing with this computer at once. The notes already on it stay there."
            )}
          </p>
        </ConfirmBox>
      )}

      {status?.peers.map(renderPeer)}

      {confirm?.kind === "forget-peer" && (
        <ConfirmBox
          title={t(
            `Esquecer o computador "${confirm.peer.name}"?`,
            `Forget the computer "${confirm.peer.name}"?`
          )}
          confirmLabel={t("Esquecer computador", "Forget computer")}
          busy={busy}
          onConfirm={() => void forgetPeer(confirm.peer)}
          onCancel={() => setConfirm(null)}
        >
          <p>
            {t(
              "Os cofres deste aparelho param de sincronizar com ele e continuam aqui. Para voltar, pareie de novo.",
              "This device's vaults stop syncing with it and stay here. To go back, pair again."
            )}
          </p>
        </ConfirmBox>
      )}

      {status && (
        <div className={CARD}>
          <div className="flex items-center gap-2 font-bold text-[#292524]">
            <Link2 className="w-4 h-4 text-[#57534e]" />
            {t("Parear com um computador", "Pair with a computer")}
          </div>
          <p className="text-[#57534e]">
            {t(
              isMobile
                ? 'No computador, abra Configurações > Nuvem & Backup > Rede local e clique em "Parear um aparelho". Depois toque em "Ler QR code do computador", ou cole aqui o código mostrado lá.'
                : 'No computador, abra Configurações > Nuvem & Backup > Rede local e clique em "Parear um aparelho". Depois cole aqui o código mostrado lá.',
              isMobile
                ? 'On the computer, open Settings > Cloud & Backup > Local network and click "Pair a device". Then tap "Read the computer\'s QR code", or paste here the code shown there.'
                : 'On the computer, open Settings > Cloud & Backup > Local network and click "Pair a device". Then paste here the code shown there.'
            )}
          </p>
          {isMobile && (
            <button
              type="button"
              disabled={busy || scanning}
              onClick={() => void handleScan()}
              className={MAIN_BUTTON}
            >
              <Camera className="w-3.5 h-3.5" />
              {t("Ler QR code do computador", "Read the computer's QR code")}
            </button>
          )}
          {cameraDenied && (
            <div role="alert" className="p-2 rounded-md bg-rose-50 border border-rose-200 text-rose-800 space-y-1.5">
              <p>
                {t(
                  "O A Note não tem permissão para usar a câmera. Libere-a nas configurações do app, ou cole o código abaixo.",
                  "A Note is not allowed to use the camera. Allow it in the app's settings, or paste the code below."
                )}
              </p>
              <button
                type="button"
                onClick={() => void openCameraSettings().catch(() => {})}
                className={PLAIN_BUTTON}
              >
                {t("Abrir configurações do app", "Open app settings")}
              </button>
            </div>
          )}
          <textarea
            value={codeText}
            onChange={(e) => setCodeText(e.target.value)}
            rows={2}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            aria-label={t("Código de pareamento", "Pairing code")}
            placeholder="anote://pair?d=..."
            className="w-full px-2 py-1.5 rounded-md border border-[#d6cfc2] bg-white font-mono text-[11px] break-all"
          />
          <button
            type="button"
            disabled={busy || !codeText.trim()}
            onClick={() => void handlePair()}
            className={MAIN_BUTTON}
          >
            <Link2 className="w-3.5 h-3.5" />
            {busyAction === "pair" ? t("Pareando...", "Pairing...") : t("Parear", "Pair")}
          </button>
        </div>
      )}
      {scanning && <QrScanOverlay onCancel={() => void cancelQrScan()} />}
    </section>
  );
};

/** Asks before pairing with the computer of a link that opened the app, then pairs. */
export const LanPairPrompt: React.FC<{
  link: string;
  onDone: (message: string | null) => void;
}> = ({ link, onDone }) => {
  const { t } = useI18n();
  const [computer, setComputer] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api
      .lanReadPairingCode(link)
      .then(setComputer)
      .catch((err) => setError(String(err)));
  }, [link]);

  const pair = async () => {
    setBusy(true);
    setError(null);
    try {
      const result = await api.lanPair(link);
      const linked = result.linkedVaults.length
        ? t(
            ` Já sincronizando: ${result.linkedVaults.join(", ")}.`,
            ` Already syncing: ${result.linkedVaults.join(", ")}.`
          )
        : t(
            " Para trazer os cofres dele, abra Configurações > Nuvem & Backup > Rede local.",
            " To bring its vaults, open Settings > Cloud & Backup > Local network."
          );
      onDone(
        t(
          `Pareado com o computador "${result.peer.name}".`,
          `Paired with the computer "${result.peer.name}".`
        ) + linked
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-[80] bg-black/40 flex items-center justify-center p-4">
      <div
        role="alertdialog"
        aria-label={t("Parear com um computador", "Pair with a computer")}
        className="w-full max-w-sm rounded-xl bg-[#fffdf7] border border-[#d6cfc2] shadow-xl p-4 space-y-3 text-sm text-[#292524]"
      >
        <p className="flex items-center gap-2 font-bold">
          <Wifi className="w-4 h-4 text-amber-700" />
          {computer
            ? t(`Parear com o computador "${computer}"?`, `Pair with the computer "${computer}"?`)
            : t("Parear com um computador", "Pair with a computer")}
        </p>
        <p className="text-xs text-[#57534e]">
          {t(
            "Os cofres que já estão nos dois passam a sincronizar pela rede local. Só continue se foi você quem abriu este código no seu computador.",
            "The vaults already on both start syncing over the local network. Only continue if you were the one who opened this code on your computer."
          )}
        </p>
        {error && (
          <div role="alert" className="p-2 rounded-md bg-rose-50 border border-rose-200 text-xs text-rose-800">
            <MessageText text={error} />
          </div>
        )}
        <div className="flex flex-wrap gap-2 justify-end">
          <button type="button" disabled={busy} onClick={() => onDone(null)} className={PLAIN_BUTTON}>
            {t("Cancelar", "Cancel")}
          </button>
          <button
            type="button"
            disabled={busy || !computer}
            onClick={() => void pair()}
            className={MAIN_BUTTON}
          >
            {busy ? t("Pareando...", "Pairing...") : t("Parear", "Pair")}
          </button>
        </div>
      </div>
    </div>
  );
};
