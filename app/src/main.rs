//! LightDeck: desktop controller for Philips Hue lights, on the local network.
//!
//! The window (Slint) runs on the main thread. Its settings are kept in
//! [`config::Config`] and applied at once when they change. The link with the bridges
//! ([`link`]) runs on a Tokio runtime and tells the window what to show.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;
mod control;
mod home;
mod i18n;
mod instance;
mod link;
#[cfg(test)]
mod shots;
#[cfg(windows)]
mod tray;
#[cfg(test)]
mod ui_tests;
mod update;

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Context, Result};
use config::Config;
use slint::{ComponentHandle, ModelRc, VecModel};

slint::include_modules!();

fn main() -> Result<()> {
    // One LightDeck at a time: a second launch shows the first one's window.
    let listener = match instance::claim(instance::PORT) {
        Some(instance::Claim::Other) => return Ok(()),
        Some(instance::Claim::First(l)) => Some(l),
        None => None,
    };
    let background = std::env::args().any(|a| a == autostart::ARG);
    let cfg = Config::load();
    let (check_at_start, autostart_on) = (cfg.updates, cfg.autostart);
    // The software renderer: the GPU one (femtovg) sometimes draws a letter from its
    // glyph cache corrupted. SLINT_BACKEND still wins.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .select()?;
    }
    let ui = AppWindow::new()?;
    setup(&ui, cfg, |c| {
        if let Err(e) = c.save() {
            eprintln!("settings not saved: {e}");
        }
    });

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("lightdeck-link")
        .enable_all()
        .build()?;
    let dir = config::dir().context("no configuration folder")?;
    let handle = {
        let _inside = runtime.enter();
        let weak = ui.as_weak();
        link::start(link::Options::system(dir), move |view| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    show(&ui, &view);
                }
            });
        })
    };
    if let Some(listener) = listener {
        let weak = ui.as_weak();
        instance::serve(listener, move || {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    show_window(&ui);
                }
            });
        });
    }
    // Started at login with an older path: the entry follows the program.
    if autostart_on && let Err(e) = autostart::set(true) {
        eprintln!("start at login not set: {e}");
    }
    updates(&ui, runtime.handle().clone(), check_at_start);

    // With an icon in the notification area, closing the window keeps LightDeck
    // running there; without one, it ends LightDeck.
    #[cfg(windows)]
    let tray = tray::start(&ui, handle.clone());
    #[cfg(not(windows))]
    let tray: Option<()> = None;
    wire(&ui, handle);
    if tray.is_some() {
        ui.window()
            .on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    }
    if !(background && tray.is_some()) {
        ui.show()?;
    }
    slint::run_event_loop_until_quit()?;
    // The icon goes away with the event loop.
    #[cfg(windows)]
    drop(tray);
    runtime.shutdown_timeout(std::time::Duration::from_millis(500));
    Ok(())
}

/// Shows the window and brings it forward.
pub fn show_window(ui: &AppWindow) {
    let _ = ui.show();
    use slint::winit_030::WinitWindowAccessor;
    ui.window().with_winit_window(|w| {
        w.set_minimized(false);
        w.focus_window();
    });
}

/// The update check: at start when the settings allow it, and on demand; then the
/// download, checked, and its installer started.
fn updates(ui: &AppWindow, runtime: tokio::runtime::Handle, at_start: bool) {
    let release: std::sync::Arc<std::sync::Mutex<Option<update::Release>>> = Default::default();
    let check = {
        let (weak, runtime, release) = (ui.as_weak(), runtime.clone(), release.clone());
        move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.global::<Prefs>().set_update_state(1);
            let weak = ui.as_weak();
            let release = release.clone();
            runtime.spawn(async move {
                let found = match update::client() {
                    Ok(c) => update::latest(&c, update::LATEST).await,
                    Err(e) => Err(e),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let p = ui.global::<Prefs>();
                    match found {
                        Ok(r) if update::newer(env!("CARGO_PKG_VERSION"), r.version()) => {
                            p.set_update_version(r.version().into());
                            p.set_update_state(3);
                            *release.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                        }
                        Ok(_) => p.set_update_state(2),
                        Err(e) => {
                            eprintln!("update check: {e}");
                            p.set_update_state(7);
                        }
                    }
                });
            });
        }
    };
    let prefs = ui.global::<Prefs>();
    prefs.on_check_update(check.clone());
    prefs.on_install_update({
        let weak = ui.as_weak();
        move || {
            let r = release.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let (Some(ui), Some(r)) = (weak.upgrade(), r) else {
                return;
            };
            ui.global::<Prefs>().set_update_state(4);
            let weak = ui.as_weak();
            runtime.spawn(async move {
                let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
                let got = match update::client() {
                    Ok(c) => update::download(&c, &r, &dir).await,
                    Err(e) => Err(e),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let p = ui.global::<Prefs>();
                    match got.and_then(|path| update::install(&path).map(|_| path)) {
                        Ok(path) => {
                            p.set_update_path(path.display().to_string().into());
                            p.set_update_state(if cfg!(windows) { 5 } else { 6 });
                        }
                        Err(e) => {
                            eprintln!("update: {e}");
                            let refused = e.downcast_ref::<update::Refused>()
                                == Some(&update::Refused::Mismatch);
                            p.set_update_state(if refused { 8 } else { 7 });
                        }
                    }
                });
            });
        }
    });
    if at_start {
        check();
    }
}

/// The window's buttons, to the link.
pub fn wire(ui: &AppWindow, handle: link::Handle) {
    use link::Cmd;
    control::wire(ui, handle.clone());
    let g = ui.global::<Link>();
    let send = move |cmd: Cmd| handle.send(cmd);
    let s = send.clone();
    g.on_add(move || s(Cmd::Add));
    let s = send.clone();
    g.on_search(move || s(Cmd::Search));
    let s = send.clone();
    g.on_connect(move |address| s(Cmd::Connect(address.into())));
    let s = send.clone();
    g.on_accept_certificate(move || s(Cmd::AcceptCertificate));
    let s = send.clone();
    g.on_retry_pairing(move || s(Cmd::RetryPairing));
    let s = send.clone();
    g.on_cancel(move || s(Cmd::Cancel));
    let s = send.clone();
    g.on_use_bridge(move |id| s(Cmd::Use(id.into())));
    g.on_forget(move |id| send(Cmd::Forget(id.into())));
}

/// Shows what the link says.
pub fn show(ui: &AppWindow, v: &link::View) {
    use link::{Problem, Status, Step};
    let g = ui.global::<Link>();
    g.set_status(match v.status {
        Status::None => 0,
        Status::Connecting => 1,
        Status::Connected => 2,
        Status::Unreachable => 3,
        Status::KeyRefused => 4,
        Status::CertificateChanged => 5,
    });
    g.set_bridge_name(v.bridge_name.as_str().into());
    g.set_lights(v.lights.min(i32::MAX as usize) as i32);
    g.set_rooms(v.rooms.min(i32::MAX as usize) as i32);
    let rows: Vec<SavedBridge> = v
        .bridges
        .iter()
        .map(|b| SavedBridge {
            id: b.id.as_str().into(),
            name: b.name.as_str().into(),
            address: b.address.as_str().into(),
            active: b.active,
        })
        .collect();
    g.set_bridges(ModelRc::new(VecModel::from(rows)));
    g.set_keys_in_file(v.keys_in_file);

    g.set_adding(v.adding);
    g.set_step(match v.step {
        Step::Search => 0,
        Step::Trust => 1,
        Step::Press => 2,
    });
    g.set_searching(v.searching);
    let found: Vec<FoundBridge> = v
        .found
        .iter()
        .map(|c| FoundBridge {
            id: c.id.as_str().into(),
            name: c.name.as_str().into(),
            model: c.model.as_str().into(),
            address: c.address.as_str().into(),
            signed: c.signed,
            known: c.known,
        })
        .collect();
    g.set_found(ModelRc::new(VecModel::from(found)));
    g.set_busy(v.busy);
    g.set_problem(match v.problem {
        Problem::None => 0,
        Problem::Address => 1,
        Problem::NoAnswer => 2,
        Problem::NotABridge => 3,
        Problem::ButtonTimeout => 4,
        Problem::Refused => 5,
        Problem::NotSaved => 6,
        Problem::NoSearch => 7,
    });
    g.set_candidate(v.candidate.as_str().into());
    g.set_fingerprint(v.fingerprint.as_str().into());
    g.set_seconds_left(v.seconds_left.min(999) as i32);
    control::show(ui, &v.home, v.notice, &v.notice_about);
}

/// Shows the settings in the window and applies each change, then hands the new
/// settings to `save`.
pub fn setup(ui: &AppWindow, cfg: Config, save: impl Fn(&Config) + 'static) {
    // Once the window exists: Slint knows its languages then.
    i18n::select(i18n::resolve(&cfg.language));
    let prefs = ui.global::<Prefs>();
    prefs.set_version(env!("CARGO_PKG_VERSION").into());
    prefs.set_language(i18n::index(&cfg.language));
    prefs.set_theme(cfg.theme_index());
    prefs.set_autostart(cfg.autostart);
    prefs.set_updates(cfg.updates);
    ui.global::<Theme>().set_mode(cfg.theme_index());

    control::set_favourites(cfg.favourites.clone());

    let cfg = Rc::new(RefCell::new(cfg));
    let save = Rc::new(save);
    // A scene marked or unmarked: kept in the settings, shown at once.
    ui.global::<Home>().on_favourite({
        let weak = ui.as_weak();
        let (cfg, save) = (cfg.clone(), save.clone());
        move |id, on| {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut c = cfg.borrow_mut();
                c.favourites.retain(|f| f.as_str() != id.as_str());
                if on {
                    c.favourites.push(id.into());
                }
                control::set_favourites(c.favourites.clone());
            }
            control::refresh(&ui);
            save(&cfg.borrow());
        }
    });
    prefs.on_set_language({
        let weak = ui.as_weak();
        let (cfg, save) = (cfg.clone(), save.clone());
        move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let setting = i18n::CHOICES.get(i as usize).copied().unwrap_or(i18n::AUTO);
            cfg.borrow_mut().language = setting.to_owned();
            ui.global::<Prefs>().set_language(i18n::index(setting));
            i18n::select(i18n::resolve(setting));
            save(&cfg.borrow());
        }
    });
    prefs.on_set_autostart({
        let weak = ui.as_weak();
        let (cfg, save) = (cfg.clone(), save.clone());
        move |on| {
            let Some(ui) = weak.upgrade() else { return };
            // Tests never touch the system's list of programs started at login.
            #[cfg(not(test))]
            let on = match autostart::set(on) {
                Ok(()) => on,
                Err(e) => {
                    eprintln!("start at login: {e}");
                    cfg.borrow().autostart
                }
            };
            cfg.borrow_mut().autostart = on;
            ui.global::<Prefs>().set_autostart(on);
            save(&cfg.borrow());
        }
    });
    prefs.on_set_updates({
        let weak = ui.as_weak();
        let (cfg, save) = (cfg.clone(), save.clone());
        move |on| {
            let Some(ui) = weak.upgrade() else { return };
            cfg.borrow_mut().updates = on;
            ui.global::<Prefs>().set_updates(on);
            save(&cfg.borrow());
        }
    });
    prefs.on_set_theme({
        let weak = ui.as_weak();
        move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let theme = config::THEMES.get(i as usize).copied().unwrap_or("auto");
            cfg.borrow_mut().theme = theme.to_owned();
            let index = cfg.borrow().theme_index();
            ui.global::<Prefs>().set_theme(index);
            ui.global::<Theme>().set_mode(index);
            save(&cfg.borrow());
        }
    });
}
