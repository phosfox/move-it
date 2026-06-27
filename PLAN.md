# Entwicklungsplan: Ressourceneffizienter Background-Timer mit Tauri v2

Dieses Dokument beschreibt die Architektur und Implementierungsschritte für eine plattformübergreifende (Windows & Linux) Bewegungserinnerungs-App.

## Die Kernarchitektur (Anti-Throttling)

Da moderne Betriebssysteme und Webview-Engines (WebView2 unter Windows, WebKitGTK unter Linux) Hintergrundprozesse im Leerlauf drosseln oder schlafen legen, darf die Zeitmessung niemals im Frontend (JavaScript/TypeScript) stattfinden.

- **Frontend (UI):** Dient ausschließlich der Visualisierung (Verbleibende Zeit, Einstellungen) und dem Senden von Benutzerbefehlen.
- **Backend (Rust):** Verwaltet den eigentlichen Timer in einem ungedrosselten OS-Thread und steuert die nativen APIs für Benachrichtigungen und den System-Tray.

```
                   +------------------------+
                   |   Frontend (Svelte/JS)  |
                   +------------------------+
                     | App-Commands  ^ UI-Events
                     v               |
+------------------------------------------------------------+
|                       Tauri v2 IPC                         |
+------------------------------------------------------------+
                     |               ^
                     v               | Trigger-Events
+------------------------------------------------------------+
|                     Rust Backend Core                      |
|                                                            |
|  +--------------------+          +----------------------+  |
|  |  Tokio Timer Loop  | -------->| Notification Engine  |  |
|  +--------------------+          +----------------------+  |
|                                                            |
|  +------------------------------------------------------+  |
|  | System-Tray Handler (Close-to-Tray, Custom Menus)    |  |
|  +------------------------------------------------------+  |
+------------------------------------------------------------+
```

## Phase 1: Projekt-Setup & Berechtigungen

### 1. Projekt erstellen

Erstelle das Projekt über die offizielle Tauri-CLI. Für maximale Effizienz und minimalen Overhead empfiehlt sich ein schlankes Frontend (z. B. Vanilla TS, Svelte oder SolidJS).

```bash
npm create tauri-app@latest
```

### 2. Natives Benachrichtigungs-Plugin hinzufügen

Füge das offizielle Tauri v2 Notification-Plugin hinzu:

```bash
npm run tauri add notification
```

### 3. Sicherheits-Konfiguration (Capabilities)

Tauri v2 nutzt ein striktes Berechtigungskonzept. Damit das Frontend Berechtigungen anfragen und Benachrichtigungen senden darf, muss die Konfigurationsdatei angepasst werden.

**Datei: `src-tauri/capabilities/default.json`**

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "Standardberechtigungen für den Timer",
  "windows": [
    "main"
  ],
  "permissions": [
    "core:default",
    "notification:allow-notify",
    "notification:allow-is-permission-granted",
    "notification:allow-request-permission",
    "core:window:hide",
    "core:window:show"
  ]
}
```

## Phase 2: Das Rust-Backend

Im Backend implementieren wir das "Close-to-Tray"-Verhalten, das Tray-Menü und den asynchronen Timer-Mechanismus.

### 1. Hauptstruktur und Fenster-Event-Handling

Verhindere, dass die App beendet wird, wenn der Benutzer auf das rote "X" klickt. Stattdessen wird das Fenster nur versteckt.

**Datei: `src-tauri/src/lib.rs`**

```rust
use tauri::{Manager, WindowEvent};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Fenster verstecken statt schließen
                window.hide().unwrap();
                api.prevent_close();
            }
            _ => {}
        })
        .setup(|app| {
            // Tray-Menü aufbauen
            let show = MenuItemBuilder::with_id("show", "Öffnen").build(app)?;
            let quit = MenuItemBuilder::with_id("quit", "Beenden").build(app)?;
            let menu = MenuBuilder::new(app).items(&[&show, &quit]).build()?;

            // System-Tray initialisieren
            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            window.show().unwrap();
                            window.set_focus().unwrap();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    // Linksklick toggelt das UI-Fenster
                    TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            if window.is_visible().unwrap_or(false) {
                                window.hide().unwrap();
                            } else {
                                window.show().unwrap();
                                window.set_focus().unwrap();
                            }
                        }
                    }
                    _ => {}
                })
                .build(app)?;

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Fehler beim Ausführen der Tauri-Anwendung");
}
```

## Phase 3: Das Frontend

Das Frontend ruft Backend-Befehle (Commands) auf und reagiert auf Events, um die UI im geöffneten Zustand aktuell zu halten.

### 1. Native Berechtigungen anfordern

Bevor Benachrichtigungen gesendet werden können, muss das OS um Erlaubnis gefragt werden.

**Datei: `src/main.ts` (oder entsprechende JS/TS-Datei)**

```typescript
import { 
  isPermissionGranted, 
  requestPermission, 
  sendNotification 
} from '@tauri-apps/plugin-notification';

async function setupNotifications() {
  let hasPermission = await isPermissionGranted();
  if (!hasPermission) {
    const permission = await requestPermission();
    hasPermission = permission === 'granted';
  }
  
  if (hasPermission) {
    console.log("Benachrichtigungen sind aktiv!");
  }
}

setupNotifications();
```

### 2. Kommunikation mit dem Rust-Backend

Über `invoke` starten wir Aktionen im Backend, während `listen` auf Timer-Updates (Ticks) horcht.

```typescript
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

// Timer im Backend starten (z. B. für 25 Minuten / 1500 Sekunden)
async function startTimer(durationInSeconds: number) {
  await invoke('start_background_timer', { duration: durationInSeconds });
}

// Auf Ticks aus dem Backend hören, um UI zu aktualisieren
listen('timer-tick', (event) => {
  const remainingSeconds = event.payload as number;
  updateTimerUI(remainingSeconds);
});
```

## Phase 4: Linux-Spezifikationen & Abhängigkeiten

Linux-Systeme erfordern beim Kompilieren und für die korrekte Ausführung von System-Trays zusätzliche Bibliotheken.

### 1. Build-Abhängigkeiten installieren

Vor dem ersten Kompilieren müssen die GTK- und AppIndicator-Bibliotheken auf dem Linux-Entwicklungsrechner installiert sein:

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev \
                 build-essential \
                 curl \
                 wget \
                 file \
                 libssl-dev \
                 libgtk-3-dev \
                 libayatana-appindicator3-dev \
                 librsvg2-dev
```

### 2. GNOME-Besonderheit

Die GNOME-Desktop-Umgebung (Standard bei Ubuntu/Debian) unterstützt standardmäßig keine klassischen Tray-Icons in der Statusleiste.

**Empfehlung für Benutzer:** Installation der GNOME-Shell-Erweiterung "AppIndicator and KStatusNotifierItem Support".

Ohne diese Erweiterung läuft die App zwar unsichtbar im Hintergrund und sendet Benachrichtigungen, das Tray-Icon zum manuellen Öffnen ist jedoch nicht sichtbar.

## Phase 5: Kompilierung & Verteilung

Der Build-Prozess generiert hochgradig optimierte, native Binärdateien ohne JRE- oder Browser-Overhead.

Führe im Projektverzeichnis aus:

```bash
npm run tauri build
```

**Output-Formate:**

- **Windows:** Es wird ein Installer (.msi oder .exe via NSIS) generiert. Die Dateigröße liegt üblicherweise bei ca. 5 bis 8 MB.
- **Linux:** Es wird ein distributionsunabhängiges `.AppImage` sowie ein `.deb`-Paket erzeugt.

**Arbeitssatz im Idle-Zustand:** Ungefähr 40 bis 80 MB RAM, der bei verstecktem Fenster vom Betriebssystem weiter komprimiert werden kann.
