mod config;
mod dimmer;

use config::{load_config, save_config, ZenConfig};
use dimmer::{
    get_config as engine_get_config, get_status as engine_get_status, list_running_apps,
    shutdown, start_engine, toggle_enabled as engine_toggle_enabled, update_config, RunningAppInfo,
    RuntimeStatus,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};

#[tauri::command]
fn get_config() -> ZenConfig {
    engine_get_config()
}

fn sync_startup_registry(enabled: bool) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let exe_str = exe.display().to_string();
                let value = format!("{} --minimized", exe_str);
                let _ = Command::new("reg")
                    .args(["add", RUN_KEY, "/v", "ZenFocus", "/t", "REG_SZ", "/d", &value, "/f"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
        } else {
            let _ = Command::new("reg")
                .args(["delete", RUN_KEY, "/v", "ZenFocus", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }
}

#[tauri::command]
fn set_config(app: AppHandle, config: ZenConfig) -> Result<ZenConfig, String> {
    save_config(&config)?;
    sync_startup_registry(config.start_on_boot);
    update_config(config.clone());
    let _ = app.emit("zenfocus://config", &config);
    Ok(config)
}

#[tauri::command]
fn toggle_enabled(app: AppHandle) -> ZenConfig {
    let cfg = engine_toggle_enabled();
    let _ = app.emit("zenfocus://config", &cfg);
    cfg
}

#[tauri::command]
fn get_status() -> RuntimeStatus {
    engine_get_status()
}

#[tauri::command]
fn get_running_apps() -> Vec<RunningAppInfo> {
    list_running_apps()
}

#[tauri::command]
fn hide_to_tray(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .setup(|app| {
            let initial_cfg = load_config();
            sync_startup_registry(initial_cfg.start_on_boot);
            start_engine(app.handle().clone(), initial_cfg);

            let start_minimized = std::env::args().any(|arg| arg == "--minimized");
            if let Some(win) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                {
                    let _ = window_vibrancy::apply_acrylic(&win, Some((10, 12, 18, 155)));
                }
                if start_minimized {
                    let _ = win.hide();
                }
            }

            let toggle_i = MenuItem::with_id(
                app,
                "toggle",
                "Toggle ZenFocus (Win+Shift+Z)",
                true,
                None::<&str>,
            )?;
            let show_i = MenuItem::with_id(app, "show", "Open Settings", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit ZenFocus", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle_i, &show_i, &quit_i])?;

            let mut tray_builder = TrayIconBuilder::with_id("zenfocus-tray")
                .menu(&menu)
                .tooltip("ZenFocus — Target Mode")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "toggle" => {
                        let cfg = engine_toggle_enabled();
                        let _ = app.emit("zenfocus://config", &cfg);
                    }
                    "show" => {
                        show_main_window(app);
                    }
                    "quit" => {
                        shutdown();
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _ = tray_builder.build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            set_config,
            toggle_enabled,
            get_status,
            get_running_apps,
            hide_to_tray,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ZenFocus");
}
