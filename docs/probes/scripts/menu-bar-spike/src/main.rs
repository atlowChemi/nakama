//! SHL-P1 throwaway spike: menu bar mode, Dock policy, login item and notifications.
//!
//! Not product code. `SPIKE_SELFTEST=1` runs a scripted pass and logs what it observed;
//! otherwise the window's buttons drive the same calls by hand (see ../README.md).

mod mac;

use std::process::Command;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    ActivationPolicy, AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_notification::NotificationExt;

static START: OnceLock<Instant> = OnceLock::new();

macro_rules! log {
    ($($t:tt)*) => {
        crate::write_log(&format!(
            "[spike {:>7.3}s] {}",
            crate::START.get().map_or(0.0, |s| s.elapsed().as_secs_f64()),
            format!($($t)*)
        ))
    };
}
pub(crate) use log;

/// Logs to stderr and appends to `$TMPDIR/menu-bar-spike.log`, which a login item launch
/// (no terminal attached) leaves behind for the user to read.
fn write_log(line: &str) {
    use std::io::Write;
    eprintln!("{line}");
    let path = std::env::temp_dir().join("menu-bar-spike.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "pid {} {line}", std::process::id());
    }
}

/// How the Dock icon follows the window: `policy` (NSApp activation policy, the default),
/// `dock` (Tauri's `set_dock_visibility`, TransformProcessType underneath) or `none`.
fn dock_mode() -> String {
    std::env::var("SPIKE_DOCK_MODE").unwrap_or_else(|_| "policy".into())
}

/// A 36×36 px (18 pt @2x) template image drawn in code: a ring with a dot, black on clear.
fn template_icon() -> Image<'static> {
    const N: u32 = 36;
    let mut rgba = vec![0u8; (N * N * 4) as usize];
    let c = (N as f32 - 1.0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            if (13.0..=16.5).contains(&d) || d <= 6.0 {
                rgba[((y * N + x) * 4 + 3) as usize] = 255;
            }
        }
    }
    Image::new_owned(rgba, N, N)
}

/// `regular` (Tauri's default), `accessory` (set before run) or `accessory-in-setup`.
fn initial_policy() -> String {
    std::env::var("SPIKE_INITIAL_POLICY").unwrap_or_else(|_| "regular".into())
}

fn set_count(app: &AppHandle, n: u32) {
    if let Some(tray) = app.tray_by_id("main") {
        let title = (n > 0).then(|| n.to_string());
        let _ = tray.set_title(title.as_deref());
        let _ = tray.set_tooltip(Some(format!("{n} need you")));
        log!("tray count -> {n} (title {:?})", title);
    }
}

fn open_main(app: &AppHandle) {
    match dock_mode().as_str() {
        "policy" => {
            let _ = app.set_activation_policy(ActivationPolicy::Regular);
        }
        "dock" => {
            let _ = app.set_dock_visibility(true);
        }
        _ => {}
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    log!("open_main (mode {})", dock_mode());
}

fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    match dock_mode().as_str() {
        "policy" => {
            let _ = app.set_activation_policy(ActivationPolicy::Accessory);
        }
        "dock" => {
            let _ = app.set_dock_visibility(false);
        }
        _ => {}
    }
    log!("hide_main (mode {})", dock_mode());
}

fn toggle_popover(app: &AppHandle, rect: tauri::Rect) {
    let Some(pop) = app.get_webview_window("popover") else {
        return;
    };
    if pop.is_visible().unwrap_or(false) {
        let _ = pop.hide();
        return;
    }
    let scale = pop.scale_factor().unwrap_or(2.0);
    let p = rect.position.to_physical::<f64>(scale);
    let s = rect.size.to_physical::<f64>(scale);
    let w = pop
        .outer_size()
        .map(|z| f64::from(z.width))
        .unwrap_or(640.0);
    let x = p.x + s.width / 2.0 - w / 2.0;
    let y = p.y + s.height + 4.0;
    let _ = pop.set_position(PhysicalPosition::new(x, y));
    let _ = pop.show();
    let _ = pop.set_focus();
    log!("popover shown at {x:.0},{y:.0} (tray rect {p:?} {s:?})");
}

/// What macOS reports about this process: activation policy, Launch Services type, front app.
fn status(app: &AppHandle) -> Value {
    let (tx, rx) = mpsc::channel();
    let _ = app.run_on_main_thread(move || {
        let _ = tx.send(mac::activation_policy());
    });
    let policy = rx.recv_timeout(Duration::from_secs(2)).unwrap_or("timeout");
    let pid = std::process::id();
    let ls_type = sh(&format!("lsappinfo info -only ApplicationType {pid}"));
    let front = sh("lsappinfo info -only pid $(lsappinfo front)");
    let visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let (bundle_id, bundle_path) = mac::bundle_info();
    json!({
        "pid": pid,
        "activationPolicy": policy,
        "lsApplicationType": ls_type,
        "frontmostIsMe": front.contains(&format!("={pid}")),
        "mainVisible": visible,
        "bundleId": bundle_id,
        "bundlePath": bundle_path,
        "isDev": tauri::is_dev(),
        "dockMode": dock_mode(),
    })
}

fn sh(cmd: &str) -> String {
    Command::new("/bin/sh")
        .args(["-c", cmd])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

// ---- commands the window calls -------------------------------------------------------------

#[tauri::command]
fn cmd_status(app: AppHandle) -> Value {
    status(&app)
}

#[tauri::command]
fn cmd_set_count(app: AppHandle, n: u32) {
    set_count(&app, n);
}

#[tauri::command]
fn cmd_policy(app: AppHandle, policy: String) -> Result<(), String> {
    let p = match policy.as_str() {
        "regular" => ActivationPolicy::Regular,
        "accessory" => ActivationPolicy::Accessory,
        "prohibited" => ActivationPolicy::Prohibited,
        _ => return Err("unknown policy".into()),
    };
    log!("set_activation_policy({policy})");
    app.set_activation_policy(p).map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_dock(app: AppHandle, visible: bool) -> Result<(), String> {
    log!("set_dock_visibility({visible})");
    app.set_dock_visibility(visible).map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_hide(app: AppHandle) {
    hide_main(&app);
}

#[tauri::command]
fn cmd_quit(app: AppHandle) {
    log!("quit requested from window");
    app.exit(0);
}

#[tauri::command]
fn cmd_autostart(app: AppHandle, action: String) -> Result<Value, String> {
    let al = app.autolaunch();
    let r = match action.as_str() {
        "enable" => al.enable().map(|()| json!("enabled")),
        "disable" => al.disable().map(|()| json!("disabled")),
        _ => al.is_enabled().map(|b| json!(b)),
    }
    .map_err(|e| e.to_string());
    log!("autostart plugin {action}: {r:?}");
    r
}

#[tauri::command]
fn cmd_smapp(action: String) -> Value {
    let r = mac::smapp(&action);
    log!("SMAppService {action}: {r}");
    r
}

#[tauri::command]
fn cmd_notify_plugin(app: AppHandle, session: String) -> Result<(), String> {
    log!("plugin notification for {session}");
    app.notification()
        .builder()
        .title("Session needs you")
        .body(format!("{session} asks to run a command"))
        .show()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_un(action: String, session: Option<String>) -> Value {
    let r = mac::un(&action, session.as_deref().unwrap_or("session-a"));
    log!("UN {action}: {r}");
    r
}

// ---- self test -------------------------------------------------------------------------------

fn shot(app: &AppHandle, name: &str) {
    let Ok(dir) = std::env::var("SPIKE_SHOT_DIR") else {
        return;
    };
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    let Ok(Some(rect)) = tray.rect() else {
        log!("tray rect unavailable");
        return;
    };
    // tray.rect() is physical pixels; screencapture -R takes points.
    let phys = rect.position.to_physical::<f64>(1.0);
    let scale = app
        .monitor_from_point(phys.x, phys.y)
        .ok()
        .flatten()
        .map_or(1.0, |m| m.scale_factor());
    let p = rect.position.to_logical::<f64>(scale);
    let s = rect.size.to_logical::<f64>(scale);
    let region = format!("{:.0},{:.0},{:.0},{:.0}", p.x, p.y, s.width, s.height);
    let out = format!("{dir}/{name}.png");
    let ok = Command::new("screencapture")
        .args(["-x", "-R", &region, &out])
        .status()
        .map(|s| s.success());
    log!("screenshot {name} region {region} (tray rect {rect:?}) -> {ok:?}");
}

fn shot_window(label: &str, name: &str, app: &AppHandle) {
    let Ok(dir) = std::env::var("SPIKE_SHOT_DIR") else {
        return;
    };
    let Some(w) = app.get_webview_window(label) else {
        return;
    };
    let Ok(ptr) = w.ns_window() else { return };
    let (tx, rx) = mpsc::channel();
    let ptr = ptr as usize;
    let _ = app.run_on_main_thread(move || {
        let _ = tx.send(mac::window_number(ptr as *mut std::ffi::c_void));
    });
    let Ok(id) = rx.recv_timeout(Duration::from_secs(2)) else {
        return;
    };
    let out = format!("{dir}/{name}.png");
    let ok = Command::new("screencapture")
        .args(["-x", "-o", &format!("-l{id}"), &out])
        .status()
        .map(|s| s.success());
    log!("screenshot {name} window {id} -> {ok:?}");
}

fn on_main(app: &AppHandle, f: fn(&AppHandle)) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || f(&h));
}

fn selftest(app: AppHandle) {
    let step = |label: &str| {
        thread::sleep(Duration::from_millis(1500));
        log!("STATUS {label}: {}", status(&app));
    };
    step("after launch");

    for n in [3, 12, 0] {
        set_count(&app, n);
        thread::sleep(Duration::from_millis(600));
        shot(&app, &format!("tray-count-{n}"));
    }

    // Close through the window's close path (CloseRequested), as the red button does.
    if let Some(w) = app.get_webview_window("main") {
        log!("window.close()");
        let _ = w.close();
    }
    step("after close");

    on_main(&app, open_main);
    step("after open");

    on_main(&app, hide_main);
    step("after hide");

    // Quick open then hide: tao ignores a Dock hide within 1 s of a Dock show.
    on_main(&app, open_main);
    thread::sleep(Duration::from_millis(300));
    on_main(&app, hide_main);
    step("after open+hide within 300 ms");

    // The popover, as a left click on the tray icon opens it.
    set_count(&app, 2);
    if let Some(Ok(Some(rect))) = app.tray_by_id("main").map(|t| t.rect()) {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || toggle_popover(&h, rect));
        thread::sleep(Duration::from_millis(800));
        let pop = app.get_webview_window("popover");
        log!(
            "popover visible {:?} focused {:?} outer_position {:?}",
            pop.as_ref().map(|p| p.is_visible()),
            pop.as_ref().map(|p| p.is_focused()),
            pop.as_ref().map(|p| p.outer_position())
        );
        log!("STATUS popover open: {}", status(&app));
        shot_window("popover", "popover", &app);
        if let Some(p) = pop {
            let _ = p.hide();
        }
    }
    set_count(&app, 0);

    log!(
        "autostart plugin is_enabled: {:?}",
        app.autolaunch().is_enabled()
    );
    if std::env::var("SPIKE_AUTOSTART_TEST").is_ok() {
        log!("autostart plugin enable: {:?}", app.autolaunch().enable());
        let home = std::env::var("HOME").unwrap_or_default();
        log!(
            "LaunchAgents dir: {}",
            sh(&format!(
                "ls -la '{home}/Library/LaunchAgents'; cat '{home}/Library/LaunchAgents/'*.plist"
            ))
        );
        log!(
            "autostart plugin is_enabled: {:?}",
            app.autolaunch().is_enabled()
        );
        log!("autostart plugin disable: {:?}", app.autolaunch().disable());
        log!(
            "autostart plugin is_enabled: {:?}",
            app.autolaunch().is_enabled()
        );
    }
    log!("SMAppService status: {}", mac::smapp("status"));
    log!(
        "plugin permission_state: {:?}",
        app.notification().permission_state()
    );
    log!("UN settings: {}", mac::un("settings", ""));
    if std::env::var("SPIKE_NOTIFY_PLUGIN").is_ok() {
        log!(
            "plugin notification: {:?}",
            app.notification()
                .builder()
                .title("Spike")
                .body("plugin test")
                .show()
        );
        thread::sleep(Duration::from_secs(2));
    }

    if std::env::var("SPIKE_SELFTEST_STAY").is_ok() {
        log!("self test done; staying up");
        return;
    }
    if std::env::var("SPIKE_UN_SEND").is_ok() {
        log!("UN send: {}", mac::un("send", "session-a"));
    }
    if std::env::var("SPIKE_TERMINATE").is_ok() {
        log!("NSApp terminate (the path of ⌘Q, Dock Quit and logout)");
        let _ = app.run_on_main_thread(mac::terminate);
        thread::sleep(Duration::from_secs(3));
        log!("still running 3 s after terminate");
        log!("app.exit(0)");
        app.exit(0);
        return;
    }
    log!("app.exit(0) (Quit path)");
    app.exit(0);
}

fn main() {
    START.get_or_init(Instant::now);
    let mut app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .macos_launcher(MacosLauncher::LaunchAgent)
                .app_name("MenuBarSpike")
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            cmd_status,
            cmd_set_count,
            cmd_policy,
            cmd_dock,
            cmd_hide,
            cmd_quit,
            cmd_autostart,
            cmd_smapp,
            cmd_notify_plugin,
            cmd_un
        ])
        .setup(|app| {
            if initial_policy() == "accessory-in-setup" {
                app.set_activation_policy(ActivationPolicy::Accessory);
            }
            log!(
                "setup: initial policy {}, dock mode {}",
                initial_policy(),
                dock_mode()
            );
            log!(
                "launch: args {:?}, apple event {}",
                std::env::args().skip(1).collect::<Vec<_>>(),
                mac::launch_apple_event()
            );

            let open = MenuItem::with_id(app, "open", "Open Nakama", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            TrayIconBuilder::with_id("main")
                .icon(template_icon())
                .icon_as_template(true)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "open" => open_main(app),
                    "quit" => {
                        log!("quit from tray menu");
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        rect,
                        ..
                    } = e
                    {
                        toggle_popover(tray.app_handle(), rect);
                    }
                })
                .build(app)?;

            let handle = app.handle().clone();
            mac::install_notification_delegate(move |id, action| {
                log!("UN response: request {id}, action {action}");
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    open_main(&h);
                    let _ = h.emit_to(
                        "main",
                        "open-session",
                        json!({ "id": id, "action": action }),
                    );
                });
            });

            if std::env::var("SPIKE_SELFTEST").is_ok() {
                let h = app.handle().clone();
                thread::spawn(move || selftest(h));
            }
            Ok(())
        })
        .on_window_event(|window, event| match (window.label(), event) {
            ("main", WindowEvent::CloseRequested { api, .. }) => {
                log!("main CloseRequested -> hide instead");
                api.prevent_close();
                hide_main(window.app_handle());
            }
            ("popover", WindowEvent::Focused(false)) => {
                log!("popover lost focus -> hide");
                let _ = window.hide();
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("build");
    // Before run(), the policy is stored and applied when the app finishes launching; inside
    // setup() it is applied only after tao has already applied the default (Regular).
    if initial_policy() == "accessory" {
        app.set_activation_policy(ActivationPolicy::Accessory);
    }
    app.run(|app, event| match event {
        RunEvent::ExitRequested { code, api, .. } => {
            log!("ExitRequested code {code:?}");
            if code.is_none() && std::env::var("SPIKE_PREVENT_QUIT").is_ok() {
                log!("prevent_exit() and hide instead");
                api.prevent_exit();
                hide_main(app);
            }
        }
        RunEvent::Exit => log!("Exit"),
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } => {
            log!("Reopen (Dock click) has_visible_windows {has_visible_windows}");
            open_main(app);
        }
        _ => {}
    });
}
