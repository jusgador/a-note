import { invoke } from "@tauri-apps/api/core";

/** What reading a QR code with the camera came to. */
export type QrScanResult =
  | { kind: "read"; text: string }
  | { kind: "cancelled" }
  /** The camera permission was refused. */
  | { kind: "denied" };

/**
 * Reads one QR code with the back camera (Android): a screen of the app's own, decoding on the
 * device with zxing-cpp (src-tauri/gen/android/.../QrScanner.kt). Resolves when the user aims
 * at a code or leaves.
 */
export function scanQrCode(): Promise<QrScanResult> {
  return invoke<QrScanResult>("lan_scan_qr_code");
}

export function openCameraSettings(): Promise<void> {
  return invoke<void>("lan_open_app_settings");
}
