//! huectl end to end, against the simulated bridge with a certificate signed by a test
//! authority (so the Signify-style check by bridge id runs) and with a pinned one.

use std::time::Duration;

use fake_bridge::{CertKind, FakeBridge, Options};
use hue::tls::fingerprint_text;
use tokio::process::Command;

async fn huectl(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_huectl"))
        .args(args)
        .env_remove("HUE_BRIDGE")
        .env_remove("HUE_KEY")
        .env_remove("HUE_PIN")
        .output()
        .await
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[tokio::test]
async fn pairs_lists_and_controls_a_light() {
    let fake = FakeBridge::start(Options {
        cert: CertKind::SignedByTestCa,
        search_time: Duration::from_millis(100),
        ..Options::default()
    })
    .await
    .unwrap();
    let dir = std::env::temp_dir().join(format!("huectl-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ca = dir.join("ca.pem");
    std::fs::write(&ca, fake.ca_pem.as_deref().unwrap()).unwrap();
    let ca = ca.to_str().unwrap();
    let addr = fake.address();

    let (ok, out, _) = huectl(&["--ca", ca, "probe", &addr]).await;
    assert!(ok);
    assert!(out.contains("001788fffe00c0de") && out.contains("signed by Signify"));

    let (ok, _, err) = huectl(&["--ca", ca, "-b", &addr, "list"]).await;
    assert!(!ok && err.contains("no application key"), "{err}");

    fake.press_button();
    let (ok, key, err) = huectl(&["--ca", ca, "-b", &addr, "pair"]).await;
    assert!(ok, "{err}");
    let key = key.trim();

    let (ok, out, err) = huectl(&["--ca", ca, "-b", &addr, "-k", key, "list"]).await;
    assert!(ok, "{err}");
    assert!(
        out.contains("Living room") && out.contains("Floor lamp"),
        "{out}"
    );

    let args = ["--ca", ca, "-b", &addr, "-k", key, "light", "floor lamp"];
    let (ok, _, err) = huectl(&[&args[..], &["--on", "--brightness", "35"]].concat()).await;
    assert!(ok, "{err}");
    let lamp = fake.find("light", "Floor lamp").unwrap();
    assert_eq!(lamp["on"]["on"], true);
    assert_eq!(lamp["dimming"]["brightness"], 35.0);

    let (ok, _, err) = huectl(&["--ca", ca, "-b", &addr, "-k", key, "scene", "Nope"]).await;
    assert!(!ok && err.contains("no scene"), "{err}");
    let (ok, _, err) = huectl(&["--ca", ca, "-b", &addr, "-k", key, "scene", "relax"]).await;
    assert!(ok, "{err}");

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_self_signed_bridge_needs_its_fingerprint() {
    let fake = FakeBridge::start(Options::default()).await.unwrap();
    let addr = fake.address();
    let (ok, _, err) = huectl(&["-b", &addr, "pair"]).await;
    let pin = fingerprint_text(&fake.fingerprint);
    assert!(!ok && err.contains(&pin), "{err}");

    fake.press_button();
    let (ok, _, err) = huectl(&["-b", &addr, "--pin", &pin, "pair"]).await;
    assert!(ok, "{err}");
}
