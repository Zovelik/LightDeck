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
