use serde::Serialize;
use std::sync::Arc;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::Mutex;

const TRAY_ID: &str = "main";

#[derive(Clone, Serialize)]
pub struct TimerState {
    pub duration: u64,
    pub remaining: u64,
    pub is_running: bool,
    pub is_paused: bool,
}

impl Default for TimerState {
    fn default() -> Self {
        Self {
            duration: 1500,
            remaining: 1500,
            is_running: false,
            is_paused: false,
        }
    }
}

pub struct AppState {
    pub timer: Arc<Mutex<TimerState>>,
    pub task: Arc<Mutex<Option<tauri::async_runtime::JoinHandle<()>>>>,
}

fn update_tray_title(app: &tauri::AppHandle, remaining: u64, running: bool, paused: bool) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let title = if running && !paused {
            // Minuten aufrunden, damit z. B. 5:30 -> 6
            let mins = (remaining + 59) / 60;
            Some(format!("{}", mins))
        } else {
            None
        };
        let _ = tray.set_title(title);
    }
}

fn send_tauri_notification(app: &tauri::AppHandle, title: &str, body: &str) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|err| err.to_string())
}

#[cfg(target_os = "linux")]
fn send_linux_notification(title: &str, body: &str) -> Result<(), String> {
    let status = std::process::Command::new("notify-send")
        .arg("--app-name=move-it")
        .arg("--icon=move-it")
        .arg(title)
        .arg(body)
        .status()
        .map_err(|err| err.to_string())?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("notify-send exited with status {status}"))
    }
}

fn send_timer_finished_notification(app: &tauri::AppHandle) {
    let title = "Zeit aufstehen!";
    let body = "Tritt auf der Stelle oder mach eine kurze Pause.";

    #[cfg(target_os = "linux")]
    if send_linux_notification(title, body).is_ok() {
        return;
    }

    if let Err(err) = send_tauri_notification(app, title, body) {
        eprintln!("Failed to send notification: {err}");
    }
}

#[tauri::command]
async fn start_background_timer(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    duration: u64,
) -> Result<(), String> {
    // Laufenden Task abbrechen
    {
        let mut task_guard = state.task.lock().await;
        if let Some(handle) = task_guard.take() {
            handle.abort();
        }
    }

    {
        let mut timer = state.timer.lock().await;
        timer.duration = duration;
        timer.remaining = duration;
        timer.is_running = true;
        timer.is_paused = false;
    }

    let timer_clone = state.timer.clone();
    let app_clone = app.clone();

    update_tray_title(&app, duration, true, false);

    let handle = tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        interval.tick().await; // ersten direkten Tick verwerfen

        loop {
            interval.tick().await;

            let mut timer = timer_clone.lock().await;

            if !timer.is_running {
                break;
            }
            if timer.is_paused {
                continue;
            }

            if timer.remaining > 0 {
                timer.remaining -= 1;
            }

            let remaining = timer.remaining;
            let running = timer.is_running;
            let paused = timer.is_paused;
            drop(timer);

            let _ = app_clone.emit(
                "timer-tick",
                serde_json::json!({ "remaining": remaining, "is_running": running, "is_paused": paused }),
            );

            update_tray_title(&app_clone, remaining, running, paused);

            if remaining == 0 {
                send_timer_finished_notification(&app_clone);
                let _ = app_clone.emit("timer-finished", ());
                // Timer anhalten, kein automatischer Neustart
                let mut timer = timer_clone.lock().await;
                timer.is_running = false;
                break;
            }
        }
    });

    let mut task_guard = state.task.lock().await;
    *task_guard = Some(handle);

    Ok(())
}

#[tauri::command]
async fn stop_timer(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    {
        let mut task_guard = state.task.lock().await;
        if let Some(handle) = task_guard.take() {
            handle.abort();
        }
    }
    let mut timer = state.timer.lock().await;
    timer.is_running = false;
    timer.is_paused = false;
    timer.remaining = timer.duration;
    drop(timer);
    update_tray_title(&app, 0, false, false);
    Ok(())
}

#[tauri::command]
async fn pause_timer(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut timer = state.timer.lock().await;
    if timer.is_running {
        timer.is_paused = true;
        let remaining = timer.remaining;
        let running = timer.is_running;
        let paused = timer.is_paused;
        drop(timer);
        update_tray_title(&app, remaining, running, paused);
    }
    Ok(())
}

#[tauri::command]
async fn resume_timer(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut timer = state.timer.lock().await;
    if timer.is_running {
        timer.is_paused = false;
        let remaining = timer.remaining;
        let running = timer.is_running;
        let paused = timer.is_paused;
        drop(timer);
        update_tray_title(&app, remaining, running, paused);
    }
    Ok(())
}

#[tauri::command]
async fn get_timer_state(state: State<'_, AppState>) -> Result<TimerState, String> {
    let timer = state.timer.lock().await;
    Ok(timer.clone())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            timer: Arc::new(Mutex::new(TimerState::default())),
            task: Arc::new(Mutex::new(None)),
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Fenster verstecken statt schließen
                let _ = window.hide();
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
            let _tray = TrayIconBuilder::with_id(TRAY_ID)
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .tooltip("move-it")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } => {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            if window.is_visible().unwrap_or(false) {
                                let _ = window.hide();
                            } else {
                                let _ = window.show();
                                let _ = window.set_focus();
                            }
                        }
                    }
                    _ => {}
                })
                .build(app)?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_background_timer,
            stop_timer,
            pause_timer,
            resume_timer,
            get_timer_state,
        ])
        .run(tauri::generate_context!())
        .expect("Fehler beim Ausführen der Tauri-Anwendung");
}
