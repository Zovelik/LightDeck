//! LightDeck: desktop controller for Philips Hue lights, on the local network.
//!
//! The window (Slint) runs on the main thread. Its settings are kept in
//! [`config::Config`] and applied at once when they change. The link with the bridges
//! ([`link`]) runs on a Tokio runtime and tells the window what to show.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod control;
mod home;
mod i18n;
mod link;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod ui_tests;

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Context, Result};
use config::Config;
use slint::{ComponentHandle, ModelRc, VecModel};

slint::include_modules!();

fn main() -> Result<()> {
    let cfg = Config::load();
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
    wire(&ui, handle);
    ui.run()?;
    runtime.shutdown_timeout(std::time::Duration::from_millis(500));
    Ok(())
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
