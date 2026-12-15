//! The icon in the notification area (Windows): a click shows the window; its menu
//! switches the favourite rooms and shows the favourite scenes. While it is there,
//! closing the window keeps LightDeck running; "Quit" ends it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hue::LightUpdate;
use slint::ComponentHandle;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::link::{self, Cmd};
use crate::{AppWindow, TrayText, control};

/// What the menu shows, to rebuild it only when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entries {
    /// (grouped_light, name, on)
    rooms: Vec<(String, String, bool)>,
    /// (scene, name, its room's name)
    scenes: Vec<(String, String, String)>,
    /// The language's texts.
    texts: [String; 5],
}

fn entries(ui: &AppWindow) -> Entries {
    let t = ui.global::<TrayText>();
    let (rooms, scenes) = control::favourites_shown();
    Entries {
        rooms,
        scenes,
        texts: [
            t.get_show().into(),
            t.get_quit().into(),
            t.get_rooms().into(),
            t.get_scenes().into(),
            t.get_none().into(),
        ],
    }
}

fn menu(ui: &AppWindow, e: &Entries) -> Menu {
    let t = ui.global::<TrayText>();
    let menu = Menu::new();
    let item = |id: String, text: &str, enabled: bool| MenuItem::with_id(id, text, enabled, None);
    let _ = menu.append(&item("show".into(), &e.texts[0], true));
    let _ = menu.append(&PredefinedMenuItem::separator());
    if e.rooms.is_empty() && e.scenes.is_empty() {
        let _ = menu.append(&item("none".into(), &e.texts[4], false));
    }
    if !e.rooms.is_empty() {
        let _ = menu.append(&item("rooms".into(), &e.texts[2], false));
        for (grouped, name, on) in &e.rooms {
            let text = t.invoke_room(name.as_str().into(), *on);
            let id = format!("room:{}:{}", if *on { "off" } else { "on" }, grouped);
            let _ = menu.append(&item(id, &text, !grouped.is_empty()));
        }
    }
    if !e.scenes.is_empty() {
        let _ = menu.append(&item("scenes".into(), &e.texts[3], false));
        for (id, name, room) in &e.scenes {
            let _ = menu.append(&item(
                format!("scene:{id}"),
                &format!("{name} · {room}"),
                true,
            ));
        }
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item("quit".into(), &e.texts[1], true));
    menu
}

/// What the menu's choice does.
fn act(ui: &AppWindow, handle: &link::Handle, id: &MenuId) {
    let id = id.0.as_str();
    if id == "show" {
        crate::show_window(ui);
    } else if id == "quit" {
        let _ = slint::quit_event_loop();
    } else if let Some(scene) = id.strip_prefix("scene:") {
        handle.send(Cmd::Recall {
            scene: scene.to_owned(),
            dynamic: false,
        });
    } else if let Some(rest) = id.strip_prefix("room:")
        && let Some((on, grouped)) = rest.split_once(':')
    {
        handle.send(Cmd::Group(grouped.to_owned(), LightUpdate::on(on == "on")));
    }
}

/// The icon, kept while LightDeck runs.
pub struct Tray {
    _icon: Rc<TrayIcon>,
    _timer: slint::Timer,
}

/// Puts the icon in the notification area; None when the system refuses it.
pub fn start(ui: &AppWindow, handle: link::Handle) -> Option<Tray> {
    let icon = Icon::from_resource(1, Some((32, 32))).ok()?;
    let shown = entries(ui);
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("LightDeck")
        .with_menu(Box::new(menu(ui, &shown)))
        .build()
        .ok()?;
    let tray = Rc::new(tray);
    let last = Rc::new(RefCell::new(shown));
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let t = tray.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(200),
        move || {
            let Some(ui) = weak.upgrade() else { return };
            while let Ok(e) = MenuEvent::receiver().try_recv() {
                act(&ui, &handle, &e.id);
            }
            while let Ok(e) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = e
                {
                    crate::show_window(&ui);
                }
            }
            let now = entries(&ui);
            if *last.borrow() != now {
                t.set_menu(Some(Box::new(menu(&ui, &now))));
                *last.borrow_mut() = now;
            }
        },
    );
    Some(Tray {
        _icon: tray,
        _timer: timer,
    })
}
