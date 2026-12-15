//! `huectl`: talks to a Hue bridge from a terminal, with the same client as LightDeck.
//!
//! ```text
//! huectl probe 192.168.1.20
//! huectl -b 192.168.1.20 pair              # then press the link button
//! export HUE_BRIDGE=192.168.1.20 HUE_KEY=...
//! huectl list
//! huectl light "Floor lamp" --on --brightness 60 --kelvin 2700
//! huectl scene Relax
//! huectl search
//! huectl events
//! ```
//!
//! The bridge's certificate is checked against Signify's authorities for the bridge id
//! the bridge announces. A bridge with a self-signed certificate (old firmware) is
//! accepted only with `--pin <fingerprint>`, as `probe` prints it.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use hue::tls::{fingerprint_text, parse_fingerprint};
use hue::{Bridge, Error, LightUpdate, Roots, State, Trust, model::kelvin_to_mirek};
use serde_json::{Value, json};

#[derive(Parser)]
#[command(version, about = "Control a Philips Hue bridge on the local network")]
struct Cli {
    /// The bridge's address (IP or host name, optional port).
    #[arg(short, long, env = "HUE_BRIDGE", global = true)]
    bridge: Option<String>,
    /// The application key `pair` printed.
    #[arg(short, long, env = "HUE_KEY", global = true, hide_env_values = true)]
    key: Option<String>,
    /// Accept exactly this certificate (SHA-256 fingerprint, as `probe` prints it),
    /// for a bridge whose certificate is self-signed.
    #[arg(long, env = "HUE_PIN", global = true)]
    pin: Option<String>,
    /// Certificate authorities in PEM instead of Signify's: for a simulated bridge.
    #[arg(long, global = true, value_name = "FILE")]
    ca: Option<std::path::PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show what the bridge says of itself, and how its certificate is trusted.
    Probe {
        /// The address, when --bridge is not given.
        address: Option<String>,
    },
    /// Ask for an application key: press the bridge's link button within a minute.
    Pair {
        /// How the application is named on the bridge.
        #[arg(long, default_value = "huectl")]
        name: String,
    },
    /// List the rooms and their lights, or every resource of one type as JSON.
    List {
        /// A CLIP v2 resource type (light, scene, behavior_instance, ...).
        rtype: Option<String>,
    },
    /// Change a light, found by name or id.
    Light {
        light: String,
        #[arg(long, conflicts_with = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
        /// 0 to 100 %.
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        brightness: Option<u8>,
        /// A white, in kelvin (2000 to 6500).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1000..=10000), conflicts_with = "xy")]
        kelvin: Option<u32>,
        /// A colour, as CIE x,y (e.g. 0.675,0.322 for red).
        #[arg(long, value_parser = parse_xy)]
        xy: Option<(f64, f64)>,
    },
    /// Recall a scene, found by name or id.
    Scene { scene: String },
    /// Search for new lights; optionally the serial numbers printed on them.
    Search {
        #[arg(long = "serial", value_name = "SERIAL")]
        serials: Vec<String>,
    },
    /// Print the bridge's events until interrupted.
    Events,
}

fn parse_xy(text: &str) -> std::result::Result<(f64, f64), String> {
    let (x, y) = text.split_once(',').ok_or("expected x,y")?;
    let read = |v: &str| -> std::result::Result<f64, String> {
        let v: f64 = v.trim().parse().map_err(|_| format!("not a number: {v}"))?;
        if (0.0..=1.0).contains(&v) {
            Ok(v)
        } else {
            Err(format!("out of 0..1: {v}"))
        }
    };
    Ok((read(x)?, read(y)?))
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("huectl: {e:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    let roots = match &cli.ca {
        Some(path) => {
            let pem = std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?;
            Roots::from_pem(&pem)?
        }
        None => Roots::signify(),
    };
    if let Command::Probe { address } = &cli.command {
        let addr = address
            .clone()
            .or(cli.bridge.clone())
            .ok_or_else(|| anyhow!("give the bridge's address"))?;
        return probe(&addr, roots).await;
    }
    let addr = cli
        .bridge
        .clone()
        .ok_or_else(|| anyhow!("give the bridge's address (--bridge or HUE_BRIDGE)"))?;
    let trust = trust(&addr, cli.pin.as_deref(), roots.clone()).await?;
    let bridge = Bridge::with_roots(&addr, trust, cli.key.clone(), roots)?;

    if let Command::Pair { name } = &cli.command {
        return pair(&bridge, name).await;
    }
    if cli.key.is_none() {
        bail!("no application key: run `huectl pair`, then set HUE_KEY");
    }
    match cli.command {
        Command::Probe { .. } | Command::Pair { .. } => unreachable!("handled above"),
        Command::List { rtype: None } => print!("{}", overview(&bridge.state().await?)),
        Command::List { rtype: Some(rtype) } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&bridge.list(&rtype).await?)?
            );
        }
        Command::Light {
            light,
            on,
            off,
            brightness,
            kelvin,
            xy,
        } => {
            let state = bridge.state().await?;
            let target = state
                .find_light(&light)
                .ok_or_else(|| anyhow!("no light named {light:?}"))?;
            let body = light_update(on, off, brightness, kelvin, xy).ok_or_else(|| {
                anyhow!("nothing to change: give --on, --off, --brightness, --kelvin or --xy")
            })?;
            bridge.put("light", &target.id, &body).await?;
        }
        Command::Scene { scene } => {
            let state = bridge.state().await?;
            let found = state
                .scenes()
                .into_iter()
                .find(|s| s.id == scene || s.metadata.name.eq_ignore_ascii_case(&scene))
                .ok_or_else(|| anyhow!("no scene named {scene:?}"))?;
            bridge
                .put(
                    "scene",
                    &found.id,
                    &json!({ "recall": { "action": "active" } }),
                )
                .await?;
        }
        Command::Search { serials } => {
            bridge.search_devices(&serials).await?;
            println!("Searching for new lights; `huectl events` shows them as they join.");
        }
        Command::Events => {
            let mut stream = bridge.events().await?;
            while let Some(batch) = stream.next().await {
                for event in batch? {
                    for data in &event.data {
                        println!("{:?} {}", event.kind, data);
                    }
                }
            }
        }
    }
    Ok(())
}

async fn probe(addr: &str, roots: Roots) -> Result<()> {
    let id = hue::probe_with(addr, roots).await?;
    println!("Bridge       {}", id.id);
    println!("Name         {}", id.name);
    println!("Model        {}", id.model);
    println!("Software     {} (API {})", id.software, id.api_version);
    println!("Certificate  {}", fingerprint_text(&id.fingerprint));
    if id.signify {
        println!("Trust        signed by Signify for this bridge");
    } else {
        println!("Trust        self-signed: check the fingerprint, then pass it with --pin");
    }
    Ok(())
}

/// The pinned certificate when one is given; otherwise Signify's authorities, for the
/// bridge id the bridge announces (the TLS check then proves it).
async fn trust(addr: &str, pin: Option<&str>, roots: Roots) -> Result<Trust> {
    if let Some(pin) = pin {
        let fp = parse_fingerprint(pin).ok_or_else(|| anyhow!("invalid fingerprint: {pin}"))?;
        return Ok(Trust::Pinned(fp));
    }
    let id = hue::probe_with(addr, roots).await?;
    id.trust().ok_or_else(|| {
        anyhow!(
            "the bridge's certificate is self-signed; if this fingerprint is the one your \
             bridge shows, pass it with --pin:\n  {}",
            fingerprint_text(&id.fingerprint)
        )
    })
}

async fn pair(bridge: &Bridge, name: &str) -> Result<()> {
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "pc".into());
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut asked = false;
    loop {
        match bridge.pair(name, &host).await {
            Ok(creds) => {
                println!("{}", creds.app_key);
                eprintln!("Paired. Keep this key: export HUE_KEY=<key>");
                return Ok(());
            }
            Err(Error::LinkButton) if Instant::now() < deadline => {
                if !asked {
                    eprintln!("Press the link button on the bridge...");
                    asked = true;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(Error::LinkButton) => bail!("the link button was not pressed within a minute"),
            Err(e) => return Err(e.into()),
        }
    }
}

fn light_update(
    on: bool,
    off: bool,
    brightness: Option<u8>,
    kelvin: Option<u32>,
    xy: Option<(f64, f64)>,
) -> Option<Value> {
    let mut body = json!({});
    let mut merge = |update: LightUpdate| hue::state::merge(&mut body, &update.to_json());
    if on || off {
        merge(LightUpdate::on(on));
    }
    if let Some(b) = brightness {
        merge(LightUpdate::brightness(f64::from(b)));
    }
    if let Some(k) = kelvin {
        merge(LightUpdate::mirek(kelvin_to_mirek(k)));
    }
    if let Some((x, y)) = xy {
        merge(LightUpdate::xy(x, y));
    }
    (body != json!({})).then_some(body)
}

/// Rooms, then their lights: on or off, brightness.
fn overview(state: &State) -> String {
    let mut out = String::new();
    let lights = state.lights();
    let line = |out: &mut String, l: &hue::model::Light| {
        let level = match (l.on.on, l.dimming) {
            (false, _) => "off".to_string(),
            (true, Some(d)) => format!("{:.0} %", d.brightness),
            (true, None) => "on".to_string(),
        };
        out.push_str(&format!(
            "  {:<28} {:>6}   {}\n",
            l.metadata.name, level, l.id
        ));
    };
    let mut placed = std::collections::HashSet::new();
    for room in state.rooms() {
        out.push_str(&format!("{}\n", room.metadata.name));
        let devices: Vec<&str> = room.children.iter().map(|c| c.rid.as_str()).collect();
        for l in lights
            .iter()
            .filter(|l| devices.contains(&l.owner.rid.as_str()))
        {
            line(&mut out, l);
            placed.insert(l.id.clone());
        }
    }
    let others: Vec<_> = lights.iter().filter(|l| !placed.contains(&l.id)).collect();
    if !others.is_empty() {
        out.push_str("Not in a room\n");
        for l in others {
            line(&mut out, l);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xy_is_checked() {
        assert_eq!(parse_xy("0.675,0.322"), Ok((0.675, 0.322)));
        assert!(parse_xy("0.6").is_err());
        assert!(parse_xy("1.5,0.2").is_err());
    }

    #[test]
    fn updates_combine() {
        let body = light_update(true, false, Some(40), Some(2700), None).unwrap();
        assert_eq!(body["on"]["on"], true);
        assert_eq!(body["dimming"]["brightness"], 40.0);
        assert_eq!(body["color_temperature"]["mirek"], 370);
        assert!(light_update(false, false, None, None, None).is_none());
    }
}
