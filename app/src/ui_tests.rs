//! The window driven with the pointer, on Slint's testing backend: the sidebar changes
//! the page, and the settings take effect at once and are saved.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use crate::config::Config;
use crate::{AppWindow, Prefs, Theme};

fn find(ui: &AppWindow, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("no element labelled {label:?}"))
}

/// One click (press and release) of the left button in the middle of an element.
fn click(ui: &AppWindow, e: &ElementHandle) {
    let p = e.absolute_position();
    let s = e.size();
    let at = LogicalPosition::new(p.x + s.width / 2.0, p.y + s.height / 2.0);
    let w = ui.window();
    let button = PointerEventButton::Left;
    w.dispatch_event(WindowEvent::PointerMoved { position: at });
    w.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button,
    });
    w.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button,
    });
}

/// A window on the testing backend, in French, and the settings it saved.
fn window() -> (AppWindow, Rc<RefCell<Vec<Config>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 760.0));
    let saved = Rc::new(RefCell::new(Vec::new()));
    let cfg = Config {
        language: "fr".into(),
        ..Config::default()
    };
    crate::setup(&ui, cfg, {
        let saved = saved.clone();
        move |c| saved.borrow_mut().push(c.clone())
    });
    (ui, saved)
}

#[test]
fn sidebar_changes_the_page() {
    let (ui, _) = window();
    assert_eq!(ui.get_page(), 0);
    click(&ui, &find(&ui, "Scènes"));
    assert_eq!(ui.get_page(), 2);
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Aucune scène pour l'instant")
            .next()
            .is_some()
    );
    click(&ui, &find(&ui, "Réglages"));
    assert_eq!(ui.get_page(), 5);
}

#[test]
fn settings_apply_at_once_and_are_saved() {
    let (ui, saved) = window();
    click(&ui, &find(&ui, "Réglages"));

    click(&ui, &find(&ui, "Clair"));
    assert_eq!(ui.global::<Prefs>().get_theme(), 2);
    assert_eq!(ui.global::<Theme>().get_mode(), 2);
    assert!(!ui.global::<Theme>().get_dark());
    assert_eq!(saved.borrow().last().unwrap().theme, "light");

    click(&ui, &find(&ui, "English"));
    assert_eq!(ui.global::<Prefs>().get_language(), 2);
    assert_eq!(saved.borrow().last().unwrap().language, "en");
    // The sidebar now speaks English.
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Settings")
            .next()
            .is_some()
    );
    assert_eq!(saved.borrow().len(), 2);
}
