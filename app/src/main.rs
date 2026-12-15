//! LightDeck: desktop controller for Philips Hue lights, on the local network.
//!
//! The window (Slint) runs on the main thread. Its settings are kept in
//! [`config::Config`] and applied at once when they change.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod i18n;
#[cfg(test)]
mod ui_tests;

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use config::Config;
use slint::ComponentHandle;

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
    ui.run()?;
    Ok(())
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

    let cfg = Rc::new(RefCell::new(cfg));
    let save = Rc::new(save);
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
