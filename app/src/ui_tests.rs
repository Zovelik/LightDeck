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

/// The window with the link's commands recorded, showing `view`.
fn linked(view: &crate::link::View) -> (AppWindow, impl FnMut() -> Vec<crate::link::Cmd> + use<>) {
    let (ui, _) = window();
    let (handle, drain) = crate::link::recorder();
    crate::wire(&ui, handle);
    crate::show(&ui, view);
    (ui, drain)
}

fn has(ui: &AppWindow, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .is_some()
}

#[test]
fn the_assistant_picks_a_bridge_or_an_address() {
    use crate::link::{Candidate, Cmd, View};
    let (ui, mut sent) = linked(&View {
        adding: true,
        found: vec![Candidate {
            id: "001788fffe00c0de".into(),
            name: "Hue Bridge".into(),
            model: "BSB002".into(),
            address: "192.168.1.20".into(),
            signed: true,
            known: false,
        }],
        ..View::default()
    });
    click(&ui, &find(&ui, "Choisir"));
    assert_eq!(sent(), vec![Cmd::Connect("192.168.1.20".into())]);

    let field = find(&ui, "Adresse IP du bridge");
    field.set_accessible_value("10.0.0.7");
    click(&ui, &find(&ui, "Se connecter"));
    assert_eq!(sent(), vec![Cmd::Connect("10.0.0.7".into())]);

    click(&ui, &find(&ui, "Relancer la recherche"));
    click(&ui, &find(&ui, "Annuler"));
    assert_eq!(sent(), vec![Cmd::Search, Cmd::Cancel]);
}

#[test]
fn the_assistant_asks_before_trusting_a_certificate() {
    use crate::link::{Cmd, Step, View};
    let (ui, mut sent) = linked(&View {
        adding: true,
        step: Step::Trust,
        candidate: "Hue Bridge".into(),
        fingerprint: "AB:CD".into(),
        ..View::default()
    });
    assert!(has(&ui, "Empreinte SHA-256"));
    click(&ui, &find(&ui, "Faire confiance"));
    assert_eq!(sent(), vec![Cmd::AcceptCertificate]);
}

#[test]
fn the_link_button_can_be_waited_for_again() {
    use crate::link::{Cmd, Problem, Step, View};
    let mut view = View {
        adding: true,
        step: Step::Press,
        seconds_left: 24,
        ..View::default()
    };
    let (ui, mut sent) = linked(&view);
    assert!(!has(&ui, "Réessayer"), "no retry while waiting");
    view.seconds_left = 0;
    view.problem = Problem::ButtonTimeout;
    crate::show(&ui, &view);
    click(&ui, &find(&ui, "Réessayer"));
    assert_eq!(sent(), vec![Cmd::RetryPairing]);
}

#[test]
fn a_bridge_is_forgotten_only_once_confirmed() {
    use crate::link::{Cmd, Row, Status, View};
    let (ui, mut sent) = linked(&View {
        status: Status::Connected,
        bridge_name: "Hue Bridge".into(),
        bridges: vec![
            Row {
                id: "001788fffe00c0de".into(),
                name: "Hue Bridge".into(),
                address: "192.168.1.20".into(),
                active: true,
            },
            Row {
                id: "001788fffe00beef".into(),
                name: "Cellar".into(),
                address: "192.168.1.21".into(),
                active: false,
            },
        ],
        ..View::default()
    });
    // The sidebar's status opens the settings.
    click(&ui, &find(&ui, "Hue Bridge"));
    assert_eq!(ui.get_page(), 5);
    click(&ui, &find(&ui, "Utiliser"));
    assert_eq!(sent(), vec![Cmd::Use("001788fffe00beef".into())]);

    click(&ui, &find(&ui, "Oublier"));
    assert!(sent().is_empty(), "a confirmation first");
    click(&ui, &find(&ui, "Oublier ce bridge"));
    assert_eq!(sent(), vec![Cmd::Forget("001788fffe00c0de".into())]);
}
