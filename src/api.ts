import { invoke } from "@tauri-apps/api/core";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppSettings,
  AttachmentMeta,
  AuthCapabilities,
  BackupExportReport,
  BackupImportReport,
  BackupManifest,
  CloudAccountStatus,
  CloudFolderInfo,
  CloudProvider,
  CloudSyncReport,
  CloudSyncStatusEvent,
  CreateVaultResponse,
  KeySlotInfo,
  LanPairResult,
  LanPairingOffer,
  LanPairingPreview,
  LanRemoteVaultInfo,
  LanStatus,
  Note,
  NoteDeletedEvent,
  NoteUpdatedEvent,
  PendingMainAction,
  Picked,
  RefusedCopyNotes,
  RemoveVaultReport,
  ReplaceVaultKeyResponse,
  SaveSettingsResponse,
  ShortcutActionStatus,
  StickyWindowState,
  SyncMergeReport,
  VaultNotesReloadedEvent,
  VaultSummary,
  VaultToReattach,
} from "./types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** What a file or folder is picked for; a pick only works with the commands of its purpose. */
export type PickPurpose =
  | "newVaultFolder"
  | "existingVaultFolder"
  | "restoreFolder"
  | "keyfileToRead"
  | "keyfileToSave"
  | "backupToRead"
  | "backupToSave";

/** The last part of a picked path, to show where only the name fits. */
export function pickedName(picked: Picked): string {
  return picked.label.split(/[/\\]/).filter(Boolean).pop() ?? picked.label;
}

export const api = {
  /**
   * Asks the user for a file or a folder. The system dialog is opened by the Rust side, which
   * keeps the answer: the page gets a token to hand back and a label to show, and never names
   * a path itself. `suggestedName` is only the file name offered in a "Save as" dialog.
   */
  pickPath: async (purpose: PickPurpose, suggestedName?: string): Promise<Picked | null> => {
    if (!isTauriRuntime()) return null;
    return invoke<Picked | null>("pick_path", { purpose, suggestedName: suggestedName ?? null });
  },
  isMobilePlatform: () => invoke<boolean>("is_mobile_platform").catch(() => false),
  getDefaultVaultsDir: () => invoke<string>("get_default_vaults_dir"),
  listVaults: () => invoke<VaultSummary[]>("list_vaults"),
  getActiveVaultId: () => invoke<string | null>("get_active_vault_id"),
  setActiveVaultId: (vaultId: string | null) =>
    invoke<void>("set_active_vault_id", { vaultId }),
  reportUserActivity: () => invoke<void>("report_user_activity").catch(() => {}),
  takePendingMainAction: () =>
    invoke<PendingMainAction | null>("take_pending_main_action").catch(() => null),
  createVault: (params: {
    name: string;
    /** From `pickPath("newVaultFolder")`; none for the default folder. */
    folderToken?: string | null;
    encrypted: boolean;
    password?: string | null;
    /** Encrypted with no password slot: only the recovery key, until other methods are added. */
    passwordless?: boolean;
  }) =>
    invoke<CreateVaultResponse>("create_vault", {
      name: params.name,
      folderToken: params.folderToken ?? null,
      encrypted: params.encrypted,
      password: params.password ?? null,
      passwordless: params.passwordless ?? false,
    }),
  openExistingVault: (name: string, folderToken: string) =>
    invoke<VaultSummary>("open_existing_vault", { name, folderToken }),
  removeVault: (params: {
    vaultId: string;
    deleteLocalFiles?: boolean;
    deleteCloudFiles?: boolean;
  }) =>
    invoke<RemoveVaultReport>("remove_vault", {
      vaultId: params.vaultId,
      deleteLocalFiles: params.deleteLocalFiles ?? false,
      deleteCloudFiles: params.deleteCloudFiles ?? false,
    }),
  unlockVault: (vaultId: string, secret?: string | null) =>
    invoke<VaultSummary>("unlock_vault", { vaultId, secret: secret ?? null }),
  lockVault: (vaultId: string) => invoke<void>("lock_vault", { vaultId }),
  lockAllVaults: () => invoke<void>("lock_all_vaults"),

  listNotes: (vaultId: string) => invoke<Note[]>("list_notes", { vaultId }),
  getNote: (vaultId: string, noteId: string) => invoke<Note>("get_note", { vaultId, noteId }),
  saveNote: (vaultId: string, note: Note) => invoke<Note>("save_note", { vaultId, note }),
  reorderNotes: (
    vaultId: string,
    orderedIds: string[],
    pinChange?: { noteId: string; pinned: boolean }
  ) =>
    invoke<Note[]>("reorder_notes", {
      vaultId,
      orderedIds,
      pinnedNoteId: pinChange ? pinChange.noteId : null,
      pinnedValue: pinChange ? pinChange.pinned : null,
    }),
  createQuickStickyNote: (vaultId?: string | null) =>
    invoke<Note>("create_quick_sticky_note", { vaultId: vaultId ?? null }),
  deleteNotePermanently: (vaultId: string, noteId: string) =>
    invoke<void>("delete_note_permanently", { vaultId, noteId }),
  emptyTrash: (vaultId: string) => invoke<void>("empty_trash", { vaultId }),

  saveBlob: (vaultId: string, filename: string, mimeType: string, dataB64: string) =>
    invoke<AttachmentMeta>("save_blob", { vaultId, filename, mimeType, dataB64 }),
  readBlob: (vaultId: string, hash: string) =>
    invoke<string>("read_blob", { vaultId, hash }),
  /** Android only: saves the decrypted attachment in Download and returns where it went. */
  saveAttachmentToDownloads: (vaultId: string, hash: string, filename: string, mimeType: string) =>
    invoke<string>("save_attachment_to_downloads", { vaultId, hash, filename, mimeType }),
  /** The sheet for writing by hand opened or closed: on Android the pen's side button then
   *  erases. Without the app around it (tests, a browser) there is nothing to tell. */
  setHandwritingSheetOpen: async (open: boolean) => {
    if (!isTauriRuntime()) return;
    await invoke<void>("set_handwriting_sheet_open", { open });
  },

  /** `password: null` encrypts with no password: the Recovery Key returned is then the only
   *  way in until a security key, Windows Hello or a keyfile is added. */
  enableVaultEncryption: (vaultId: string, password: string | null) =>
    invoke<string>("enable_vault_encryption", {
      vaultId,
      password,
      passwordless: password === null,
    }),
  changeVaultPassword: (vaultId: string, newPassword: string) =>
    invoke<void>("change_vault_password", { vaultId, newPassword }),
  /** New Recovery Key, to show once; the old one stops working. */
  regenerateRecoveryKey: (vaultId: string) =>
    invoke<string>("regenerate_recovery_key", { vaultId }),
  /** Replaces the key that locks the notes: a new vault with a new key takes this one's place
   *  and this one is retired. `password: null` makes the new vault without a password. */
  replaceVaultKey: (vaultId: string, password: string | null, allowMissingAttachments = false) =>
    invoke<ReplaceVaultKeyResponse>("replace_vault_key", {
      vaultId,
      password,
      passwordless: password === null,
      allowMissingAttachments,
    }),

  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<SaveSettingsResponse>("save_settings", { settings }),
  getShortcutStatuses: () => invoke<ShortcutActionStatus[]>("get_shortcut_statuses"),
  checkShortcutAvailability: (params: {
    action: string;
    accelerator: string;
    toggleBoard: string;
    quickNote: string;
    lockAll: string;
  }) => invoke<ShortcutActionStatus>("check_shortcut_availability", params),

  openStickyNote: (vaultId: string, noteId: string) =>
    invoke<StickyWindowState>("open_sticky_note", { vaultId, noteId }),
  closeStickyNote: (noteId: string) => invoke<void>("close_sticky_note", { noteId }),
  getStickyState: (noteId: string) =>
    invoke<StickyWindowState | null>("get_sticky_state", { noteId }),
  listOpenStickyIds: () => invoke<string[]>("list_open_sticky_ids"),
  updateStickyState: (stickyState: StickyWindowState, expanded?: boolean) =>
    invoke<StickyWindowState>("update_sticky_state", { stickyState, expanded }),
  setStickyDockExpanded: (noteId: string, expanded: boolean) =>
    invoke<void>("set_sticky_dock_expanded", { noteId, expanded }),
  isCursorInsideSticky: (noteId: string) =>
    invoke<boolean>("is_cursor_inside_sticky", { noteId }),
  saveStickyGeometry: (noteId: string, isCollapsed: boolean) =>
    invoke<StickyWindowState | null>("save_sticky_geometry", { noteId, isCollapsed }),
  focusMainNote: (vaultId: string, noteId: string) =>
    invoke<void>("focus_main_note", { vaultId, noteId }),

  // Phase 3: Backup (.sbackup)
  exportVaultBackup: (vaultId: string, destToken: string) =>
    invoke<BackupExportReport>("export_vault_backup", { vaultId, destToken }),
  inspectVaultBackup: (backupToken: string) =>
    invoke<BackupManifest>("inspect_vault_backup", { backupToken }),
  importVaultBackup: (params: {
    backupToken: string;
    targetFolderToken?: string | null;
    customName?: string | null;
  }) =>
    invoke<BackupImportReport>("import_vault_backup", {
      backupToken: params.backupToken,
      targetFolderToken: params.targetFolderToken ?? null,
      customName: params.customName ?? null,
    }),

  // Phase 3: Synced Folder Auto-Merge
  syncVaultFolderNow: (vaultId: string) =>
    invoke<SyncMergeReport | null>("sync_vault_folder_now", { vaultId }),
  revealRefusedCopy: (vaultId: string, fileName: string) =>
    invoke<void>("reveal_refused_copy", { vaultId, fileName }),
  previewRefusedCopy: (vaultId: string, fileName: string) =>
    invoke<RefusedCopyNotes>("preview_refused_copy", { vaultId, fileName }),
  importRefusedCopy: (vaultId: string, fileName: string) =>
    invoke<RefusedCopyNotes>("import_refused_copy", { vaultId, fileName }),

  // Phase 3: Key Slots (Keyfile, Windows Hello, FIDO2 / YubiKey)
  getAuthCapabilities: () => invoke<AuthCapabilities>("get_auth_capabilities"),
  listVaultKeySlots: (vaultId: string) =>
    invoke<KeySlotInfo[]>("list_vault_key_slots", { vaultId }),
  generateKeyfile: (destToken: string) => invoke<void>("generate_keyfile", { destToken }),
  addKeyfileSlot: (params: {
    vaultId: string;
    keyfileToken: string;
    label: string;
    passwordFor2fa?: string | null;
  }) =>
    invoke<KeySlotInfo>("add_keyfile_slot", {
      vaultId: params.vaultId,
      keyfileToken: params.keyfileToken,
      label: params.label,
      passwordFor2fa: params.passwordFor2fa ?? null,
    }),
  unlockVaultWithKeyfile: (vaultId: string, keyfileToken: string, password?: string | null) =>
    invoke<VaultSummary>("unlock_vault_with_keyfile", {
      vaultId,
      keyfileToken,
      password: password ?? null,
    }),
  enrollWindowsHelloSlot: (vaultId: string, label?: string | null) =>
    invoke<KeySlotInfo>("enroll_windows_hello_slot", { vaultId, label: label ?? null }),
  unlockVaultWithWindowsHello: (vaultId: string) =>
    invoke<VaultSummary>("unlock_vault_with_windows_hello", { vaultId }),
  enrollFido2Slot: (vaultId: string, label: string | null, requirePin: boolean) =>
    invoke<KeySlotInfo>("enroll_fido2_slot", { vaultId, label, requirePin }),
  unlockVaultWithFido2: (vaultId: string, slotIdHint?: string | null) =>
    invoke<VaultSummary>("unlock_vault_with_fido2", {
      vaultId,
      slotIdHint: slotIdHint ?? null,
    }),
  renameVaultKeySlot: (vaultId: string, slotId: string, label: string) =>
    invoke<KeySlotInfo>("rename_vault_key_slot", { vaultId, slotId, label }),
  removeVaultKeySlot: (vaultId: string, slotId: string) =>
    invoke<void>("remove_vault_key_slot", { vaultId, slotId }),

  // Phase 3: Direct Cloud OAuth Connector (Google Drive & OneDrive)
  cloudGetAccountStatuses: () => invoke<CloudAccountStatus[]>("cloud_get_account_statuses"),
  cloudConnectAccount: (provider: CloudProvider) =>
    invoke<CloudAccountStatus>("cloud_connect_account", { provider }),
  /** Resolves to whether the provider confirmed that the authorization itself was cancelled. */
  cloudDisconnectAccount: (provider: CloudProvider) =>
    invoke<boolean>("cloud_disconnect_account", { provider }),
  cloudListFolders: (provider: CloudProvider) =>
    invoke<CloudFolderInfo[]>("cloud_list_folders", { provider }),
  cloudCreateFolder: (provider: CloudProvider, folderName: string) =>
    invoke<CloudFolderInfo>("cloud_create_folder", { provider, folderName }),
  cloudLinkVault: (params: {
    vaultId: string;
    provider: CloudProvider;
    folderId: string;
    /** The user agreed to leave the cloud or folder the vault uses now. */
    replace: boolean;
  }) => invoke<VaultSummary>("cloud_link_vault", params),
  /** The vaults linked to `provider` whose folder the connected account cannot reach. */
  cloudVaultsToReattach: (provider: CloudProvider, vaultId?: string) =>
    invoke<VaultToReattach[]>("cloud_vaults_to_reattach", { provider, vaultId: vaultId ?? null }),
  /** Creates a folder named after the vault in the account and links the vault to it. */
  cloudSendVaultToNewFolder: (vaultId: string, provider: CloudProvider) =>
    invoke<VaultSummary>("cloud_send_vault_to_new_folder", { vaultId, provider }),
  cloudUpdateSyncOptions: (params: {
    vaultId: string;
    syncIntervalSeconds: number;
    syncOnSave: boolean;
  }) => invoke<VaultSummary>("cloud_update_sync_options", params),
  cloudUnlinkVault: (vaultId: string) =>
    invoke<VaultSummary>("cloud_unlink_vault", { vaultId }),
  cloudSyncVault: (vaultId: string) =>
    invoke<CloudSyncReport>("cloud_sync_vault", { vaultId }),
  cloudImportVault: (params: {
    provider: CloudProvider;
    folderId: string;
    folderName: string;
    customName?: string | null;
  }) =>
    invoke<VaultSummary>("cloud_import_vault", {
      provider: params.provider,
      folderId: params.folderId,
      folderName: params.folderName,
      customName: params.customName ?? null,
    }),

  // Local network sync with a paired computer
  lanGetStatus: () => invoke<LanStatus>("lan_get_status"),
  lanSetServerEnabled: (enabled: boolean) =>
    invoke<LanStatus>("lan_set_server_enabled", { enabled }),
  lanStartPairing: () => invoke<LanPairingOffer>("lan_start_pairing"),
  lanCancelPairing: () => invoke<void>("lan_cancel_pairing"),
  lanRemoveDevice: (deviceId: string) => invoke<LanStatus>("lan_remove_device", { deviceId }),
  /** Name of the computer a pairing code is from. */
  lanReadPairingCode: (code: string) => invoke<LanPairingPreview>("lan_read_pairing_code", { code }),
  lanPair: (code: string) => invoke<LanPairResult>("lan_pair", { code }),
  lanRemovePeer: (peerId: string) => invoke<LanStatus>("lan_remove_peer", { peerId }),
  lanListPeerVaults: (peerId: string) =>
    invoke<LanRemoteVaultInfo[]>("lan_list_peer_vaults", { peerId }),
  lanLinkVault: (vaultId: string, peerId: string) =>
    invoke<VaultSummary>("lan_link_vault", { vaultId, peerId }),
  lanUnlinkVault: (vaultId: string) => invoke<VaultSummary>("lan_unlink_vault", { vaultId }),
  lanImportVault: (params: { peerId: string; remoteVaultId: string; name: string }) =>
    invoke<VaultSummary>("lan_import_vault", params),
  /** A pairing link that opened the app (Android), handed over once. */
  lanTakePendingPairLink: () => invoke<string | null>("lan_take_pending_pair_link"),
  /** A device has just paired with this computer (payload: its name). */
  onLanDevicePaired: async (handler: (deviceName: string) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<string>("lan:device-paired", (e) => handler(e.payload));
  },

  onTrayEvent: async (
    eventName: "tray:new-note" | "tray:locked-all" | "shortcut:need-unlock",
    handler: () => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen(eventName, handler);
  },

  onNoteUpdated: async (handler: (ev: NoteUpdatedEvent) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<NoteUpdatedEvent>("note:updated", (e) => handler(e.payload));
  },

  onNoteDeleted: async (handler: (ev: NoteDeletedEvent) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<NoteDeletedEvent>("note:deleted", (e) => handler(e.payload));
  },

  onSettingsUpdated: async (handler: (settings: AppSettings) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<AppSettings>("settings:updated", (e) => handler(e.payload));
  },

  /**
   * These vaults are about to be locked: their floating sticky notes save what they still hold
   * and answer with `stickyFlushed`. The lock waits for the answers, for a short while.
   */
  onStickyFlush: async (handler: (vaultIds: string[]) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<string[]>("sticky:flush", (e) => handler(e.payload));
  },
  stickyFlushed: async (noteId: string): Promise<void> => {
    if (!isTauriRuntime()) return;
    await emit("sticky:flushed", { noteId });
  },

  onStickyStateUpdated: async (
    handler: (st: StickyWindowState) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<StickyWindowState>("sticky:state-updated", (e) => handler(e.payload));
  },

  onStickyListChanged: async (handler: () => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen("sticky:list-changed", () => handler());
  },

  onVaultLocked: async (handler: (vaultId: string) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<string>("vault:locked", (e) => handler(e.payload));
  },

  onMainOpenNote: async (
    handler: (ev: { vaultId: string; noteId: string }) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<{ vaultId: string; noteId: string }>("main:open-note", (e) =>
      handler(e.payload)
    );
  },

  onVaultNotesReloaded: async (
    handler: (ev: VaultNotesReloadedEvent) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<VaultNotesReloadedEvent>("vault:notes-reloaded", (e) =>
      handler(e.payload)
    );
  },

  onCloudSyncStatus: async (
    handler: (ev: CloudSyncStatusEvent) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<CloudSyncStatusEvent>("cloud:sync-status", (e) => handler(e.payload));
  },

  /** A cloud-linked vault now has changes that no sync has sent yet (payload: vault id). */
  onCloudUnsentChanges: async (handler: (vaultId: string) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<string>("cloud:unsent-changes", (e) => handler(e.payload));
  },
  /** The copies of a vault the app refused (`VaultSummary.refusedCopies`) changed. */
  onRefusedCopiesChanged: async (handler: (vaultId: string) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<string>("vault:refused-copies", (e) => handler(e.payload));
  },
  /** A sync brought the news that a vault was replaced on another device (payload: vault id). */
  onVaultRetired: async (handler: (vaultId: string) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return () => {};
    return listen<string>("vault:retired", (e) => handler(e.payload));
  },
};

// Simple in-memory blob data URL cache keyed by `${vaultId}:${hash}`
const blobCache = new Map<string, string>();

export async function getBlobDataUrl(
  vaultId: string,
  hash: string,
  mimeType: string
): Promise<string> {
  const key = `${vaultId}:${hash}`;
  const cached = blobCache.get(key);
  if (cached) return cached;
  const b64 = await api.readBlob(vaultId, hash);
  const url = `data:${mimeType};base64,${b64}`;
  blobCache.set(key, url);
  return url;
}

export function clearBlobCacheForVault(vaultId: string) {
  for (const key of Array.from(blobCache.keys())) {
    if (key.startsWith(`${vaultId}:`)) {
      blobCache.delete(key);
    }
  }
}

export function clearAllBlobCache() {
  blobCache.clear();
}

export function fileToBase64(file: File | Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result || "");
      const idx = result.indexOf(",");
      resolve(idx >= 0 ? result.slice(idx + 1) : result);
    };
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
