//! Rustavox : application de bureau.
mod devices;
mod engine;
mod mics;
mod stream;

use devices::{com, Devices};
use engine::{lock, Engine, Io, Status, Take, LIVE, PLAY, RECORD};
use rustavox_dsp::{calibrate, voices, Meters, Params};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent, Wry};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_updater::UpdaterExt;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Profile {
    name: String,
    params: Params,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    params: Params,
    io: Io,
    profiles: Vec<Profile>,
    /// Le micro virtuel devient le micro par défaut de Windows tant que l'appli tourne.
    take_default: bool,
    keep_running: bool,
    auto_update: bool,
    hotkey_mute: String,
    hotkey_fx: String,
    /// Le premier lancement a-t-il déjà appliqué les réglages du modèle de micro ?
    ready: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            params: Params::default(),
            io: Io { raw: true, ..Io::default() },
            profiles: vec![],
            take_default: false,
            keep_running: true,
            auto_update: true,
            hotkey_mute: String::new(),
            hotkey_fx: String::new(),
            ready: false,
        }
    }
}

struct App {
    engine: Engine,
    config: Mutex<Config>,
    dirty: AtomicBool,
    mute_item: Mutex<Option<CheckMenuItem<Wry>>>,
    update: Mutex<Option<String>>,
}

#[derive(Serialize)]
struct FullState {
    version: String,
    params: Params,
    defaults: Params,
    config: Config,
    devices: Devices,
    status: Status,
    voices: Vec<voices::Voice>,
    mic: Option<mics::Mic>,
    autostart: bool,
    monitor: bool,
    update: Option<String>,
}

fn config_path(app: &AppHandle) -> std::path::PathBuf {
    app.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir().join("rustavox")).join("reglages.json")
}
fn load(app: &AppHandle) -> Config {
    let path = config_path(app);
    let Ok(text) = std::fs::read_to_string(&path) else { return Config::default() };
    serde_json::from_str::<Config>(&text).map(|mut c| {
        c.params.sanitize();
        c.params.bypass = false;
        c
    }).unwrap_or_else(|_| {
        // On garde le fichier illisible au lieu de l'écraser.
        let _ = std::fs::rename(&path, path.with_extension("abime.json"));
        Config::default()
    })
}
fn save(app: &AppHandle) {
    let a = app.state::<App>();
    if !a.dirty.swap(false, AcqRel) {
        return;
    }
    let cfg = {
        let mut c = lock(&a.config);
        c.params = a.engine.params();
        c.io = a.engine.io();
        c.clone()
    };
    let path = config_path(app);
    let tmp = path.with_extension("tmp");
    let done = path.parent().map(std::fs::create_dir_all).transpose().is_ok()
        && serde_json::to_vec_pretty(&cfg).is_ok_and(|j| std::fs::write(&tmp, j).is_ok())
        && std::fs::rename(&tmp, &path).is_ok();
    if !done {
        a.dirty.store(true, Release);
    }
}

/// Modifie les réglages côté Rust et prévient l'interface.
fn edit(app: &AppHandle, f: impl FnOnce(&mut Params)) {
    let a = app.state::<App>();
    let mut p = a.engine.params();
    f(&mut p);
    apply(app, p.clone());
    let _ = app.emit("params", p);
}
fn apply(app: &AppHandle, mut p: Params) {
    p.sanitize();
    let a = app.state::<App>();
    if let Some(i) = &*lock(&a.mute_item) {
        let _ = i.set_checked(p.muted);
    }
    a.engine.set_params(p);
    a.dirty.store(true, Release);
}

#[tauri::command]
fn state(app: AppHandle, a: State<App>) -> FullState {
    com();
    let status = lock(&a.engine.shared.status).clone();
    FullState {
        version: app.package_info().version.to_string(),
        params: a.engine.params(),
        defaults: Params::default(),
        config: Config { io: a.engine.io(), ..lock(&a.config).clone() },
        devices: devices::all(),
        mic: status.input.as_ref().and_then(|d| mics::detect(&d.name)),
        status,
        voices: voices::all(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        monitor: a.engine.shared.monitor.load(Relaxed),
        update: lock(&a.update).clone(),
    }
}

#[derive(Serialize)]
struct Live {
    meters: Meters,
    status: Status,
    mode: u8,
    /// Avancement de l'enregistrement ou de la lecture, 0 à 1.
    progress: f32,
    monitor: bool,
}
#[tauri::command]
fn live(a: State<App>) -> Live {
    let s = &a.engine.shared;
    let mode = s.mode.load(Acquire);
    let progress = {
        let t = lock(&s.take);
        match mode {
            RECORD => t.data.len() as f32 / t.want.max(1) as f32,
            PLAY => t.pos as f32 / t.data.len().max(1) as f32,
            _ => 0.0,
        }
    };
    Live { meters: a.engine.meters(), status: lock(&s.status).clone(), mode, progress, monitor: s.monitor.load(Relaxed) }
}

#[tauri::command]
fn set_params(app: AppHandle, params: Params) {
    apply(&app, params);
}

#[tauri::command]
fn mic_preset(app: AppHandle, a: State<App>) {
    let found = lock(&a.engine.shared.status).input.as_ref().and_then(|d| mics::detect(&d.name));
    if let Some(m) = found {
        edit(&app, |p| m.apply(p));
    }
}

#[tauri::command]
fn set_io(app: AppHandle, a: State<App>, input: Option<String>, output: Option<String>, monitor: Option<String>, raw: bool) {
    com();
    a.engine.set_io(Io { input, output, monitor, raw, previous_default: a.engine.io().previous_default });
    a.dirty.store(true, Release);
    default_mic(&app);
}

#[tauri::command]
fn set_monitor(a: State<App>, on: bool) {
    a.engine.shared.monitor.store(on, Relaxed);
}

#[tauri::command]
fn take(a: State<App>, action: &str) {
    let s = &a.engine.shared;
    match action {
        "record" => a.engine.record(6.0),
        "calibrate" => a.engine.record(calibrate::SILENCE_S + calibrate::SPEECH_S),
        "play" if lock(&s.take).data.len() > 4800 => {
            lock(&s.take).pos = 0;
            s.mode.store(PLAY, Release);
        }
        _ => s.mode.store(LIVE, Release),
    }
}

#[tauri::command(async)]
fn calibrate_finish(app: AppHandle, a: State<App>) -> Result<calibrate::Report, String> {
    let data = std::mem::replace(&mut *lock(&a.engine.shared.take), Take::default()).data;
    let mut p = a.engine.params();
    let r = calibrate::calibrate(&data, &mut p)?;
    edit(&app, |q| *q = p);
    Ok(r)
}

/// Active ou rétablit le micro par défaut de Windows selon la préférence.
fn default_mic(app: &AppHandle) {
    let a = app.state::<App>();
    let want = lock(&a.config).take_default;
    let mut io = a.engine.io();
    let devs = devices::all();
    let current = devs.inputs.iter().find(|d| d.default).map(|d| d.id.clone());
    if want {
        let Some((_, Some(mic))) = devs.cable(io.output.as_deref()) else { return };
        if current.as_deref() != Some(&mic.id) {
            io.previous_default = current;
            a.engine.set_io(io);
            a.dirty.store(true, Release);
            save(app);
            let _ = devices::set_default_input(&mic.id);
        }
    } else {
        restore_mic(app);
    }
}
fn restore_mic(app: &AppHandle) {
    let a = app.state::<App>();
    let io = a.engine.io();
    let Some(prev) = io.previous_default.clone() else { return };
    let devs = devices::all();
    // Si l'utilisateur a choisi un autre micro entre-temps, on respecte son choix.
    let ours = devs.cable(io.output.as_deref()).and_then(|c| c.1);
    if ours.is_some_and(|m| m.default) && devs.inputs.iter().any(|d| d.id == prev) {
        let _ = devices::set_default_input(&prev);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
struct Options {
    take_default: bool,
    keep_running: bool,
    auto_update: bool,
    autostart: bool,
    hotkey_mute: String,
    hotkey_fx: String,
}
#[tauri::command(async)]
fn set_options(app: AppHandle, a: State<App>, options: Options) -> Result<(), String> {
    com();
    {
        let mut c = lock(&a.config);
        c.take_default = options.take_default;
        c.keep_running = options.keep_running;
        c.auto_update = options.auto_update;
        c.hotkey_mute = options.hotkey_mute;
        c.hotkey_fx = options.hotkey_fx;
    }
    a.dirty.store(true, Release);
    default_mic(&app);
    let al = app.autolaunch();
    if al.is_enabled().unwrap_or(false) != options.autostart {
        if options.autostart { al.enable() } else { al.disable() }.map_err(|e| format!("Démarrage avec Windows : {e}"))?;
    }
    hotkeys(&app)
}

fn hotkeys(app: &AppHandle) -> Result<(), String> {
    let g = app.global_shortcut();
    let _ = g.unregister_all();
    let (mute, fx) = {
        let a = app.state::<App>();
        let c = lock(&a.config);
        (c.hotkey_mute.clone(), c.hotkey_fx.clone())
    };
    for (keys, is_mute) in [(mute, true), (fx, false)] {
        if keys.is_empty() {
            continue;
        }
        g.on_shortcut(keys.as_str(), move |app, _, e| {
            if e.state == ShortcutState::Pressed {
                edit(app, |p| if is_mute { p.muted = !p.muted } else { p.fx.enabled = !p.fx.enabled });
            }
        })
        .map_err(|_| format!("Le raccourci {keys} est déjà pris par une autre application"))?;
    }
    Ok(())
}

#[tauri::command]
fn save_profile(a: State<App>, name: String) -> Vec<Profile> {
    let name = name.trim().chars().take(40).collect::<String>();
    let mut c = lock(&a.config);
    if !name.is_empty() {
        let params = Params { muted: false, bypass: false, ..a.engine.params() };
        match c.profiles.iter_mut().find(|p| p.name == name) {
            Some(p) => p.params = params,
            None => c.profiles.push(Profile { name, params }),
        }
        a.dirty.store(true, Release);
    }
    c.profiles.clone()
}
#[tauri::command]
fn delete_profile(a: State<App>, name: String) -> Vec<Profile> {
    let mut c = lock(&a.config);
    c.profiles.retain(|p| p.name != name);
    a.dirty.store(true, Release);
    c.profiles.clone()
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    let u = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    let v = u.map(|u| u.version);
    *lock(&app.state::<App>().update) = v.clone();
    let _ = app.emit("update", v.clone());
    Ok(v)
}
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let h = app.clone();
    let u = app
        .updater_builder()
        // L'installateur ferme l'appli sans passer par la sortie normale.
        .on_before_exit(move || cleanup(&h))
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Rustavox est déjà à jour")?;
    let (mut got, h) = (0usize, app.clone());
    u.download_and_install(
        move |n, total| {
            got += n;
            let _ = h.emit("update-progress", total.map(|t| got as f64 / t as f64));
        },
        || {},
    )
    .await
    .map_err(|e| e.to_string())
}

fn cleanup(app: &AppHandle) {
    com();
    save(app);
    restore_mic(app);
    app.state::<App>().engine.stop();
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Ouvrir Rustavox", true, None::<&str>)?;
    let muted = app.state::<App>().engine.params().muted;
    let mute = CheckMenuItem::with_id(app, "mute", "Couper le micro", true, muted, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quitter", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &mute, &PredefinedMenuItem::separator(app)?, &quit])?;
    *lock(&app.state::<App>().mute_item) = Some(mute);
    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().cloned().expect("icône embarquée"))
        .tooltip("Rustavox")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show(app),
            "mute" => edit(app, |p| p.muted = !p.muted),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|t, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(t.app_handle())
            }
        })
        .build(app)?;
    Ok(())
}

/// Suit les branchements, sauvegarde, et cherche les mises à jour.
fn background(app: AppHandle) {
    com();
    let mut last = Devices::default();
    let mut tick = 0u32;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        save(&app);
        tick += 1;
        if tick % 3 == 0 {
            let now = devices::all();
            if now != last {
                let a = app.state::<App>();
                let io = a.engine.io();
                let st = lock(&a.engine.shared.status).clone();
                let mic = now.microphone(io.input.as_deref(), io.previous_default.as_deref()).map(|d| d.id);
                let cable = now.cable(io.output.as_deref());
                if last != Devices::default()
                    && (mic != st.input.map(|d| d.id) || cable.and_then(|c| c.1).map(|d| d.id) != st.virtual_mic.map(|d| d.id))
                {
                    a.engine.restart();
                    default_mic(&app);
                }
                last = now;
                let _ = app.emit("devices", ());
            }
        }
        // Au démarrage puis toutes les 4 heures.
        if tick % 14_400 == 4 {
            let h = app.clone();
            let first = tick == 4;
            tauri::async_runtime::spawn(async move {
                let auto = lock(&h.state::<App>().config).auto_update;
                // Installation seule uniquement au lancement : jamais en pleine partie.
                if let (Ok(Some(_)), true, true) = (check_update(h.clone()).await, auto, first) {
                    let _ = h.emit("update-progress", 0.0);
                    if let Err(e) = install_update(h.clone()).await {
                        let _ = h.emit("update-failed", e);
                    }
                }
            });
        }
    }
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--discret"])))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            state, live, set_params, set_io, set_monitor, take, calibrate_finish, mic_preset, set_options,
            save_profile, delete_profile, check_update, install_update
        ])
        .setup(|app| {
            com();
            let h = app.handle().clone();
            let mut cfg = load(&h);
            if !cfg.ready {
                let found = devices::all().microphone(None, None).and_then(|d| mics::detect(&d.name));
                if let Some(m) = found {
                    m.apply(&mut cfg.params);
                }
                cfg.ready = true;
            }
            let engine = Engine::start(cfg.params.clone(), cfg.io.clone());
            app.manage(App {
                engine,
                config: Mutex::new(cfg),
                dirty: AtomicBool::new(true),
                mute_item: Mutex::new(None),
                update: Mutex::new(None),
            });
            tray(&h)?;
            default_mic(&h);
            let _ = hotkeys(&h);
            if !std::env::args().any(|a| a == "--discret") {
                show(&h);
            }
            std::thread::spawn(move || background(h));
            Ok(())
        })
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                let app = w.app_handle();
                let a = app.state::<App>();
                // Fenêtre fermée : plus de retour casque ni de boucle oubliée.
                a.engine.shared.monitor.store(false, Relaxed);
                a.engine.shared.mode.store(LIVE, Release);
                if lock(&a.config).keep_running {
                    api.prevent_close();
                    let _ = w.hide();
                } else {
                    app.exit(0);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("démarrage de Rustavox");
    app.run(|app, e| {
        if let RunEvent::Exit = e {
            cleanup(app);
        }
    });
}
