//! The link against the simulated bridge: adding a bridge (signed or self-signed
//! certificate, link button in time or not), reconnecting, finding a bridge that moved,
//! forgetting one.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake_bridge::{CertKind, FakeBridge, Options as FakeOptions};
use keyring_core::CredentialStore;
use tokio::sync::watch;

use super::*;

struct Setup {
    dir: PathBuf,
    keyring: Arc<CredentialStore>,
    roots: Roots,
    /// What the network search finds.
    announced: Arc<Mutex<Vec<Found>>>,
}

impl Setup {
    fn new(name: &str, roots: Roots) -> Self {
        let dir =
            std::env::temp_dir().join(format!("lightdeck-link-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self {
            dir,
            keyring: keyring_core::mock::Store::new().unwrap(),
            roots,
            announced: Arc::default(),
        }
    }

    fn announce(&self, fake: &FakeBridge) {
        self.announced.lock().unwrap().push(Found {
            id: Some(fake.bridge_id.clone()),
            name: "Hue Bridge - 00C0DE".into(),
            address: fake.address(),
        });
    }

    fn options(&self, pairing: Duration) -> Options {
        let announced = self.announced.clone();
        Options {
            bridges_file: self.dir.join("bridges.toml"),
            secrets: Secrets::with(Some(self.keyring.clone()), self.dir.join("secrets.toml")),
            roots: self.roots.clone(),
            discover: Arc::new(move |_, _| Ok(announced.lock().unwrap().clone())),
            search_window: Duration::from_millis(10),
            pairing_window: pairing,
            instance: "test".into(),
        }
    }

    fn start(&self, pairing: Duration) -> Running {
        let (tx, rx) = watch::channel(View::default());
        let handle = start(self.options(pairing), move |v| {
            let _ = tx.send(v);
        });
        Running { handle, rx }
    }

    fn saved(&self) -> Bridges {
        Bridges::load(&self.dir.join("bridges.toml"))
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Running {
    handle: Handle,
    rx: watch::Receiver<View>,
}

impl Running {
    /// The first view that satisfies `ok`.
    async fn until(&mut self, what: &str, ok: impl Fn(&View) -> bool) -> View {
        let found = tokio::time::timeout(Duration::from_secs(15), self.rx.wait_for(|v| ok(v)))
            .await
            .ok()
            .and_then(|r| r.ok().map(|v| v.clone()));
        match found {
            Some(v) => v,
            None => panic!("never got {what}; last view: {:#?}", *self.rx.borrow()),
        }
    }
}

async fn fake(cert: CertKind) -> FakeBridge {
    FakeBridge::start(FakeOptions {
        cert,
        ..FakeOptions::default()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn adds_a_signed_bridge_found_on_the_network() {
    let fake = fake(CertKind::SignedByTestCa).await;
    let setup = Setup::new(
        "signed",
        Roots::from_pem(fake.ca_pem.as_deref().unwrap()).unwrap(),
    );
    setup.announce(&fake);
    let mut link = setup.start(PAIRING_WINDOW);

    // Nothing added yet: the assistant opens and searches by itself.
    let v = link
        .until("the bridge found", |v| {
            v.adding && !v.searching && !v.found.is_empty()
        })
        .await;
    let c = &v.found[0];
    assert!(c.signed && !c.known);
    assert_eq!(c.id, fake.bridge_id);

    link.handle.send(Cmd::Connect(c.address.clone()));
    link.until("the link button screen", |v| {
        v.step == Step::Press && v.seconds_left > 0
    })
    .await;
    fake.press_button();
    let v = link
        .until("connected", |v| {
            v.status == Status::Connected && v.lights > 0
        })
        .await;
    assert!(!v.adding);
    assert_eq!((v.lights, v.rooms), (5, 2));
    assert_eq!(v.bridges.len(), 1);
    assert!(v.bridges[0].active);
    assert!(!v.keys_in_file);

    let saved = setup.saved();
    assert_eq!(saved.active.as_deref(), Some(fake.bridge_id.as_str()));
    assert_eq!(
        saved.list[0].pin, None,
        "trusted through Signify's authorities"
    );
    let secrets = Secrets::with(Some(setup.keyring.clone()), setup.dir.join("secrets.toml"));
    assert!(secrets.get(&fake.bridge_id).is_some());

    // Searching again shows it as already added.
    link.handle.send(Cmd::Add);
    let v = link
        .until("the bridge found again", |v| {
            v.adding && !v.searching && !v.found.is_empty()
        })
        .await;
    assert!(v.found[0].known);
    assert_eq!(
        v.status,
        Status::Connected,
        "the assistant leaves the connection alone"
    );
    link.handle.send(Cmd::Cancel);
    link.until("the assistant closed", |v| !v.adding).await;

    // Live: a light switched on the bridge reaches the counts' source, the state.
    drop(link);
    // A new start connects at once to the saved bridge.
    let mut again = setup.start(PAIRING_WINDOW);
    let v = again
        .until("connected again", |v| v.status == Status::Connected)
        .await;
    assert!(!v.adding);
}

#[tokio::test]
async fn a_self_signed_bridge_is_added_once_its_certificate_is_accepted() {
    let fake = fake(CertKind::SelfSigned).await;
    let setup = Setup::new("pinned", Roots::signify());
    let mut link = setup.start(PAIRING_WINDOW);
    link.until("an empty search", |v| v.adding && !v.searching)
        .await;

    link.handle.send(Cmd::Connect(fake.address()));
    let v = link
        .until("the certificate to accept", |v| v.step == Step::Trust)
        .await;
    assert_eq!(
        v.fingerprint.replace('\n', ":"),
        fingerprint_text(&fake.fingerprint)
    );
    assert_eq!(v.fingerprint.lines().count(), 2);
    // Nothing is asked of the bridge before the user accepts.
    link.handle.send(Cmd::RetryPairing);
    link.handle.send(Cmd::AcceptCertificate);
    link.until("the link button screen", |v| v.step == Step::Press)
        .await;
    fake.press_button();
    link.until("connected", |v| v.status == Status::Connected)
        .await;
    assert_eq!(
        setup.saved().list[0].pin.as_deref(),
        Some(fingerprint_text(&fake.fingerprint).as_str())
    );
}

#[tokio::test]
async fn the_link_button_in_time_or_again() {
    let fake = fake(CertKind::SelfSigned).await;
    let setup = Setup::new("timeout", Roots::signify());
    let mut link = setup.start(Duration::from_millis(1500));
    link.until("an empty search", |v| v.adding && !v.searching)
        .await;
    link.handle.send(Cmd::Connect(fake.address()));
    link.until("the certificate", |v| v.step == Step::Trust)
        .await;
    link.handle.send(Cmd::AcceptCertificate);
    let v = link
        .until("the time over", |v| v.problem == Problem::ButtonTimeout)
        .await;
    assert_eq!(v.seconds_left, 0);
    assert!(setup.saved().list.is_empty());

    link.handle.send(Cmd::RetryPairing);
    link.until("waiting again", |v| {
        v.step == Step::Press && v.problem == Problem::None
    })
    .await;
    fake.press_button();
    link.until("connected", |v| v.status == Status::Connected)
        .await;
}

#[tokio::test]
async fn wrong_addresses_are_explained() {
    let setup = Setup::new("wrong", Roots::signify());
    let mut link = setup.start(PAIRING_WINDOW);
    link.until("an empty search", |v| v.adding && !v.searching)
        .await;
    link.handle.send(Cmd::Connect("http://x/y".into()));
    link.until("a bad address", |v| v.problem == Problem::Address)
        .await;
    // A port nothing listens on.
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    link.handle.send(Cmd::Connect(free.to_string()));
    link.until("no answer", |v| v.problem == Problem::NoAnswer && !v.busy)
        .await;
}

#[tokio::test]
async fn a_bridge_that_moved_is_found_again_by_its_id() {
    let fake = fake(CertKind::SelfSigned).await;
    let setup = Setup::new("moved", Roots::signify());
    let mut link = setup.start(PAIRING_WINDOW);
    link.until("an empty search", |v| v.adding && !v.searching)
        .await;
    link.handle.send(Cmd::Connect(fake.address()));
    link.until("the certificate", |v| v.step == Step::Trust)
        .await;
    link.handle.send(Cmd::AcceptCertificate);
    link.until("the link button screen", |v| v.step == Step::Press)
        .await;
    fake.press_button();
    link.until("connected", |v| v.status == Status::Connected)
        .await;
    drop(link);

    // Saved at an address where nothing answers now; mDNS knows the right one.
    let mut saved = setup.saved();
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    saved.list[0].address = free.to_string();
    saved.save(&setup.dir.join("bridges.toml")).unwrap();
    setup.announce(&fake);

    let mut link = setup.start(PAIRING_WINDOW);
    link.until("unreachable", |v| v.status == Status::Unreachable)
        .await;
    link.until("connected at the new address", |v| {
        v.status == Status::Connected
    })
    .await;
    assert_eq!(setup.saved().list[0].address, fake.address());
}

#[tokio::test]
async fn forgetting_the_bridge_drops_its_keys() {
    let fake = fake(CertKind::SelfSigned).await;
    let setup = Setup::new("forget", Roots::signify());
    let mut link = setup.start(PAIRING_WINDOW);
    link.until("an empty search", |v| v.adding && !v.searching)
        .await;
    link.handle.send(Cmd::Connect(fake.address()));
    link.until("the certificate", |v| v.step == Step::Trust)
        .await;
    link.handle.send(Cmd::AcceptCertificate);
    link.until("the link button screen", |v| v.step == Step::Press)
        .await;
    fake.press_button();
    link.until("connected", |v| v.status == Status::Connected)
        .await;

    link.handle.send(Cmd::Forget(fake.bridge_id.clone()));
    let v = link
        .until("no bridge", |v| {
            v.status == Status::None && v.bridges.is_empty()
        })
        .await;
    assert!(v.bridge_name.is_empty());
    assert!(setup.saved().list.is_empty());
    let secrets = Secrets::with(Some(setup.keyring.clone()), setup.dir.join("secrets.toml"));
    assert!(secrets.get(&fake.bridge_id).is_none());
}

#[tokio::test]
async fn a_changed_certificate_blocks_the_connection() {
    let fake = fake(CertKind::SelfSigned).await;
    let setup = Setup::new("changed", Roots::signify());
    let mut link = setup.start(PAIRING_WINDOW);
    link.until("an empty search", |v| v.adding && !v.searching)
        .await;
    link.handle.send(Cmd::Connect(fake.address()));
    link.until("the certificate", |v| v.step == Step::Trust)
        .await;
    link.handle.send(Cmd::AcceptCertificate);
    link.until("the link button screen", |v| v.step == Step::Press)
        .await;
    fake.press_button();
    link.until("connected", |v| v.status == Status::Connected)
        .await;
    drop(link);

    // As if the bridge now showed another certificate than the one accepted.
    let mut saved = setup.saved();
    let mut other = fake.fingerprint;
    other[0] ^= 1;
    saved.list[0].pin = Some(fingerprint_text(&other));
    saved.save(&setup.dir.join("bridges.toml")).unwrap();
    let mut link = setup.start(PAIRING_WINDOW);
    link.until("blocked", |v| v.status == Status::CertificateChanged)
        .await;
}

#[tokio::test]
async fn several_bridges_one_in_use() {
    let first = fake(CertKind::SelfSigned).await;
    let second = FakeBridge::start(FakeOptions {
        bridge_id: "001788fffe00beef".into(),
        ..FakeOptions::default()
    })
    .await
    .unwrap();
    let setup = Setup::new("several", Roots::signify());
    let mut link = setup.start(PAIRING_WINDOW);
    for fake in [&first, &second] {
        link.handle.send(Cmd::Add);
        link.until("an empty search", |v| v.adding && !v.searching)
            .await;
        link.handle.send(Cmd::Connect(fake.address()));
        link.until("the certificate", |v| v.step == Step::Trust)
            .await;
        link.handle.send(Cmd::AcceptCertificate);
        link.until("the link button screen", |v| v.step == Step::Press)
            .await;
        fake.press_button();
        let id = fake.bridge_id.clone();
        link.until("connected to the new one", move |v| {
            v.status == Status::Connected && v.bridges.iter().any(|b| b.active && b.id == id)
        })
        .await;
    }
    assert_eq!(setup.saved().list.len(), 2);

    link.handle.send(Cmd::Use(first.bridge_id.clone()));
    let id = first.bridge_id.clone();
    link.until("back to the first", move |v| {
        v.status == Status::Connected && v.bridges.iter().any(|b| b.active && b.id == id)
    })
    .await;
    assert_eq!(
        setup.saved().active.as_deref(),
        Some(first.bridge_id.as_str())
    );
}

/// A link connected to a new simulated bridge, its installation shown.
async fn connected(name: &str) -> (FakeBridge, Setup, Running) {
    let fake = fake(CertKind::SignedByTestCa).await;
    let setup = Setup::new(
        name,
        Roots::from_pem(fake.ca_pem.as_deref().unwrap()).unwrap(),
    );
    setup.announce(&fake);
    let mut link = setup.start(PAIRING_WINDOW);
    let v = link
        .until("the bridge found", |v| !v.searching && !v.found.is_empty())
        .await;
    link.handle.send(Cmd::Connect(v.found[0].address.clone()));
    link.until("the link button screen", |v| v.step == Step::Press)
        .await;
    fake.press_button();
    link.until("the rooms shown", |v| {
        v.status == Status::Connected && v.home.rooms.len() == 2
    })
    .await;
    (fake, setup, link)
}

fn room<'a>(v: &'a View, name: &str) -> &'a home::GroupView {
    v.home
        .rooms
        .iter()
        .chain(&v.home.zones)
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no room {name}"))
}

#[tokio::test]
async fn lights_and_rooms_are_commanded() {
    let (fake, _setup, mut link) = connected("control").await;
    let v = link.rx.borrow().clone();
    let kitchen = room(&v, "Kitchen").clone();
    assert!(!kitchen.on);
    assert_eq!(kitchen.lights.len(), 2);

    // The room on: shown at once, the bridge confirms, its lights follow.
    link.handle
        .send(Cmd::Group(kitchen.grouped.clone(), LightUpdate::on(true)));
    let v = link
        .until("the kitchen on, waiting", |v| room(v, "Kitchen").on)
        .await;
    assert!(room(&v, "Kitchen").lights.iter().all(|l| l.on), "at once");
    link.until("confirmed", |v| {
        let k = room(v, "Kitchen");
        k.on && !k.pending
    })
    .await;
    assert_eq!(fake.resource(&kitchen.grouped).unwrap()["on"]["on"], true);

    // One light: a colour, then an effect.
    let counter = kitchen.lights[0].id.clone();
    link.handle
        .send(Cmd::Light(counter.clone(), LightUpdate::xy(0.2, 0.3)));
    link.until("the colour confirmed", |v| {
        let l = v.home.light(&counter).unwrap();
        !l.pending && l.xy.is_some_and(|p| (p.x - 0.2).abs() < 0.01) && l.kelvin.is_none()
    })
    .await;
    link.handle
        .send(Cmd::Light(counter.clone(), LightUpdate::effect("fire")));
    link.until("the effect confirmed", |v| {
        let l = v.home.light(&counter).unwrap();
        !l.pending && l.effect == "fire"
    })
    .await;

    // A command the bridge refuses: a notice.
    link.handle
        .send(Cmd::Light("no-such-light".into(), LightUpdate::on(true)));
    link.until("the notice", |v| v.notice == Notice::Refused)
        .await;
}

#[tokio::test]
async fn rooms_are_created_renamed_filled_and_deleted() {
    let (fake, _setup, mut link) = connected("rooms").await;
    link.handle.send(Cmd::Create {
        zone: false,
        name: "  Office  ".into(),
    });
    let v = link
        .until("the new room", |v| v.home.rooms.len() == 3)
        .await;
    let office = room(&v, "Office").clone();
    assert!(office.lights.is_empty());
    assert!(!office.grouped.is_empty(), "with its grouped_light");

    link.handle.send(Cmd::Rename {
        id: office.id.clone(),
        name: "Study".into(),
    });
    link.until("renamed", |v| {
        v.home.group(&office.id).is_some_and(|g| g.name == "Study")
    })
    .await;

    // A light moves in: out of its room, into the new one.
    let sofa = v
        .home
        .rooms
        .iter()
        .flat_map(|r| &r.lights)
        .find(|l| l.name == "Sofa")
        .unwrap()
        .id
        .clone();
    link.handle.send(Cmd::MoveLight {
        light: sofa.clone(),
        to: office.id.clone(),
    });
    let v = link
        .until("moved", |v| {
            let study = v.home.group(&office.id).unwrap();
            study.lights.len() == 1 && !study.pending && !room(v, "Living room").pending
        })
        .await;
    assert_eq!(room(&v, "Living room").lights.len(), 2);
    assert_eq!(
        fake.resource(&office.id).unwrap()["children"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Into the zone, then out of it.
    let zone = v.home.zones[0].clone();
    link.handle.send(Cmd::LeaveZone {
        zone: zone.id.clone(),
        light: sofa.clone(),
    });
    link.until("out of the zone", |v| {
        let z = v.home.group(&zone.id).unwrap();
        z.lights.len() == 4 && !z.pending
    })
    .await;
    link.handle.send(Cmd::MoveLight {
        light: sofa.clone(),
        to: zone.id.clone(),
    });
    link.until("back in the zone", |v| {
        let z = v.home.group(&zone.id).unwrap();
        z.lights.len() == 5 && !z.pending
    })
    .await;

    link.handle.send(Cmd::Delete(office.id.clone()));
    let v = link
        .until("deleted", |v| v.home.group(&office.id).is_none())
        .await;
    assert_eq!(v.home.rooms.len(), 2);
    link.until("gone from the bridge", |_| {
        fake.resource(&office.id).is_none()
    })
    .await;
}

#[test]
fn names_as_the_bridge_takes_them() {
    assert_eq!(clean_name("  Office "), Some("Office".into()));
    assert_eq!(clean_name("   "), None);
    assert_eq!(clean_name(&"x".repeat(40)).unwrap().len(), NAME_MAX);
}

/// Waits for a resource to leave the simulated bridge.
async fn gone(fake: &FakeBridge, id: &str) {
    for _ in 0..100 {
        if fake.resource(id).is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{id} still on the bridge");
}

#[tokio::test]
async fn scenes_are_captured_recalled_edited_and_deleted() {
    let (fake, _setup, mut link) = connected("scenes").await;
    let v = link.rx.borrow().clone();
    let living = room(&v, "Living room").clone();
    let scene = |v: &View, name: &str| v.home.scenes.iter().find(|s| s.name == name).cloned();

    // A new scene, from how the living room's lights are now.
    link.handle.send(Cmd::Capture {
        group: living.id.clone(),
        name: " Breakfast ".into(),
    });
    let v = link
        .until("the new scene", |v| scene(v, "Breakfast").is_some())
        .await;
    let breakfast = scene(&v, "Breakfast").unwrap();
    assert_eq!(breakfast.group, living.id);
    // Its reachable lights, as they are.
    assert_eq!(
        breakfast.lights.len(),
        living.lights.iter().filter(|l| l.reachable).count()
    );

    // Recalled: shown at once, the bridge confirms; the other scene of the room ends.
    let relax = scene(&v, "Relax").unwrap();
    link.handle.send(Cmd::Recall {
        scene: relax.id.clone(),
        dynamic: false,
    });
    link.until("relax shown", |v| {
        scene(v, "Relax").is_some_and(|s| s.active && !s.pending)
    })
    .await;
    link.handle.send(Cmd::Recall {
        scene: breakfast.id.clone(),
        dynamic: false,
    });
    let v = link
        .until("breakfast shown", |v| {
            scene(v, "Breakfast").is_some_and(|s| s.active && !s.pending)
        })
        .await;
    assert!(!scene(&v, "Relax").unwrap().active);

    // A light set off in it, its palette taken from the lights, then its speed.
    let first = breakfast.lights[0].light.clone();
    link.handle.send(Cmd::SceneLight {
        scene: breakfast.id.clone(),
        light: first.clone(),
        on: false,
        brightness: 50.0,
    });
    link.until("the light off in the scene", |v| {
        scene(v, "Breakfast")
            .is_some_and(|s| !s.pending && s.lights.iter().any(|l| l.light == first && !l.on))
    })
    .await;
    link.handle
        .send(Cmd::PaletteFromLights(breakfast.id.clone()));
    link.until("a palette", |v| {
        scene(v, "Breakfast").is_some_and(|s| !s.pending && !s.palette.is_empty())
    })
    .await;
    link.handle
        .send(Cmd::SceneSpeed(breakfast.id.clone(), 0.25));
    link.until("the speed", |v| {
        scene(v, "Breakfast").is_some_and(|s| !s.pending && (s.speed - 0.25).abs() < 1e-9)
    })
    .await;
    link.handle.send(Cmd::Recall {
        scene: breakfast.id.clone(),
        dynamic: true,
    });
    link.until("dynamic", |v| {
        scene(v, "Breakfast").is_some_and(|s| s.dynamic_active && !s.pending)
    })
    .await;
    assert_eq!(
        fake.resource(&breakfast.id).unwrap()["speed"],
        serde_json::json!(0.25)
    );

    // A copy keeps the palette; renamed; then deleted.
    link.handle.send(Cmd::Duplicate {
        scene: breakfast.id.clone(),
        name: "Brunch".into(),
    });
    let v = link
        .until("the copy", |v| scene(v, "Brunch").is_some())
        .await;
    let brunch = scene(&v, "Brunch").unwrap();
    assert!(!brunch.palette.is_empty());
    link.handle.send(Cmd::Rename {
        id: brunch.id.clone(),
        name: "Late breakfast".into(),
    });
    link.until("renamed", |v| scene(v, "Late breakfast").is_some())
        .await;
    link.handle.send(Cmd::Delete(brunch.id.clone()));
    link.until("deleted", |v| scene(v, "Late breakfast").is_none())
        .await;
    gone(&fake, &brunch.id).await;

    // The time-based scene starts.
    let smart = scene(&v, "Natural light").unwrap();
    assert!(smart.smart && !smart.active);
    link.handle.send(Cmd::RecallSmart(smart.id.clone()));
    link.until("natural light on", |v| {
        scene(v, "Natural light").is_some_and(|s| s.active && !s.pending)
    })
    .await;
}

#[tokio::test]
async fn devices_are_found_placed_and_removed() {
    let (fake, _setup, mut link) = connected("devices").await;
    let v = link.rx.borrow().clone();
    assert_eq!(v.home.devices.len(), 6, "the bridge itself left out");
    let switch = v
        .home
        .devices
        .iter()
        .find(|d| d.name == "Dimmer switch")
        .unwrap()
        .clone();
    assert_eq!(switch.kind, home::Kind::Switch);
    assert_eq!(switch.battery, Some(87));
    assert!(switch.room.is_empty());

    // A wrong serial number: a notice, no search.
    link.handle.send(Cmd::SearchDevices("12345".into()));
    link.until("the notice", |v| v.notice == Notice::BadSerial)
        .await;

    // A search: the new lamp appears, marked new, first.
    link.handle.send(Cmd::SearchDevices("abc123".into()));
    let v = link
        .until("the new lamp", |v| {
            v.home.devices.len() == 7 && v.home.devices[0].new && !v.home.searching
        })
        .await;
    let lamp = v.home.devices[0].clone();
    assert_eq!(lamp.kind, home::Kind::Lamp);

    // Made to blink, named, put in a room, seen to.
    link.handle.send(Cmd::Identify(lamp.id.clone()));
    link.handle.send(Cmd::Rename {
        id: lamp.id.clone(),
        name: "Hall".into(),
    });
    link.until("named", |v| {
        v.home.device(&lamp.id).is_some_and(|d| d.name == "Hall")
    })
    .await;
    let kitchen = room(&v, "Kitchen").clone();
    link.handle.send(Cmd::DeviceRoom {
        device: lamp.id.clone(),
        room: kitchen.id.clone(),
    });
    let v = link
        .until("in the kitchen", |v| {
            v.home
                .device(&lamp.id)
                .is_some_and(|d| d.room == kitchen.id && !d.pending)
                && !room(v, "Kitchen").pending
        })
        .await;
    assert_eq!(room(&v, "Kitchen").lights.len(), kitchen.lights.len() + 1);
    link.handle.send(Cmd::Settled(lamp.id.clone()));
    link.handle.send(Cmd::Identify(lamp.id.clone()));
    link.until("no longer new", |v| {
        v.home.device(&lamp.id).is_some_and(|d| !d.new)
    })
    .await;

    // The switch moves to the living room: out of no room, into one.
    let living = room(&v, "Living room").clone();
    link.handle.send(Cmd::DeviceRoom {
        device: switch.id.clone(),
        room: living.id.clone(),
    });
    link.until("the switch placed", |v| {
        v.home
            .device(&switch.id)
            .is_some_and(|d| d.room == living.id)
            && !room(v, "Living room").pending
    })
    .await;

    // Removed: gone from the bridge, and from its room.
    link.handle.send(Cmd::Delete(lamp.id.clone()));
    let v = link
        .until("removed", |v| {
            v.home.device(&lamp.id).is_none() && !room(v, "Kitchen").pending
        })
        .await;
    link.until("the kitchen as before", |v| {
        room(v, "Kitchen").lights.len() == kitchen.lights.len()
    })
    .await;
    gone(&fake, &lamp.id).await;
    assert_eq!(v.home.devices.len(), 6);
}

#[test]
fn serial_numbers_are_checked() {
    assert_eq!(serials(""), Some(vec![]));
    assert_eq!(
        serials(" abc123, 0f0F0f "),
        Some(vec!["ABC123".to_string(), "0F0F0F".to_string()])
    );
    assert_eq!(serials("abc12"), None);
    assert_eq!(serials("abcdeg"), None);
    assert_eq!(serials(&"abc123 ".repeat(11)), None);
}

#[tokio::test]
async fn automations_are_switched_set_created_renamed_and_deleted() {
    use hue::automation::Template;
    let (fake, _setup, mut link) = connected("automations").await;
    let v = link
        .until("the automations", |v| v.home.automations.len() == 7)
        .await;
    let auto = |v: &View, name: &str| {
        v.home
            .automations
            .iter()
            .find(|a| a.name == name)
            .cloned()
            .unwrap_or_else(|| panic!("no automation {name}"))
    };
    let wake = auto(&v, "Weekday wake up");
    assert_eq!(wake.template, Some(Template::WakeUp));
    assert_eq!((wake.form.hour, wake.form.minute), (7, 0));
    assert_eq!(wake.rooms, vec!["Living room".to_owned()]);
    let old = auto(&v, "Old daylight");
    assert_eq!(old.template, None, "natural light: read-only");
    assert_eq!(old.status, "errored");
    assert_eq!(old.last_error, "no group found");
    assert_eq!(
        v.home.templates.len(),
        4,
        "the templates with an editor that creates"
    );

    // Off: shown at once, the bridge confirms.
    link.handle.send(Cmd::Enable(wake.id.clone(), false));
    link.until("disabled", |v| {
        let a = auto(v, "Weekday wake up");
        !a.enabled && a.status == "disabled" && !a.pending
    })
    .await;
    assert_eq!(fake.resource(&wake.id).unwrap()["enabled"], false);

    // A new time and another room: only those change; the rest of the settings stay.
    let kitchen = room(&v, "Kitchen").id.clone();
    let mut form = wake.form.clone();
    form.hour = 6;
    form.minute = 45;
    form.rooms = vec![(kitchen.clone(), "room".into())];
    link.handle.send(Cmd::Configure(wake.id.clone(), form));
    link.until("set", |v| {
        let a = auto(v, "Weekday wake up");
        a.form.hour == 6 && a.rooms == vec!["Kitchen".to_owned()] && !a.pending
    })
    .await;
    let config = &fake.resource(&wake.id).unwrap()["configuration"];
    assert_eq!(config["when"]["time_point"]["time"]["minute"], 45);
    assert_eq!(config["style"], "sunrise", "kept");
    assert_eq!(config["where"][0]["group"]["rid"], kitchen.as_str());

    // No room: refused before anything is sent.
    let mut empty = auto(&link.rx.borrow(), "Weekday wake up").form;
    empty.rooms.clear();
    link.handle.send(Cmd::Configure(wake.id.clone(), empty));
    link.until("the notice", |v| v.notice == Notice::Invalid)
        .await;
    assert_eq!(
        fake.resource(&wake.id).unwrap()["configuration"]["where"][0]["group"]["rid"],
        kitchen.as_str()
    );

    // A new timer.
    let timer = v
        .home
        .templates
        .iter()
        .find(|t| t.template == Template::Timer)
        .unwrap()
        .script
        .clone();
    let form = hue::automation::Form {
        minutes: 20,
        rooms: vec![(kitchen.clone(), "room".into())],
        end_off: true,
        ..Default::default()
    };
    link.handle.send(Cmd::NewAutomation {
        script: timer,
        name: "  Tea  ".into(),
        form,
    });
    let v = link
        .until("the new timer", |v| {
            v.home
                .automations
                .iter()
                .any(|a| a.name == "Tea" && !a.pending)
        })
        .await;
    let tea = auto(&v, "Tea");
    assert_eq!(tea.template, Some(Template::Timer));
    assert_eq!(tea.form.minutes, 20);
    let config = &fake.resource(&tea.id).unwrap()["configuration"];
    assert_eq!(config["duration"]["seconds"], 1200);
    assert_eq!(config["end_state"], "turn_off");

    // Renamed, then deleted.
    link.handle.send(Cmd::Rename {
        id: tea.id.clone(),
        name: "Green tea".into(),
    });
    link.until("renamed", |v| {
        v.home.automations.iter().any(|a| a.name == "Green tea")
    })
    .await;
    link.handle.send(Cmd::Delete(tea.id.clone()));
    link.until("deleted", |v| v.home.automation(&tea.id).is_none())
        .await;
    gone(&fake, &tea.id).await;
}
