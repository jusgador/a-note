import type React from "react";

export type ThemePreset = "classic" | "minimal" | "modern";
export type AppLanguage = "auto" | "pt-BR" | "en";

export type NoteColorId =
  | "yellow"
  | "mint"
  | "pink"
  | "sky"
  | "lavender"
  | "peach"
  | "cream"
  | "slate";

export interface CustomColor {
  id: string;
  label: string;
  hex: string;
}

export interface AttachmentMeta {
  id: string;
  hash: string;
  filename: string;
  mimeType: string;
  size: number;
  isImage: boolean;
  createdAt: string;
}

export interface Note {
  id: string;
  title: string;
  contentHtml: string;
  plainText: string;
  color: NoteColorId | string;
  tags: string[];
  pinned: boolean;
  archived: boolean;
  deletedAt: string | null;
  attachments: AttachmentMeta[];
  createdAt: string;
  updatedAt: string;
  revision: number;
  sortOrder?: number | null;
  /** Version vector kept by the backend (saves per device). */
  edits?: Record<string, number>;
  /** When pinned / sortOrder last changed. */
  layoutAt?: string | null;
}

export type KeySlotKind =
  | "password"
  | "recoveryKey"
  | "keyfile"
  | "windowsHello"
  | "fido2Hmac";

export interface KeySlotInfo {
  id: string;
  kind: KeySlotKind;
  label: string;
  createdAt: string;
  requiresPassword: boolean;
  deviceName: string | null;
  /** FIDO2 slots: whether unlocking asks for the key's PIN. `null` on slots enrolled before
   *  the choice existed, where it depends on the key having a PIN. */
  fido2RequiresPin: boolean | null;
}

export type CloudProvider = "googleDrive" | "oneDrive";

export interface CloudSyncConfig {
  provider: CloudProvider;
  remoteFolderId: string;
  remoteFolderName: string;
  autoSync: boolean;
  syncIntervalSeconds?: number;
  syncOnSave?: boolean;
  lastSyncedAt: string | null;
  lastSyncStatus: string | null;
  /** Whether `lastSyncStatus` describes a sync that failed. */
  lastSyncFailed?: boolean;
  /** Whether this device has changes that no sync has sent yet. */
  hasUnsentChanges?: boolean;
  remoteVaultFileId: string | null;
}

/** Link of a vault to a paired computer on the local network. */
export interface LanSyncConfig {
  peerId: string;
  peerName: string;
  lastSyncedAt?: string | null;
  lastSyncStatus?: string | null;
  /** Whether `lastSyncStatus` describes a sync that failed (not finding the computer is not one). */
  lastSyncFailed?: boolean;
  /** Whether this device has changes the computer has not received yet. */
  hasUnsentChanges?: boolean;
}

export interface LanDeviceInfo {
  id: string;
  name: string;
  pairedAt: string;
}

export interface LanPeerInfo {
  id: string;
  name: string;
  address: string | null;
  pairedAt: string;
}

export interface LanStatus {
  /** Whether this device can be the computer other devices sync with. */
  canServe: boolean;
  serverEnabled: boolean;
  serverRunning: boolean;
  serverError: string | null;
  deviceName: string;
  addresses: string[];
  port: number;
  /** Devices allowed to sync with this computer. */
  devices: LanDeviceInfo[];
  /** Computers this device syncs with. */
  peers: LanPeerInfo[];
}

export interface LanPairingOffer {
  /** The pairing link, to copy when the QR code cannot be read. */
  code: string;
  /** The same link as a QR code: one string per row, "1" for a dark module. */
  qr: string[];
  expiresInSeconds: number;
}

/** What a pairing code says about the computer it is from, shown before pairing. */
export interface LanPairingPreview {
  name: string;
  /** Where the device will look for the computer: its addresses, then its network name. */
  addresses: string[];
  /** Those of them that are not on a local network. A code shown by A Note has none. */
  outsideLocalNetwork: string[];
}

export interface LanPairResult {
  peer: LanPeerInfo;
  linkedVaults: string[];
  otherVaults: number;
}

export interface LanRemoteVaultInfo {
  id: string;
  name: string;
  encrypted: boolean;
  localVaultId: string | null;
  linked: boolean;
}

export interface OAuthClientSettings {
  googleClientId: string;
  googleClientSecret: string;
  onedriveClientId: string;
}

export interface CloudAccountStatus {
  provider: CloudProvider;
  connected: boolean;
  accountEmail: string | null;
  accountName: string | null;
  hasClientId: boolean;
}

export interface CloudFolderInfo {
  /** Where the folder is: its id only means something inside this provider. */
  provider: CloudProvider;
  id: string;
  name: string;
  hasVaultFile: boolean;
  /** Id of the vault kept in the folder; absent when it has none or its file could not be read. */
  vaultId?: string | null;
}

/** A vault of this device whose cloud folder the connected account cannot reach (another
 *  account, or a new Client ID). `folder` already holds this same vault, sent by another device. */
export interface VaultToReattach {
  vaultId: string;
  vaultName: string;
  folder: CloudFolderInfo | null;
}

export interface CloudSyncReport {
  vaultId: string;
  /** `null` when the vault synced only with a computer on the local network. */
  provider: CloudProvider | null;
  mergedNotesAdded: number;
  mergedNotesUpdated: number;
  conflictsCreated: number;
  blobsUploaded: number;
  blobsDownloaded: number;
  uploadedVault: boolean;
  syncedAt: string;
  message: string;
}

export interface SyncMergeReport {
  vaultId: string;
  source: string;
  notesAdded: number;
  notesUpdated: number;
  conflictsCreated: number;
  removedNoteIds: string[];
  syncedAt: string;
}

export interface BackupManifest {
  magic: string;
  version: number;
  vaultId: string;
  vaultName: string;
  encrypted: boolean;
  createdAt: string;
  vaultSha256: string;
  blobHashes: string[];
}

export interface BackupExportReport {
  backupPath: string;
  vaultName: string;
  encrypted: boolean;
  blobCount: number;
  totalBytes: number;
  createdAt: string;
}

export interface BackupImportReport {
  summary: VaultSummary;
  blobCount: number;
  restoredPath: string;
}

export interface AuthCapabilities {
  windowsHelloAvailable: boolean;
  fido2Available: boolean;
  deviceName: string;
}

export interface VaultNotesReloadedEvent {
  vaultId: string;
  source: string;
  notesAdded: number;
  notesUpdated: number;
  notesRemoved: number;
  conflictsCreated: number;
}

export interface CloudSyncStatusEvent {
  vaultId: string;
  syncing: boolean;
}

export type PendingMainAction =
  | { kind: "openNote"; vaultId: string; noteId: string }
  | { kind: "needUnlockToast" };

export interface VaultSummary {
  id: string;
  name: string;
  path: string;
  encrypted: boolean;
  unlocked: boolean;
  existsOnDisk: boolean;
  noteCount: number | null;
  keySlotKinds: KeySlotKind[];
  keySlots?: KeySlotInfo[];
  hasLocalBiometricSlot?: boolean;
  cloudSync?: CloudSyncConfig | null;
  lanSync?: LanSyncConfig | null;
  /** Unencrypted copies of this vault the app refused, left in its folder. */
  refusedCopies?: string[];
  /** The vault was replaced by a new one with a new key and no longer takes changes. */
  retired?: boolean;
  /** Id of the vault that replaced it, when known. */
  replacedBy?: string | null;
  /**
   * Set, until the vault is locked, when unlocking found the file in the vault folder without
   * what this device had last saved, and brought it back from the device's own copy.
   */
  restoredFromOwnCopy?: { notes: number; at: string } | null;
}

/**
 * A file or folder the user picked in a dialog opened by the Rust side, which keeps the path:
 * the page hands `token` back to the command that uses it and shows `label` (the path on a
 * computer, the file's name on Android).
 */
export interface Picked {
  token: string;
  label: string;
}

/**
 * What bringing in the notes of an unencrypted copy the app refused would do, or did. Nothing
 * in the vault is ever replaced or deleted by it.
 */
export interface RefusedCopyNotes {
  fileName: string;
  /** Titles of the notes the vault does not have: they come in as they are. */
  newNotes: string[];
  /** Titles of the notes that differ from the vault's: they come in as "(Conflict)" copies. */
  changedNotes: string[];
  /** Notes the vault already has, as they are in the copy or in a later version. */
  alreadyThere: number;
  /** Attachments whose file is not in the vault folder or is not what its name says. */
  attachmentsLeftOut: number;
  /** After bringing the notes in: whether the copy, which holds them unencrypted, is gone. */
  copyDeleted?: boolean;
}

/** An attachment that could not be taken to the new vault (missing here, or damaged). */
export interface BrokenAttachment {
  noteTitle: string;
  filename: string;
}

/** Answer of `replaceVaultKey`. Without `summary`, nothing was created: `brokenAttachments`
 *  lists the attachments that stopped it. */
export interface ReplaceVaultKeyResponse {
  summary: VaultSummary | null;
  recoveryKey: string | null;
  oldVaultName: string | null;
  attachmentsCopied: number;
  brokenAttachments: BrokenAttachment[];
}

export interface CreateVaultResponse {
  summary: VaultSummary;
  recoveryKey: string | null;
}

export interface RemoveVaultReport {
  vaultId: string;
  vaultName: string;
  localFilesDeleted: number;
  localFolderRemoved: boolean;
  localKeptOtherFiles: boolean;
  cloudFilesDeleted: number;
  cloudFolderRemoved: boolean;
  cloudKeptOtherFiles: boolean;
}

export interface DockSettings {
  defaultSide: "left" | "right";
  hoverDelayMs: number;
  peekWidthPx: number;
  defaultOpacity: number;
}

export interface ShortcutConfig {
  toggleBoard: string;
  toggleBoardEnabled: boolean;
  quickNote: string;
  quickNoteEnabled: boolean;
  lockAll: string;
  lockAllEnabled: boolean;
}

export interface ShortcutActionStatus {
  action: "toggleBoard" | "quickNote" | "lockAll" | string;
  accelerator: string;
  enabled: boolean;
  registered: boolean;
  conflict: string | null;
}

export interface AppSettings {
  language: AppLanguage;
  theme: ThemePreset;
  minimizeToTray: boolean;
  hibernateInTray: boolean;
  autoLockMinutes: number;
  fontFamily: "sans" | "hand" | "mono";
  fontSize: number;
  shortcuts: ShortcutConfig;
  customColors: CustomColor[];
  dock: DockSettings;
  autostart: boolean;
  restoreStickiesOnLaunch: boolean;
  oauth: OAuthClientSettings;
}

export interface SaveSettingsResponse {
  settings: AppSettings;
  shortcutStatuses: ShortcutActionStatus[];
  autostartError: string | null;
}

export interface StickyWindowState {
  vaultId: string;
  noteId: string;
  x: number | null;
  y: number | null;
  width: number;
  height: number;
  alwaysOnTop: boolean;
  dockedEdge: "left" | "right" | null;
  dockLockedOpen: boolean;
  opacity: number;
  isOpen: boolean;
}

export interface NoteUpdatedEvent {
  vaultId: string;
  note: Note;
}

export interface NoteDeletedEvent {
  vaultId: string;
  noteId: string;
}

export const DEFAULT_SETTINGS: AppSettings = {
  language: "auto",
  theme: "classic",
  minimizeToTray: true,
  hibernateInTray: false,
  autoLockMinutes: 15,
  fontFamily: "sans",
  fontSize: 14,
  shortcuts: {
    toggleBoard: "Ctrl+Alt+A",
    toggleBoardEnabled: true,
    quickNote: "Ctrl+Alt+N",
    quickNoteEnabled: true,
    lockAll: "Ctrl+Alt+L",
    lockAllEnabled: true,
  },
  customColors: [],
  dock: {
    defaultSide: "right",
    hoverDelayMs: 180,
    peekWidthPx: 20,
    defaultOpacity: 1.0,
  },
  autostart: false,
  restoreStickiesOnLaunch: true,
  oauth: {
    googleClientId: "",
    googleClientSecret: "",
    onedriveClientId: "",
  },
};

export interface NoteColorStyle {
  id: NoteColorId;
  label: string;
  swatch: string;
  classicBg: string;
  classicBorder: string;
  classicHeader: string;
  classicText: string;
  minimalBg: string;
  minimalBorder: string;
  modernBg: string;
  modernBorder: string;
}

export const NOTE_COLORS: NoteColorStyle[] = [
  {
    id: "yellow",
    label: "Amarelo Clássico",
    swatch: "#fef08a",
    classicBg: "bg-[#fef08a]",
    classicBorder: "border-[#eab308]/60",
    classicHeader: "bg-[#fde047]/70",
    classicText: "text-[#422006]",
    minimalBg: "bg-amber-50/70",
    minimalBorder: "border-amber-200",
    modernBg: "bg-amber-400/15",
    modernBorder: "border-amber-300/25",
  },
  {
    id: "mint",
    label: "Menta",
    swatch: "#bbf7d0",
    classicBg: "bg-[#bbf7d0]",
    classicBorder: "border-[#22c55e]/50",
    classicHeader: "bg-[#86efac]/70",
    classicText: "text-[#14532d]",
    minimalBg: "bg-emerald-50/70",
    minimalBorder: "border-emerald-200",
    modernBg: "bg-emerald-400/15",
    modernBorder: "border-emerald-300/25",
  },
  {
    id: "pink",
    label: "Rosa",
    swatch: "#fecdd3",
    classicBg: "bg-[#fecdd3]",
    classicBorder: "border-[#f43f5e]/45",
    classicHeader: "bg-[#fda4af]/70",
    classicText: "text-[#881337]",
    minimalBg: "bg-rose-50/70",
    minimalBorder: "border-rose-200",
    modernBg: "bg-rose-400/15",
    modernBorder: "border-rose-300/25",
  },
  {
    id: "sky",
    label: "Azul Céu",
    swatch: "#bae6fd",
    classicBg: "bg-[#bae6fd]",
    classicBorder: "border-[#0ea5e9]/45",
    classicHeader: "bg-[#7dd3fc]/70",
    classicText: "text-[#0c4a6e]",
    minimalBg: "bg-sky-50/70",
    minimalBorder: "border-sky-200",
    modernBg: "bg-sky-400/15",
    modernBorder: "border-sky-300/25",
  },
  {
    id: "lavender",
    label: "Lavanda",
    swatch: "#ddd6fe",
    classicBg: "bg-[#ddd6fe]",
    classicBorder: "border-[#8b5cf6]/45",
    classicHeader: "bg-[#c4b5fd]/70",
    classicText: "text-[#3b0764]",
    minimalBg: "bg-violet-50/70",
    minimalBorder: "border-violet-200",
    modernBg: "bg-violet-400/15",
    modernBorder: "border-violet-300/25",
  },
  {
    id: "peach",
    label: "Pêssego",
    swatch: "#fed7aa",
    classicBg: "bg-[#fed7aa]",
    classicBorder: "border-[#f97316]/45",
    classicHeader: "bg-[#fdba74]/70",
    classicText: "text-[#7c2d12]",
    minimalBg: "bg-orange-50/70",
    minimalBorder: "border-orange-200",
    modernBg: "bg-orange-400/15",
    modernBorder: "border-orange-300/25",
  },
  {
    id: "cream",
    label: "Papel Creme",
    swatch: "#fffbeb",
    classicBg: "bg-[#fffef5]",
    classicBorder: "border-[#d6d3d1]",
    classicHeader: "bg-[#f5f5f4]",
    classicText: "text-[#292524]",
    minimalBg: "bg-white",
    minimalBorder: "border-slate-200",
    modernBg: "bg-white/10",
    modernBorder: "border-white/15",
  },
  {
    id: "slate",
    label: "Grafite",
    swatch: "#cbd5e1",
    classicBg: "bg-[#e2e8f0]",
    classicBorder: "border-[#94a3b8]/70",
    classicHeader: "bg-[#cbd5e1]/80",
    classicText: "text-[#0f172a]",
    minimalBg: "bg-slate-100",
    minimalBorder: "border-slate-300",
    modernBg: "bg-slate-500/20",
    modernBorder: "border-slate-400/25",
  },
];

export function getColorStyle(colorId: string): NoteColorStyle {
  return NOTE_COLORS.find((c) => c.id === colorId) ?? NOTE_COLORS[0];
}

function parseHexRgb(hex: string): [number, number, number] | null {
  const clean = hex.trim().replace(/^#/, "");
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ];
}

function isLightColor(r: number, g: number, b: number): boolean {
  const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  return lum > 0.58;
}

export interface ResolvedNoteAppearance {
  isCustom: boolean;
  swatch: string;
  cardClass: string;
  headerClass: string;
  cardStyle?: React.CSSProperties;
  headerStyle?: React.CSSProperties;
}

export function resolveNoteAppearance(
  colorId: string,
  customColors: CustomColor[] | undefined,
  theme: ThemePreset,
  mode: "card" | "modal" | "sticky" = "card"
): ResolvedNoteAppearance {
  const builtIn = NOTE_COLORS.find((c) => c.id === colorId);
  if (builtIn) {
    if (theme === "classic") {
      return {
        isCustom: false,
        swatch: builtIn.swatch,
        cardClass: `${builtIn.classicBg} ${builtIn.classicBorder} ${builtIn.classicText}`,
        headerClass: builtIn.classicHeader,
      };
    }
    if (theme === "minimal") {
      return {
        isCustom: false,
        swatch: builtIn.swatch,
        cardClass: `${builtIn.minimalBg} ${builtIn.minimalBorder} text-slate-900`,
        headerClass: "bg-black/[0.03]",
      };
    }
    // modern
    return {
      isCustom: false,
      swatch: builtIn.swatch,
      cardClass:
        mode === "card"
          ? `${builtIn.modernBg} ${builtIn.modernBorder} text-slate-100 backdrop-blur-md`
          : `bg-slate-900/95 ${builtIn.modernBorder} text-slate-100 backdrop-blur-xl`,
      headerClass: builtIn.modernBg,
    };
  }

  const custom = customColors?.find((c) => c.id === colorId);
  const rawHex = custom?.hex ?? (colorId.startsWith("#") ? colorId : "#fef08a");
  const rgb = parseHexRgb(rawHex) ?? [254, 240, 138];
  const [r, g, b] = rgb;
  const light = isLightColor(r, g, b);

  if (theme === "classic") {
    const dr = Math.max(0, Math.round(r * 0.88));
    const dg = Math.max(0, Math.round(g * 0.88));
    const db = Math.max(0, Math.round(b * 0.88));
    return {
      isCustom: true,
      swatch: rawHex,
      cardClass: light ? "text-[#1c1917]" : "text-slate-50",
      headerClass: "",
      cardStyle: {
        backgroundColor: rawHex,
        borderColor: `rgba(${dr}, ${dg}, ${db}, 0.72)`,
      },
      headerStyle: {
        backgroundColor: `rgba(${dr}, ${dg}, ${db}, 0.55)`,
      },
    };
  }

  if (theme === "minimal") {
    return {
      isCustom: true,
      swatch: rawHex,
      cardClass: "text-slate-900",
      headerClass: "",
      cardStyle: {
        backgroundColor: `rgba(${r}, ${g}, ${b}, 0.24)`,
        borderColor: `rgba(${r}, ${g}, ${b}, 0.55)`,
      },
      headerStyle: {
        backgroundColor: `rgba(${r}, ${g}, ${b}, 0.35)`,
      },
    };
  }

  // modern
  return {
    isCustom: true,
    swatch: rawHex,
    cardClass: "text-slate-100 backdrop-blur-xl",
    headerClass: "",
    cardStyle: {
      backgroundColor:
        mode === "card" ? `rgba(${r}, ${g}, ${b}, 0.22)` : "rgba(15, 23, 42, 0.94)",
      borderColor: `rgba(${r}, ${g}, ${b}, 0.45)`,
    },
    headerStyle: {
      backgroundColor: `rgba(${r}, ${g}, ${b}, 0.32)`,
    },
  };
}

export function applyGlobalTypography(settings: AppSettings) {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const familyMap: Record<AppSettings["fontFamily"], string> = {
    sans: '"Segoe UI", Inter, system-ui, sans-serif',
    hand: '"Segoe Print", "Comic Sans MS", cursive',
    mono: '"Cascadia Code", Consolas, monospace',
  };
  root.style.setProperty("--app-font-family", familyMap[settings.fontFamily] ?? familyMap.sans);
  const clampedSize = Math.min(22, Math.max(11, Number(settings.fontSize) || 14));
  root.style.setProperty("--app-font-size", `${clampedSize}px`);
}
