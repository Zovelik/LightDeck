//! `fake-bridge`: a simulated Hue bridge on the network, for trying LightDeck without
//! one. Press Enter to press its link button.

use std::net::SocketAddr;
use std::time::Duration;

use clap::Parser;
use fake_bridge::{CertKind, FakeBridge, Options};

#[derive(Parser)]
#[command(name = "fake-bridge", version, about = "A simulated Hue bridge")]
struct Args {
    /// Address and port to listen on.
    #[arg(long, default_value = "127.0.0.1:8443")]
    listen: SocketAddr,
    /// A certificate signed by a test authority (written next to the program's working
    /// folder as fake-bridge-ca.pem), as recent bridges; self-signed otherwise.
    #[arg(long)]
    signed: bool,
    /// Seconds a device search lasts.
    #[arg(long, default_value_t = 3)]
    search_time: u64,
    /// Announce the bridge on the network (mDNS), as a real one does, so LightDeck's
    /// search finds it. Listen on a network address for this (`--listen 0.0.0.0:8443`).
    #[arg(long)]
    announce: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let bridge = FakeBridge::start(Options {
        cert: if args.signed {
            CertKind::SignedByTestCa
        } else {
            CertKind::SelfSigned
        },
        listen: args.listen,
        search_time: Duration::from_secs(args.search_time),
        ..Options::default()
    })
    .await?;
    println!(
        "Simulated bridge {} at {}",
        bridge.bridge_id,
        bridge.address()
    );
    let fp: Vec<String> = bridge
        .fingerprint
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    println!("Certificate SHA-256: {}", fp.join(":"));
    // Kept alive while the bridge runs: dropping it ends the announcement.
    let _mdns = if args.announce {
        Some(announce(&bridge.bridge_id, args.listen.port())?)
    } else {
        None
    };
    if let Some(pem) = &bridge.ca_pem {
        std::fs::write("fake-bridge-ca.pem", pem)?;
        println!("Test authority written to fake-bridge-ca.pem");
    }
    println!("Press Enter to press the link button (Ctrl+C to stop).");
    let lines = tokio::task::spawn_blocking(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        while stdin.read_line(&mut line).is_ok_and(|n| n > 0) {
            bridge.press_button();
            println!("Link button pressed: pairing accepted for 30 seconds.");
            line.clear();
        }
        bridge
    });
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = lines => {
            // Without a terminal (stdin closed), keep serving.
            tokio::signal::ctrl_c().await?;
        }
    }
    Ok(())
}

/// Announces `_hue._tcp.local.` with the bridge id in the TXT record, on every
/// interface's address.
fn announce(bridge_id: &str, port: u16) -> anyhow::Result<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let short = bridge_id[bridge_id.len() - 6..].to_ascii_uppercase();
    let instance = format!("Hue Bridge - {short}");
    let host = format!("fake-bridge-{short}.local.");
    let props = [("bridgeid", bridge_id), ("modelid", "BSB002")];
    let info =
        mdns_sd::ServiceInfo::new("_hue._tcp.local.", &instance, &host, "", port, &props[..])?
            .enable_addr_auto();
    daemon.register(info)?;
    println!("Announced on the network as {instance:?}");
    Ok(daemon)
}
