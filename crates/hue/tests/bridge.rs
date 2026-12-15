//! The client against the simulated bridge (tools/fake-bridge): certificates, pairing,
//! resources, commands, events, device search.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake_bridge::{CertKind, FakeBridge, Options};
use hue::{Bridge, Commander, Error, EventKind, LightUpdate, Roots, State, Trust};
use serde_json::json;

async fn start(cert: CertKind) -> FakeBridge {
    FakeBridge::start(Options {
        cert,
        search_time: Duration::from_millis(200),
        ..Options::default()
    })
    .await
    .unwrap()
}

/// A paired client, trusting the bridge's self-signed certificate.
async fn paired(fake: &FakeBridge) -> Bridge {
    let bridge = Bridge::new(&fake.address(), Trust::Pinned(fake.fingerprint), None).unwrap();
    fake.press_button();
    let creds = bridge.pair("lightdeck", "test").await.unwrap();
    bridge.with_key(creds.app_key)
}

#[tokio::test]
async fn probe_tells_a_self_signed_bridge_from_a_signed_one() {
    let fake = start(CertKind::SelfSigned).await;
    let id = hue::probe(&fake.address()).await.unwrap();
    assert_eq!(id.id, "001788fffe00c0de");
    assert_eq!(id.model, "BSB002");
    assert_eq!(id.fingerprint, fake.fingerprint);
    assert!(!id.signify, "self-signed: the user must accept it");
    assert_eq!(id.trust(), None);

    let signed = start(CertKind::SignedByTestCa).await;
    let roots = Roots::from_pem(signed.ca_pem.as_deref().unwrap()).unwrap();
    let id = hue::probe_with(&signed.address(), roots.clone())
        .await
        .unwrap();
    assert!(id.signify);
    assert_eq!(
        id.trust(),
        Some(Trust::Signify {
            bridge_id: "001788fffe00c0de".into()
        })
    );
    // Against Signify's real authorities, the test authority is not trusted.
    assert!(!hue::probe(&signed.address()).await.unwrap().signify);
}

#[tokio::test]
async fn certificates_are_checked() {
    let signed = start(CertKind::SignedByTestCa).await;
    let roots = Roots::from_pem(signed.ca_pem.as_deref().unwrap()).unwrap();
    let addr = signed.address();
    let trusted = |id: &str| {
        Bridge::with_roots(
            &addr,
            Trust::Signify {
                bridge_id: id.into(),
            },
            None,
            roots.clone(),
        )
        .unwrap()
    };
    signed.press_button();
    assert!(
        trusted("001788fffe00c0de")
            .pair("lightdeck", "t")
            .await
            .is_ok()
    );
    // Another bridge's name: refused before anything is sent.
    assert!(matches!(
        trusted("001788fffe00beef").pair("lightdeck", "t").await,
        Err(Error::Certificate(_))
    ));
    // Signify's authorities did not sign it.
    let real = Bridge::new(
        &addr,
        Trust::Signify {
            bridge_id: "001788fffe00c0de".into(),
        },
        None,
    )
    .unwrap();
    assert!(matches!(
        real.pair("lightdeck", "t").await,
        Err(Error::Certificate(_))
    ));

    // A pinned certificate: only that one.
    let fake = start(CertKind::SelfSigned).await;
    let mut wrong = fake.fingerprint;
    wrong[0] ^= 1;
    let pinned = Bridge::new(&fake.address(), Trust::Pinned(wrong), None).unwrap();
    fake.press_button();
    assert!(matches!(
        pinned.pair("lightdeck", "t").await,
        Err(Error::Certificate(_))
    ));
}

#[tokio::test]
async fn pairing_waits_for_the_link_button() {
    let fake = start(CertKind::SelfSigned).await;
    let bridge = Bridge::new(&fake.address(), Trust::Pinned(fake.fingerprint), None).unwrap();
    assert!(matches!(
        bridge.pair("lightdeck", "pc").await,
        Err(Error::LinkButton)
    ));
    // Without a key, nothing can be read.
    assert!(matches!(bridge.resources().await, Err(Error::Unauthorized)));
    let wrong = bridge.clone().with_key("not-a-key".into());
    assert!(matches!(wrong.resources().await, Err(Error::Unauthorized)));

    fake.press_button();
    let creds = bridge.pair("lightdeck", "pc").await.unwrap();
    assert_eq!(creds.app_key.len(), 40);
    assert!(creds.client_key.is_some());
    let state = bridge.with_key(creds.app_key).state().await.unwrap();
    assert_eq!(state.lights().len(), 5);
    assert_eq!(state.rooms().len(), 2);
    assert_eq!(state.scenes().len(), 4);
    assert_eq!(state.behavior_instances().len(), 7);
    assert_eq!(state.behavior_scripts().len(), 7);
}

#[tokio::test]
async fn commands_change_the_lights_and_come_back_as_events() {
    let fake = start(CertKind::SelfSigned).await;
    let bridge = paired(&fake).await;
    let mut state = bridge.state().await.unwrap();
    let mut events = bridge.events().await.unwrap();

    let ceiling = state.find_light("Ceiling").unwrap();
    assert!(!ceiling.on.on);
    let mut body = LightUpdate::on(true).to_json();
    body["dimming"] = json!({"brightness": 25.0});
    bridge.put("light", &ceiling.id, &body).await.unwrap();

    let batch = tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(batch[0].kind, EventKind::Update);
    for e in &batch {
        state.apply(e);
    }
    let ceiling = state.find_light("ceiling").unwrap();
    assert!(ceiling.on.on);
    assert_eq!(ceiling.dimming.unwrap().brightness, 25.0);
    assert_eq!(fake.resource(&ceiling.id).unwrap()["on"]["on"], true);

    // A room's group switches all its lights.
    let kitchen = state
        .rooms()
        .into_iter()
        .find(|r| r.metadata.name == "Kitchen")
        .unwrap();
    let group = &kitchen.services[0].rid;
    bridge
        .put("grouped_light", group, &LightUpdate::on(true).to_json())
        .await
        .unwrap();
    let batch = events.next().await.unwrap().unwrap();
    for e in &batch {
        state.apply(e);
    }
    assert!(state.find_light("Counter").unwrap().on.on);
    assert!(state.find_light("Pendant").unwrap().on.on);

    // A refused change says why.
    let err = bridge
        .put("light", "no-such-light", &json!({}))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Api(r) if r == "Not Found"));
}

#[tokio::test]
async fn scenes_are_created_recalled_and_deleted() {
    let fake = start(CertKind::SelfSigned).await;
    let bridge = paired(&fake).await;
    let state = bridge.state().await.unwrap();
    let living = state
        .rooms()
        .into_iter()
        .find(|r| r.metadata.name == "Living room")
        .unwrap();
    let sofa = state.find_light("Sofa").unwrap();
    let created = bridge
        .post(
            "scene",
            &json!({
                "metadata": {"name": "Reading"},
                "group": {"rid": living.id, "rtype": "room"},
                "actions": [{"target": {"rid": sofa.id, "rtype": "light"},
                             "action": {"on": {"on": true}, "dimming": {"brightness": 90.0}}}]
            }),
        )
        .await
        .unwrap();
    assert_eq!(created.rtype, "scene");
    bridge
        .put(
            "scene",
            &created.rid,
            &json!({"recall": {"action": "active"}}),
        )
        .await
        .unwrap();
    assert_eq!(
        fake.resource(&sofa.id).unwrap()["dimming"]["brightness"],
        90.0
    );
    bridge.delete("scene", &created.rid).await.unwrap();
    assert!(fake.resource(&created.rid).is_none());
}

#[tokio::test]
async fn a_device_search_adds_the_new_lamp() {
    let fake = start(CertKind::SelfSigned).await;
    let bridge = paired(&fake).await;
    let mut state: State = bridge.state().await.unwrap();
    let mut events = bridge.events().await.unwrap();
    bridge.search_devices(&["abc123".into()]).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while state.lights().len() < 6 || state.zigbee_device_discovery().unwrap().status != "ready" {
        let batch = tokio::time::timeout_at(deadline, events.next())
            .await
            .expect("the lamp joins")
            .unwrap()
            .unwrap();
        for e in &batch {
            state.apply(e);
        }
    }
    assert!(state.find_light("Hue color lamp 1").is_some());
    assert_eq!(state.devices().len(), 8);
}

#[tokio::test]
async fn the_commander_sends_the_latest_value() {
    let fake = start(CertKind::SelfSigned).await;
    let bridge = Arc::new(paired(&fake).await);
    let state = bridge.state().await.unwrap();
    let sofa = state.find_light("Sofa").unwrap();
    let failures = Arc::new(Mutex::new(Vec::new()));
    let commander = Commander::spawn(bridge.clone(), {
        let failures = failures.clone();
        move |target, e| failures.lock().unwrap().push((target, e.to_string()))
    });
    // A slider dragged: many values in a few milliseconds.
    for bri in [10.0, 20.0, 30.0, 40.0, 50.0] {
        commander.send("light", &sofa.id, LightUpdate::brightness(bri).to_json());
    }
    commander.send("light", "missing", json!({"on": {"on": true}}));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        fake.resource(&sofa.id).unwrap()["dimming"]["brightness"],
        50.0
    );
    let failures = failures.lock().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0.1, "missing");
}

#[tokio::test]
async fn devices_are_identified_and_removed_and_smart_scenes_start() {
    let fake = start(CertKind::SelfSigned).await;
    let bridge = paired(&fake).await;
    let state = bridge.state().await.unwrap();

    // Firmware and battery, as the bridge reports them.
    let switch = state
        .devices()
        .into_iter()
        .find(|d| d.metadata.name == "Dimmer switch")
        .unwrap();
    assert_eq!(
        state
            .power_of(&switch.id)
            .unwrap()
            .power_state
            .battery_level,
        Some(87)
    );
    let sofa = state.find_light("Sofa").unwrap();
    let lamp = sofa.owner.rid.clone();
    assert_eq!(state.software_update_of(&lamp).unwrap().state, "no_update");

    // Identify changes nothing kept.
    let before = fake.resource(&lamp).unwrap();
    bridge
        .put(
            "device",
            &lamp,
            &json!({"identify": {"action": "identify"}}),
        )
        .await
        .unwrap();
    assert_eq!(fake.resource(&lamp).unwrap(), before);

    // A device removed takes its services with it and leaves its room.
    let living = state.room_of_device(&lamp).unwrap();
    bridge.delete("device", &lamp).await.unwrap();
    assert!(fake.resource(&lamp).is_none());
    assert!(fake.resource(&sofa.id).is_none());
    let children = fake.resource(&living).unwrap()["children"].clone();
    assert!(!children.to_string().contains(&lamp));

    // A time-based scene starts; recalling a scene ends the others of its room.
    let smart = state.smart_scenes().into_iter().next().unwrap();
    bridge
        .put(
            "smart_scene",
            &smart.id,
            &json!({"recall": {"action": "activate"}}),
        )
        .await
        .unwrap();
    assert_eq!(fake.resource(&smart.id).unwrap()["state"], "active");
    let scenes = state.scenes();
    let in_living: Vec<_> = scenes.iter().filter(|s| s.group.rid == living).collect();
    for s in &in_living {
        bridge
            .put("scene", &s.id, &json!({"recall": {"action": "active"}}))
            .await
            .unwrap();
    }
    let active: Vec<_> = in_living
        .iter()
        .filter(|s| fake.resource(&s.id).unwrap()["status"]["active"] != "inactive")
        .collect();
    assert_eq!(active.len(), 1);
}

#[tokio::test]
async fn automations_are_checked_set_and_switched() {
    use hue::automation::{Form, Template, schema_of, validate};
    let fake = start(CertKind::SelfSigned).await;
    let bridge = paired(&fake).await;
    let state = bridge.state().await.unwrap();
    let scripts = state.behavior_scripts();
    let script = scripts
        .iter()
        .find(|s| Template::of(s) == Some(Template::Schedule))
        .unwrap();
    let schema = schema_of(script).expect("a schema for an editable template");
    let room = state.rooms()[0].id.clone();
    let form = Form {
        hour: 21,
        minute: 30,
        days: [false, false, false, false, false, true, true],
        rooms: vec![(room.clone(), "room".into())],
        // A schedule has no end: read back as "turn off", the default.
        end_off: true,
        ..Default::default()
    };
    let config = Template::Schedule.create(&form).unwrap();
    assert!(validate(&schema, &config).is_empty());
    let mut wrong = config.clone();
    wrong["where"] = json!([]);
    assert!(!validate(&schema, &wrong).is_empty(), "no room: refused");

    let made = bridge
        .post(
            "behavior_instance",
            &json!({"script_id": script.id, "enabled": true, "configuration": config,
                    "metadata": {"name": "Evening"}}),
        )
        .await
        .unwrap();
    assert_eq!(made.rtype, "behavior_instance");
    let shown = fake.resource(&made.rid).unwrap();
    assert_eq!(shown["status"], "running");
    assert_eq!(Template::Schedule.read(&shown["configuration"]), form);

    bridge
        .put("behavior_instance", &made.rid, &json!({"enabled": false}))
        .await
        .unwrap();
    assert_eq!(fake.resource(&made.rid).unwrap()["status"], "disabled");
    bridge.delete("behavior_instance", &made.rid).await.unwrap();
    assert!(fake.resource(&made.rid).is_none());
}
