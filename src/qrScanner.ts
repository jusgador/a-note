import {
  cancel,
  checkPermissions,
  Format,
  openAppSettings,
  requestPermissions,
  scan,
} from "@tauri-apps/plugin-barcode-scanner";

/** What reading a QR code with the camera came to. */
export type QrScanResult =
  | { kind: "read"; text: string }
  | { kind: "cancelled" }
  /** The camera permission was refused; Android will not ask again by itself. */
  | { kind: "denied" };

const SCANNING_CLASS = "qr-scanning";

/** Asks for the camera unless it is already allowed. `false` when it stays refused (after a
 *  "don't ask again" Android answers at once, without asking). */
async function cameraAllowed(): Promise<boolean> {
  if ((await checkPermissions()) === "granted") return true;
  return (await requestPermissions()) === "granted";
}

/**
 * Reads one QR code with the back camera (Android). The camera is drawn behind the page, which
 * is cleared meanwhile: only what is outside `#root` (the scanner overlay) stays visible.
 */
export async function scanQrCode(): Promise<QrScanResult> {
  if (!(await cameraAllowed())) return { kind: "denied" };
  document.documentElement.classList.add(SCANNING_CLASS);
  try {
    const scanned = await scan({ windowed: true, formats: [Format.QRCode] });
    return { kind: "read", text: scanned.content };
  } catch (err) {
    if (String(err).toLowerCase().includes("cancel")) return { kind: "cancelled" };
    throw err;
  } finally {
    document.documentElement.classList.remove(SCANNING_CLASS);
  }
}

/** Stops a scan in progress; its `scanQrCode` resolves as cancelled. */
export function cancelQrScan(): Promise<void> {
  return cancel().catch(() => {});
}

export function openCameraSettings(): Promise<void> {
  return openAppSettings();
}
