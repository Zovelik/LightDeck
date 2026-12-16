//! Screenshots of the window, drawn by Slint's software renderer without a screen, for
//! the self-check of docs/UI-GUIDELINES.md (and the website): every screen at three window
//! sizes, dark and light, French and English, from the simulated bridge's installation.
//!
//! Not part of the normal tests (it takes the whole process's Slint platform):
//! `cargo test -p lightdeck shots -- --ignored --test-threads=1`
//! writes BMP files to `target/shots/`.

use std::path::PathBuf;
use std::rc::Rc;

use hue::State;
use serde_json::json;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};

use crate::config::Config;
use crate::home::{self, Intents};
use crate::link::{Candidate, Row, Status, Step, View};
use crate::{AppWindow, Home};

struct Shots(Rc<MinimalSoftwareWindow>);

impl Platform for Shots {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

/// The simulated bridge's installation, with a colour, an effect and a lamp that does
/// not answer, so every look shows.
fn demo() -> State {
    let mut ids = fake_bridge::demo::Ids::default();
    let mut state =
        State::from_resources(fake_bridge::demo::resources(&mut ids, "001788fffe00c0de"));
    let light = |s: &State, name: &str| s.find_light(name).unwrap();
    let sofa = light(&state, "Sofa");
    state.patch(
        &sofa.id,
        &json!({"color": {"xy": {"x": 0.62, "y": 0.33}},
                "color_temperature": {"mirek": null, "mirek_valid": false}}),
    );
    let floor = light(&state, "Floor lamp");
    state.patch(&floor.id, &json!({"effects": {"status": "candle"}}));
    let ceiling = light(&state, "Ceiling");
    let link = state
        .zigbee_connectivity()
        .into_iter()
        .find(|z| z.owner.rid == ceiling.owner.rid)
        .unwrap();
    state.patch(&link.id, &json!({"status": "connectivity_issue"}));
    state
}

fn save(path: &PathBuf, w: u32, h: u32, px: &[Rgb8Pixel]) {
    // A 24-bit BMP, rows bottom-up, padded to 4 bytes.
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut out = Vec::with_capacity(size as usize);
    out.extend(b"BM");
    out.extend(size.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend([0u8; 24]);
    for y in (0..h).rev() {
        let start = out.len();
        for x in 0..w {
            let p = px[(y * w + x) as usize];
            out.extend([p.b, p.g, p.r]);
        }
        out.resize(start + row as usize, 0);
    }
    std::fs::write(path, out).unwrap();
}

#[test]
#[ignore = "draws the screenshots; run alone"]
fn shots() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Shots(window.clone()))).unwrap();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/shots");
    std::fs::create_dir_all(&dir).unwrap();

    let ui = AppWindow::new().unwrap();
    let state = demo();
    let mut view = View {
        status: Status::Connected,
        bridge_name: "Hue Bridge".into(),
        lights: state.lights().len(),
        rooms: state.rooms().len(),
        home: home::build(&state, &Intents::default(), &[]),
        ..View::default()
    };
    let living = view
        .home
        .rooms
        .iter()
        .find(|r| r.name == "Living room")
        .unwrap()
        .clone();
    let sofa = living
        .lights
        .iter()
        .find(|l| l.name == "Sofa")
        .unwrap()
        .id
        .clone();
    // A search running, one lamp just found.
    view.home.searching = true;
    let found = view
        .home
        .devices
        .iter()
        .position(|d| d.kind == home::Kind::Lamp)
        .unwrap();
    let mut new = view.home.devices.remove(found);
    new.new = true;
    let new_id = new.id.clone();
    view.home.devices.insert(0, new);
    let sunset = view
        .home
        .scenes
        .iter()
        .find(|s| s.name == "Sunset")
        .unwrap()
        .id
        .clone();
    let relax = view
        .home
        .scenes
        .iter()
        .find(|s| s.name == "Relax")
        .unwrap()
        .id
        .clone();
    let automation = |name: &str| {
        view.home
            .automations
            .iter()
            .find(|a| a.name == name)
            .unwrap()
            .id
            .clone()
    };
    let (wake, daylight) = (
        automation("Weekday wake up"),
        automation("Living room daylight"),
    );
    // The bridges: two added; the assistant finding them, then waiting for the link
    // button of the second one.
    let row = |id: &str, name: &str, address: &str, active: bool| Row {
        id: id.into(),
        name: name.into(),
        address: address.into(),
        active,
    };
    let mut bridges = view.clone();
    bridges.bridges = vec![
        row("001788fffe00c0de", "Hue Bridge", "192.168.1.20", true),
        row("001788fffe00beef", "Garden house", "192.168.1.31", false),
    ];
    let mut search = bridges.clone();
    search.bridges.truncate(1);
    search.adding = true;
    search.step = Step::Search;
    search.found = vec![
        Candidate {
            id: "001788fffe00c0de".into(),
            name: "Hue Bridge".into(),
            model: "BSB002".into(),
            address: "192.168.1.20".into(),
            signed: true,
            known: true,
        },
        Candidate {
            id: "001788fffe00beef".into(),
            name: "Garden house".into(),
            model: "BSB002".into(),
            address: "192.168.1.31".into(),
            signed: true,
            known: false,
        },
    ];
    let mut press = search.clone();
    press.step = Step::Press;
    press.candidate = "Garden house".into();
    press.seconds_left = 24;
    let bridge_views = [
        ("bridges", bridges),
        ("add-search", search),
        ("add-press", press),
    ];

    let (handle, _sent) = crate::link::recorder();
    crate::wire(&ui, handle);
    ui.show().unwrap();

    let mut n = 0;
    for (lang, lang_name) in [("fr", "fr"), ("en", "en")] {
        for (theme, theme_name) in [("dark", "dark"), ("light", "light")] {
            crate::setup(
                &ui,
                Config {
                    language: lang.into(),
                    theme: theme.into(),
                    favourites: vec![relax.clone()],
                    ..Config::default()
                },
                |_| {},
            );
            crate::show(&ui, &view);
            for (w, h) in [(1080, 600), (1280, 860), (1920, 1080)] {
                window.set_size(PhysicalSize::new(w, h));
                window.dispatch_event(WindowEvent::Resized {
                    size: slint::LogicalSize::new(w as f32, h as f32),
                });
                let g = ui.global::<Home>();
                let screens: [(&str, i32, &str, &str, &str, &str, &str); 12] = [
                    ("rooms", 0, "", "", "", "", ""),
                    ("zones", 1, "", "", "", "", ""),
                    ("room", 0, living.id.as_str(), "", "", "", ""),
                    ("colour", 0, living.id.as_str(), sofa.as_str(), "", "", ""),
                    ("scenes", 2, "", "", "", "", ""),
                    ("scene", 2, "", "", sunset.as_str(), "", ""),
                    ("automations", 3, "", "", "", "", ""),
                    ("automation", 3, "", "", "", "", wake.as_str()),
                    ("automation-read-only", 3, "", "", "", "", daylight.as_str()),
                    ("devices", 4, "", "", "", "", ""),
                    ("device", 4, "", "", "", new_id.as_str(), ""),
                    ("settings", 5, "", "", "", "", ""),
                ];
                for (name, page, group, light, scene, device, automation) in screens {
                    ui.set_page(page);
                    g.set_open_group(group.into());
                    g.set_open_light(light.into());
                    g.set_open_scene(scene.into());
                    g.set_open_device(device.into());
                    g.set_open_automation(automation.into());
                    g.invoke_opened();
                    slint::platform::update_timers_and_animations();
                    let mut px = vec![Rgb8Pixel::default(); (w * h) as usize];
                    window.request_redraw();
                    window.draw_if_needed(|r| {
                        r.render(&mut px, w as usize);
                    });
                    let file = dir.join(format!("{name}-{w}x{h}-{theme_name}-{lang_name}.bmp"));
                    save(&file, w, h, &px);
                    n += 1;
                }
                // The settings page with the bridges' views; the last screen above
                // left it open.
                for (name, v) in &bridge_views {
                    crate::show(&ui, v);
                    slint::platform::update_timers_and_animations();
                    let mut px = vec![Rgb8Pixel::default(); (w * h) as usize];
                    window.request_redraw();
                    window.draw_if_needed(|r| {
                        r.render(&mut px, w as usize);
                    });
                    let file = dir.join(format!("{name}-{w}x{h}-{theme_name}-{lang_name}.bmp"));
                    save(&file, w, h, &px);
                    n += 1;
                }
                crate::show(&ui, &view);
            }
        }
    }
    assert_eq!(n, 180);
}
