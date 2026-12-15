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

/// The window connected to the simulated bridge's installation, its commands recorded.
fn home() -> (
    AppWindow,
    impl FnMut() -> Vec<crate::link::Cmd>,
    crate::home::Home,
) {
    use crate::link::{Status, View};
    let mut ids = fake_bridge::demo::Ids::default();
    let state =
        hue::State::from_resources(fake_bridge::demo::resources(&mut ids, "001788fffe00c0de"));
    let home = crate::home::build(&state, &crate::home::Intents::default(), &[]);
    let (ui, sent) = linked(&View {
        status: Status::Connected,
        bridge_name: "Hue Bridge".into(),
        home: home.clone(),
        ..View::default()
    });
    (ui, sent, home)
}

fn drag(ui: &AppWindow, from: &ElementHandle, to: &ElementHandle) {
    let centre = |e: &ElementHandle| {
        let p = e.absolute_position();
        let s = e.size();
        LogicalPosition::new(p.x + s.width / 2.0, p.y + s.height / 2.0)
    };
    let (a, b) = (centre(from), centre(to));
    let w = ui.window();
    let button = PointerEventButton::Left;
    w.dispatch_event(WindowEvent::PointerMoved { position: a });
    w.dispatch_event(WindowEvent::PointerPressed {
        position: a,
        button,
    });
    for k in 1..=4 {
        let t = k as f32 / 4.0;
        let p = LogicalPosition::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        w.dispatch_event(WindowEvent::PointerMoved { position: p });
    }
    w.dispatch_event(WindowEvent::PointerReleased {
        position: b,
        button,
    });
}

#[test]
fn rooms_switch_dim_and_open() {
    use crate::link::Cmd;
    use hue::LightUpdate;
    let (ui, mut sent, home) = home();
    let kitchen = home.rooms.iter().find(|r| r.name == "Kitchen").unwrap();

    click(&ui, &find(&ui, "Allumer ou éteindre Kitchen"));
    assert_eq!(
        sent(),
        vec![Cmd::Group(kitchen.grouped.clone(), LightUpdate::on(true))]
    );

    find(&ui, "Luminosité de Kitchen").set_accessible_value("40");
    let mut dim = LightUpdate::brightness(40.0);
    dim.on = Some(hue::model::On { on: true });
    assert_eq!(sent(), vec![Cmd::Group(kitchen.grouped.clone(), dim)]);

    // Its name opens it, with its lights; back returns to the list.
    click(&ui, &find(&ui, "Kitchen"));
    assert_eq!(
        ui.global::<crate::Home>().get_open_group(),
        kitchen.id.as_str()
    );
    let counter = kitchen.lights.iter().find(|l| l.name == "Counter").unwrap();
    click(&ui, &find(&ui, "Allumer ou éteindre Counter"));
    assert_eq!(
        sent(),
        vec![Cmd::Light(counter.id.clone(), LightUpdate::on(true))]
    );
    click(&ui, &find(&ui, "Retour aux pièces"));
    assert_eq!(ui.global::<crate::Home>().get_open_group(), "");
    // Another page closes what was open.
    click(&ui, &find(&ui, "Kitchen"));
    click(&ui, &find(&ui, "Zones"));
    assert_eq!(ui.global::<crate::Home>().get_open_group(), "");
    assert!(has(&ui, "Ground floor"));
}

#[test]
fn a_light_is_dragged_to_another_room() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    let living = home.rooms.iter().find(|r| r.name == "Living room").unwrap();
    let kitchen = home.rooms.iter().find(|r| r.name == "Kitchen").unwrap();
    let sofa = living.lights.iter().find(|l| l.name == "Sofa").unwrap();
    click(&ui, &find(&ui, "Living room"));
    assert!(sent().is_empty());

    // Let go anywhere else: nothing.
    drag(
        &ui,
        &find(&ui, "Déplacer Sofa"),
        &find(&ui, "Allumer ou éteindre Floor lamp"),
    );
    assert!(sent().is_empty());
    // Onto a room: it moves there.
    let target = ElementHandle::find_by_accessible_label(&ui, "Kitchen")
        .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Text))
        .expect("the kitchen as a target");
    drag(&ui, &find(&ui, "Déplacer Sofa"), &target);
    assert_eq!(
        sent(),
        vec![Cmd::MoveLight {
            light: sofa.id.clone(),
            to: kitchen.id.clone()
        }]
    );
}

#[test]
fn the_colour_panel_picks_a_colour_and_an_effect() {
    use crate::link::Cmd;
    use hue::LightUpdate;
    let (ui, mut sent, home) = home();
    let sofa = home
        .light(
            &home
                .rooms
                .iter()
                .flat_map(|r| &r.lights)
                .find(|l| l.name == "Sofa")
                .unwrap()
                .id,
        )
        .unwrap()
        .clone();
    click(&ui, &find(&ui, "Living room"));
    click(&ui, &find(&ui, "Couleur de Sofa"));
    assert_eq!(
        ui.global::<crate::Home>().get_open_light(),
        sofa.id.as_str()
    );

    let mut candle = LightUpdate::effect("candle");
    candle.on = Some(hue::model::On { on: true });
    click(&ui, &find(&ui, "Bougie"));
    assert_eq!(sent(), vec![Cmd::Light(sofa.id.clone(), candle)]);

    // The middle of the wheel: white, within the gamut.
    assert!(!has(&ui, "Couleur récente 1"));
    click(&ui, &find(&ui, "Roue des couleurs"));
    let cmds = sent();
    let Some(Cmd::Light(id, u)) = cmds.first() else {
        panic!("no colour sent: {cmds:?}");
    };
    assert_eq!(id, &sofa.id);
    let xy = u.color.unwrap().xy;
    assert!(
        (xy.x - 0.3227).abs() < 0.01 && (xy.y - 0.329).abs() < 0.01,
        "{xy:?}"
    );
    assert!(has(&ui, "Couleur récente 1"), "remembered once let go");

    click(&ui, &find(&ui, "Fermer"));
    assert_eq!(ui.global::<crate::Home>().get_open_light(), "");
}

#[test]
fn a_room_is_created_renamed_and_deleted_after_a_confirmation() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    click(&ui, &find(&ui, "Nouvelle pièce"));
    find(&ui, "Nom").set_accessible_value("Office");
    click(&ui, &find(&ui, "Créer"));
    assert_eq!(
        sent(),
        vec![Cmd::Create {
            zone: false,
            name: "Office".into()
        }]
    );
    assert!(!has(&ui, "Créer"), "the dialog closed");

    let kitchen = home.rooms.iter().find(|r| r.name == "Kitchen").unwrap();
    click(&ui, &find(&ui, "Kitchen"));
    click(&ui, &find(&ui, "Renommer"));
    find(&ui, "Nom").set_accessible_value("Cuisine");
    let rename = ElementHandle::find_by_accessible_label(&ui, "Renommer")
        .last()
        .unwrap();
    click(&ui, &rename);
    assert_eq!(
        sent(),
        vec![Cmd::Rename {
            id: kitchen.id.clone(),
            name: "Cuisine".into()
        }]
    );

    click(&ui, &find(&ui, "Supprimer"));
    assert!(sent().is_empty(), "a confirmation first");
    let confirm = ElementHandle::find_by_accessible_label(&ui, "Supprimer")
        .last()
        .unwrap();
    click(&ui, &confirm);
    assert_eq!(sent(), vec![Cmd::Delete(kitchen.id.clone())]);
    assert_eq!(ui.global::<crate::Home>().get_open_group(), "");
}

#[test]
fn scenes_are_shown_marked_and_edited() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    let scene = |name: &str| {
        home.scenes
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
            .clone()
    };
    click(&ui, &find(&ui, "Scènes"));
    assert!(has(&ui, "Natural light"), "time-based scenes are listed");

    click(&ui, &find(&ui, "Afficher Relax"));
    assert_eq!(
        sent(),
        vec![Cmd::Recall {
            scene: scene("Relax"),
            dynamic: false
        }]
    );
    click(&ui, &find(&ui, "Afficher Sunset en dynamique"));
    assert_eq!(
        sent(),
        vec![Cmd::Recall {
            scene: scene("Sunset"),
            dynamic: true
        }]
    );
    click(&ui, &find(&ui, "Afficher Natural light"));
    assert_eq!(sent(), vec![Cmd::RecallSmart(scene("Natural light"))]);

    // The star: kept in the settings, shown at once.
    let star = find(&ui, "Favori : Relax");
    assert_eq!(star.accessible_checked(), Some(false));
    click(&ui, &star);
    assert_eq!(find(&ui, "Favori : Relax").accessible_checked(), Some(true));
    assert!(sent().is_empty(), "nothing goes to the bridge");

    // The editor: speed, a light's setting, a copy, then the scene deleted.
    click(&ui, &find(&ui, "Modifier Sunset"));
    let g = ui.global::<crate::Home>();
    assert_eq!(g.get_open_scene(), scene("Sunset").as_str());
    find(&ui, "Vitesse de la palette").set_accessible_value("80");
    let cmds = sent();
    assert!(
        matches!(&cmds[..], [Cmd::SceneSpeed(s, v)] if *s == scene("Sunset") && (v - 0.8).abs() < 1e-6),
        "{cmds:?}"
    );
    let sofa = home
        .scene(&scene("Sunset"))
        .unwrap()
        .lights
        .iter()
        .find(|l| l.name == "Sofa")
        .unwrap()
        .light
        .clone();
    click(&ui, &find(&ui, "Allumée dans la scène : Sofa"));
    let cmds = sent();
    assert!(
        matches!(&cmds[..], [Cmd::SceneLight { scene: s, light, on: false, .. }] if *s == scene("Sunset") && *light == sofa),
        "{cmds:?}"
    );
    click(&ui, &find(&ui, "Supprimer"));
    click(&ui, &find(&ui, "Supprimer"));
    assert_eq!(sent(), vec![Cmd::Delete(scene("Sunset"))]);
    assert_eq!(g.get_open_scene(), "");
}

#[test]
fn a_room_captures_a_scene_and_shows_its_favourites_first() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    let living = home.rooms.iter().find(|r| r.name == "Living room").unwrap();
    click(&ui, &find(&ui, "Living room"));
    // Its scenes are there, a click shows one.
    click(&ui, &find(&ui, "Sunset"));
    let sunset = home.scenes.iter().find(|s| s.name == "Sunset").unwrap();
    assert_eq!(
        sent(),
        vec![Cmd::Recall {
            scene: sunset.id.clone(),
            dynamic: false
        }]
    );
    // Marked, it comes first.
    let g = ui.global::<crate::Home>();
    use slint::Model;
    assert_ne!(g.get_group_scenes().row_data(0).unwrap().name, "Sunset");
    click(&ui, &find(&ui, "Favori : Sunset"));
    assert_eq!(g.get_group_scenes().row_data(0).unwrap().name, "Sunset");

    click(&ui, &find(&ui, "Capturer"));
    let field = find(&ui, "Nom");
    field.set_accessible_value("Reading");
    // The dialog's button, over the room's.
    let confirm = ElementHandle::find_by_accessible_label(&ui, "Capturer")
        .last()
        .unwrap();
    click(&ui, &confirm);
    let cmds = sent();
    assert_eq!(
        cmds,
        vec![Cmd::Capture {
            group: living.id.clone(),
            name: "Reading".into()
        }]
    );
}

#[test]
fn devices_are_searched_named_placed_and_removed() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    click(&ui, &find(&ui, "Appareils"));
    assert!(has(&ui, "Dimmer switch"), "switches are listed");

    click(&ui, &find(&ui, "Rechercher des appareils"));
    assert_eq!(sent(), vec![Cmd::SearchDevices(String::new())]);
    click(&ui, &find(&ui, "Ajouter par numéro de série"));
    find(&ui, "Nom").set_accessible_value("abc123 0F0F0F");
    click(&ui, &find(&ui, "Rechercher"));
    assert_eq!(sent(), vec![Cmd::SearchDevices("abc123 0F0F0F".into())]);

    // A lamp's panel: blink it, put it in another room, remove it.
    let lamp = home.devices.iter().find(|d| d.name == "Sofa").unwrap();
    let kitchen = home.rooms.iter().find(|r| r.name == "Kitchen").unwrap();
    click(&ui, &find(&ui, "Sofa"));
    let g = ui.global::<crate::Home>();
    assert_eq!(g.get_open_device(), lamp.id.as_str());
    click(&ui, &find(&ui, "Faire clignoter"));
    assert_eq!(sent(), vec![Cmd::Identify(lamp.id.clone())]);
    click(&ui, &find(&ui, "Kitchen"));
    assert_eq!(
        sent(),
        vec![Cmd::DeviceRoom {
            device: lamp.id.clone(),
            room: kitchen.id.clone()
        }]
    );
    click(&ui, &find(&ui, "Retirer du bridge"));
    assert!(sent().is_empty(), "asked first");
    click(&ui, &find(&ui, "Retirer"));
    assert_eq!(sent(), vec![Cmd::Delete(lamp.id.clone())]);
    assert_eq!(g.get_open_device(), "");
}

#[test]
fn automations_are_switched_and_edited() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    let wake = home
        .automations
        .iter()
        .find(|a| a.name == "Weekday wake up")
        .unwrap()
        .clone();
    let kitchen = home.rooms.iter().find(|r| r.name == "Kitchen").unwrap();
    click(&ui, &find(&ui, "Automatisations"));
    assert!(has(&ui, "Erreur du bridge : no group found"));

    click(&ui, &find(&ui, "Activer ou désactiver Weekday wake up"));
    assert_eq!(sent(), vec![Cmd::Enable(wake.id.clone(), false)]);

    // Its editor: a later hour, Sunday too, and the kitchen.
    click(&ui, &find(&ui, "Ouvrir Weekday wake up"));
    click(&ui, &find(&ui, "Plus : Heure"));
    click(&ui, &find(&ui, "dim."));
    click(&ui, &find(&ui, "Kitchen"));
    let draft = ui.global::<crate::Home>().get_draft();
    assert_eq!(draft.hour, 8);
    assert!(ui.global::<crate::Home>().get_draft_valid());
    click(&ui, &find(&ui, "Enregistrer"));
    let mut form = wake.form.clone();
    form.hour = 8;
    form.days[6] = true;
    form.rooms.push((kitchen.id.clone(), "room".into()));
    assert_eq!(sent(), vec![Cmd::Configure(wake.id.clone(), form)]);
    assert_eq!(ui.global::<crate::Home>().get_open_automation(), "");

    // Cancelled: nothing sent, and the next opening starts from the bridge's settings.
    click(&ui, &find(&ui, "Ouvrir Weekday wake up"));
    click(&ui, &find(&ui, "Living room"));
    assert!(
        !ui.global::<crate::Home>().get_draft_valid(),
        "no room left: cannot be saved"
    );
    click(&ui, &find(&ui, "Annuler"));
    click(&ui, &find(&ui, "Ouvrir Weekday wake up"));
    assert_eq!(ui.global::<crate::Home>().get_draft().hour, 7);
    assert!(ui.global::<crate::Home>().get_draft_valid());

    // Deleted after a confirmation.
    click(&ui, &find(&ui, "Supprimer"));
    assert!(sent().is_empty(), "a confirmation first");
    let confirm = ElementHandle::find_by_accessible_label(&ui, "Supprimer")
        .last()
        .unwrap();
    click(&ui, &confirm);
    assert_eq!(sent(), vec![Cmd::Delete(wake.id.clone())]);

    // A template without an editor: its settings shown, nothing to save.
    click(&ui, &find(&ui, "Ouvrir Living room daylight"));
    assert!(!has(&ui, "Enregistrer"));
    assert!(
        ui.global::<crate::Home>()
            .get_draft()
            .configuration
            .contains("natural")
    );
    click(&ui, &find(&ui, "Fermer"));
    assert!(sent().is_empty());
}

#[test]
fn an_automation_is_made_from_a_template() {
    use crate::link::Cmd;
    let (ui, mut sent, home) = home();
    let timer = home
        .templates
        .iter()
        .find(|t| t.template == hue::automation::Template::Timer)
        .unwrap()
        .script
        .clone();
    let kitchen = home.rooms.iter().find(|r| r.name == "Kitchen").unwrap();
    click(&ui, &find(&ui, "Automatisations"));
    click(&ui, &find(&ui, "Nouvelle automatisation"));
    click(&ui, &find(&ui, "Timer"));
    assert_eq!(ui.global::<crate::Home>().get_new_script(), timer.as_str());
    assert!(!ui.global::<crate::Home>().get_draft_valid(), "no room yet");
    ElementHandle::find_by_accessible_label(&ui, "Nom")
        .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::TextInput))
        .unwrap()
        .set_accessible_value("Tea");
    click(&ui, &find(&ui, "Kitchen"));
    click(&ui, &find(&ui, "Plus : Durée"));
    click(&ui, &find(&ui, "Créer"));
    let cmds = sent();
    let [Cmd::NewAutomation { script, name, form }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!((script, name.as_str()), (&timer, "Tea"));
    assert_eq!(form.minutes, 15);
    assert_eq!(form.rooms, vec![(kitchen.id.clone(), "room".to_owned())]);
    assert_eq!(ui.global::<crate::Home>().get_new_script(), "");
}

#[test]
fn start_at_login_and_updates_are_settings() {
    let (ui, saved) = window();
    click(&ui, &find(&ui, "Réglages"));
    assert!(!ui.global::<Prefs>().get_autostart(), "off by default");
    assert!(ui.global::<Prefs>().get_updates(), "on by default");
    let switch = |label: &str| {
        ElementHandle::find_by_accessible_label(&ui, label)
            .last()
            .unwrap()
    };
    click(&ui, &switch("Lancer LightDeck à l'ouverture de session"));
    assert!(saved.borrow().last().unwrap().autostart);
    click(&ui, &switch("Rechercher les mises à jour au démarrage"));
    assert!(!saved.borrow().last().unwrap().updates);
    assert!(!ui.global::<Prefs>().get_updates());
}
