import {
  isPermissionGranted,
  requestPermission,
} from "@tauri-apps/plugin-notification";

let permissionGranted: boolean | null = null;

export async function ensureNotificationPermission(): Promise<boolean> {
  if (permissionGranted !== null) return permissionGranted;

  let granted = await isPermissionGranted();
  if (!granted) {
    const permission = await requestPermission();
    granted = permission === "granted";
  }

  permissionGranted = granted;
  return granted;
}
