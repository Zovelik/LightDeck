//! The link with the bridges, on a Tokio runtime of its own: finding them, adding one
//! (certificate, link button), keeping the active one connected, sending the window's
//! commands to its lights, rooms and zones, and telling the window what to show
//! ([`View`]) after every change.
//!
//! The window sends [`Cmd`]s; every task started here reports back to the same loop
//! ([`Msg`]), which alone changes the state. A task's result carries the generation it
//! was started in, so a cancelled search or pairing cannot come back to life.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use discovery::Found;
use hue::automation::{self, Form, Template};
use hue::color;
use hue::tls::{fingerprint_text, parse_fingerprint};
use hue::{Bridge, Commander, Error, Event, Identity, LightUpdate, Roots, State, Trust};
use serde_json::{Value, json};
use store::{Bridges, Keys, Place, SavedBridge, Secrets};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::home::{self, Home, Intents, Target};

/// How long the link button is waited for (the bridge accepts for 30 s once pressed).
pub const PAIRING_WINDOW: Duration = Duration::from_secs(30);
/// How often pairing is tried while waiting.
const PAIRING_EVERY: Duration = Duration::from_secs(2);
/// An event stream silent for this long is checked.
const QUIET: Duration = Duration::from_secs(120);
/// How long a notice stays.
const NOTICE_FOR: Duration = Duration::from_secs(6);
/// Longest name of a room or zone the bridge accepts.
pub const NAME_MAX: usize = 32;

/// What the window asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    /// Open the assistant that adds a bridge, and search the network.
    Add,
    /// Search the network again.
    Search,
    /// Add the bridge at this address (picked from the search, or typed).
    Connect(String),
    /// Accept the self-signed certificate shown.
    AcceptCertificate,
    /// Wait for the link button again.
    RetryPairing,
    /// Close the assistant.
    Cancel,
    /// Use this saved bridge.
    Use(String),
    /// Forget this saved bridge and its keys.
    Forget(String),
    /// Change a light (its id).
    Light(String, LightUpdate),
    /// Change all the lights of a room or zone together (its `grouped_light`'s id).
    Group(String, LightUpdate),
    /// Create a room, or a zone, with this name.
    Create { zone: bool, name: String },
    /// Rename a room or zone.
    Rename { id: String, name: String },
    /// Delete a room or zone (its lights stay on the bridge).
    Delete(String),
    /// Move a light to a room (its device moves), or add it to a zone.
    MoveLight { light: String, to: String },
    /// Take a light out of a zone.
    LeaveZone { zone: String, light: String },

    /// Show a scene; `dynamic` lets its lights drift through its palette.
    Recall { scene: String, dynamic: bool },
    /// Start a time-based scene.
    RecallSmart(String),
    /// A new scene of a room or zone, from how its lights are now.
    Capture { group: String, name: String },
    /// A scene takes again how the lights of its room or zone are now.
    Recapture(String),
    /// One light's setting in a scene.
    SceneLight {
        scene: String,
        light: String,
        on: bool,
        brightness: f64,
    },
    /// How fast a dynamic scene drifts (0 to 1).
    SceneSpeed(String, f64),
    /// A dynamic scene's brightness (0 to 100).
    SceneBrightness(String, f64),
    /// A dynamic scene's palette becomes the colours its lights show now.
    PaletteFromLights(String),
    /// A colour taken out of a dynamic scene's palette.
    PaletteRemove(String, usize),
    /// A copy of a scene, under this name.
    Duplicate { scene: String, name: String },

    /// Search for new devices: all of them (""), or those with the serial numbers typed.
    SearchDevices(String),
    /// Make a device blink.
    Identify(String),
    /// Put a device in a room.
    DeviceRoom { device: String, room: String },
    /// A new device has been seen to: no longer shown as new.
    Settled(String),

    /// An automation enabled or disabled.
    Enable(String, bool),
    /// An automation's settings, as its editor has them.
    Configure(String, Form),
    /// A new automation of a template, enabled.
    NewAutomation {
        script: String,
        name: String,
        form: Form,
    },
}

/// A short message after a command that did not go through.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Notice {
    #[default]
    None,
    /// The bridge refused it.
    Refused,
    /// The bridge did not answer.
    NoAnswer,
    /// No bridge is connected.
    NotConnected,
    /// A serial number typed is not one.
    BadSerial,
    /// An automation's settings do not follow its template: not sent.
    Invalid,
}

/// The connection with the active bridge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    None,
    Connecting,
    Connected,
    /// It does not answer; LightDeck keeps trying, and searches it on the network.
    Unreachable,
    /// It refused LightDeck's key (revoked): it must be added again.
    KeyRefused,
    /// Its certificate is no longer the one accepted: it must be added again, so the
    /// user sees the new one.
    CertificateChanged,
}

/// The assistant's screens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Search,
    /// A self-signed certificate to accept or not.
    Trust,
    /// Press the link button.
    Press,
}

/// What went wrong in the assistant, for the window to say in the user's language.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Problem {
    #[default]
    None,
    /// That address is not valid.
    Address,
    /// Nothing answers at that address.
    NoAnswer,
    /// Something answers, but not a Hue bridge.
    NotABridge,
    /// The link button was not pressed in time.
    ButtonTimeout,
    /// The bridge refused for another reason.
    Refused,
    /// The bridge could not be saved on this computer.
    NotSaved,
    /// The network search cannot run here.
    NoSearch,
}

/// A bridge found by the search, confirmed by asking it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub model: String,
    pub address: String,
    /// Its certificate is signed by Signify for its id.
    pub signed: bool,
    /// Already added.
    pub known: bool,
}

/// A saved bridge, as listed in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub address: String,
    pub active: bool,
}

/// Everything the window shows of the bridges.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub status: Status,
    /// The active bridge's name.
    pub bridge_name: String,
    pub lights: usize,
    pub rooms: usize,
    pub bridges: Vec<Row>,
    /// Some key lives in a file, for want of a system keyring.
    pub keys_in_file: bool,

    /// The assistant is open.
    pub adding: bool,
    pub step: Step,
    pub searching: bool,
    pub found: Vec<Candidate>,
    /// An address is being checked.
    pub busy: bool,
    pub problem: Problem,
    /// The bridge being added.
    pub candidate: String,
    /// Its certificate's fingerprint (step Trust), on two lines.
    pub fingerprint: String,
    /// Seconds left to press the link button; 0 once the time is over.
    pub seconds_left: u32,

    /// The rooms, zones and lights of the active bridge.
    pub home: Home,
    pub notice: Notice,
    /// What the notice is about (a light's, room's or zone's name).
    pub notice_about: String,
}

/// Network search: the window, and an id to stop at as soon as it is found.
pub type Discover =
    Arc<dyn Fn(Duration, Option<String>) -> Result<Vec<Found>, String> + Send + Sync>;

pub struct Options {
    /// Where `bridges.toml` lives.
    pub bridges_file: PathBuf,
    pub secrets: Secrets,
    pub roots: Roots,
    pub discover: Discover,
    pub search_window: Duration,
    pub pairing_window: Duration,
    /// How the application names itself on the bridge ("lightdeck#<computer>").
    pub instance: String,
}

impl Options {
    /// The real ones: the user's configuration folder, the system keyring, Signify's
    /// certificate authorities, mDNS.
    pub fn system(dir: PathBuf) -> Self {
        Self {
            bridges_file: dir.join("bridges.toml"),
            secrets: Secrets::system(dir.join("secrets.toml")),
            roots: Roots::signify(),
            discover: Arc::new(|window, id| {
                discovery::browse_until(window, |f| id.is_some() && f.id == id)
                    .map_err(|e| e.to_string())
            }),
            search_window: discovery::WINDOW,
            pairing_window: PAIRING_WINDOW,
            instance: computer_name(),
        }
    }
}

/// The computer's name, for the bridge's list of applications.
fn computer_name() -> String {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        "pc".into()
    } else {
        name.into()
    }
}

/// The window's end of the link.
#[derive(Clone)]
pub struct Handle {
    tx: mpsc::UnboundedSender<Msg>,
}

impl Handle {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(Msg::Cmd(cmd));
    }
}

/// A handle whose commands are only recorded: for the window's tests.
#[cfg(test)]
pub fn recorder() -> (Handle, impl FnMut() -> Vec<Cmd>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let drain = move || {
        let mut cmds = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Msg::Cmd(c) = msg {
                cmds.push(c);
            }
        }
        cmds
    };
    (Handle { tx }, drain)
}

/// Starts the link on the current Tokio runtime. `show` receives the view after each
/// change.
pub fn start(opts: Options, show: impl Fn(View) + Send + Sync + 'static) -> Handle {
    let (tx, rx) = mpsc::unbounded_channel();
    let link = Link::new(opts, tx.clone(), Box::new(show));
    tokio::spawn(link.run(rx));
    Handle { tx }
}

#[derive(Debug)]
enum Msg {
    Cmd(Cmd),
    /// Every second: changes waiting too long, notices to take down.
    Tick,
    /// A command the bridge refused or did not receive.
    Failed(u64, Target, Error),
    Searched(u64, Result<Vec<Candidate>, String>),
    Probed(u64, String, Result<Identity, Error>),
    PairingTick(u64, u32),
    Paired(u64, Result<hue::Credentials, Error>),
    Conn(u64, ConnEvent),
}

enum ConnEvent {
    Status(Status),
    /// Connected: everything the bridge has, and how to command it.
    Loaded {
        state: State,
        bridge: Arc<Bridge>,
        commander: Commander,
    },
    /// What changed since.
    Events(Vec<Event>),
    /// A command the bridge refused or did not receive.
    Failed(Target, Error),
    /// Found again at another address.
    Moved(String),
}

impl std::fmt::Debug for ConnEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(s) => write!(f, "Status({s:?})"),
            Self::Loaded { state, .. } => write!(f, "Loaded({} resources)", state.len()),
            Self::Events(e) => write!(f, "Events({})", e.len()),
            Self::Failed(t, e) => write!(f, "Failed({t:?}, {e})"),
            Self::Moved(a) => write!(f, "Moved({a})"),
        }
    }
}

/// The bridge being added.
struct Adding {
    id: Identity,
    address: String,
    trust: Trust,
}

struct Link {
    opts: Arc<Options>,
    tx: mpsc::UnboundedSender<Msg>,
    show: Box<dyn Fn(View) + Send + Sync>,
    view: View,
    bridges: Bridges,
    /// The assistant's era: bumped to forget the assistant's running tasks.
    era: u64,
    /// Bumped at each new connection.
    conn_era: u64,
    tasks: Vec<JoinHandle<()>>,
    conn: Option<JoinHandle<()>>,
    adding: Option<Adding>,

    /// The active bridge's resources, while connected.
    state: Option<State>,
    bridge: Option<Arc<Bridge>>,
    commander: Option<Commander>,
    intents: Intents,
    notice_since: Option<Instant>,
    /// The view last shown, to show only changes.
    shown: Option<View>,
    /// The devices known when the last search started, and those that joined since.
    known_devices: Option<Vec<String>>,
    new_devices: Vec<String>,
}

impl Link {
    fn new(
        opts: Options,
        tx: mpsc::UnboundedSender<Msg>,
        show: Box<dyn Fn(View) + Send + Sync>,
    ) -> Self {
        let bridges = Bridges::load(&opts.bridges_file);
        Self {
            opts: Arc::new(opts),
            tx,
            show,
            view: View::default(),
            bridges,
            era: 0,
            conn_era: 0,
            tasks: Vec::new(),
            conn: None,
            adding: None,
            state: None,
            bridge: None,
            commander: None,
            intents: Intents::default(),
            notice_since: None,
            shown: None,
            known_devices: None,
            new_devices: Vec::new(),
        }
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        self.refresh_rows();
        if self.bridges.active().is_some() {
            self.connect_active();
        } else {
            // Nothing added yet: the assistant opens by itself.
            self.open_assistant();
        }
        self.publish();
        let tick = self.tx.clone();
        let ticker = tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                every.tick().await;
                if tick.send(Msg::Tick).is_err() {
                    return;
                }
            }
        });
        while let Some(msg) = rx.recv().await {
            self.handle(msg);
            self.refresh_home();
            self.publish();
        }
        ticker.abort();
    }

    /// Shows the view, if it changed.
    fn publish(&mut self) {
        if self.shown.as_ref() != Some(&self.view) {
            self.shown = Some(self.view.clone());
            (self.show)(self.view.clone());
        }
    }

    /// The rooms and lights from the state, with the changes not confirmed yet.
    fn refresh_home(&mut self) {
        match &self.state {
            Some(state) => {
                self.intents.settle(state, Instant::now());
                // Devices that joined since the search started are new.
                if let Some(known) = &self.known_devices {
                    for d in state.devices() {
                        if !known.contains(&d.id) && !self.new_devices.contains(&d.id) {
                            self.new_devices.push(d.id);
                        }
                    }
                }
                let shown = self.intents.overlay(state);
                self.view.home = home::build(&shown, &self.intents, &self.new_devices);
                self.view.lights = state.lights().len();
                self.view.rooms = state.rooms().len();
            }
            None => {
                self.intents.clear();
                self.view.home = Home::default();
            }
        }
    }

    fn notify(&mut self, notice: Notice, about: String) {
        self.view.notice = notice;
        self.view.notice_about = about;
        self.notice_since = Some(Instant::now());
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Cmd(cmd) => self.command(cmd),
            Msg::Searched(era, result) if era == self.era => {
                self.view.searching = false;
                match result {
                    Ok(found) => self.view.found = found,
                    Err(_) => self.view.problem = Problem::NoSearch,
                }
            }
            Msg::Probed(era, address, result) if era == self.era => {
                self.view.busy = false;
                match result {
                    Ok(id) => self.probed(id, address),
                    Err(e) => self.view.problem = problem(&e),
                }
            }
            Msg::PairingTick(era, left) if era == self.era => self.view.seconds_left = left,
            Msg::Paired(era, result) if era == self.era => match result {
                Ok(creds) => self.paired(creds),
                Err(Error::LinkButton) => {
                    self.view.seconds_left = 0;
                    self.view.problem = Problem::ButtonTimeout;
                }
                Err(e) => {
                    self.view.seconds_left = 0;
                    self.view.problem = problem(&e);
                }
            },
            Msg::Tick => {
                if self.notice_since.is_some_and(|t| t.elapsed() >= NOTICE_FOR) {
                    self.notice_since = None;
                    self.view.notice = Notice::None;
                    self.view.notice_about.clear();
                }
            }
            Msg::Failed(era, target, e) if era == self.conn_era => self.failed(target, &e),
            Msg::Conn(era, event) if era == self.conn_era => match event {
                ConnEvent::Status(status) => {
                    self.view.status = status;
                    if status != Status::Connected {
                        self.disconnected();
                    }
                }
                ConnEvent::Loaded {
                    state,
                    bridge,
                    commander,
                } => {
                    self.state = Some(state);
                    self.bridge = Some(bridge);
                    self.commander = Some(commander);
                }
                ConnEvent::Events(events) => {
                    if let Some(state) = &mut self.state {
                        for e in &events {
                            state.apply(e);
                        }
                    }
                }
                ConnEvent::Failed(target, e) => self.failed(target, &e),
                ConnEvent::Moved(address) => {
                    if let Some(id) = self.bridges.active.clone()
                        && let Some(mut b) = self.bridges.get(&id).cloned()
                    {
                        b.address = address;
                        self.bridges.upsert(b);
                        self.save_bridges();
                    }
                }
            },
            // A result from a task that was cancelled.
            _ => {}
        }
    }

    fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Add => self.open_assistant(),
            Cmd::Search => {
                if self.view.adding && self.view.step == Step::Search {
                    self.search();
                }
            }
            Cmd::Connect(address) => {
                if self.view.adding && !self.view.busy {
                    self.probe(address.trim().to_owned());
                }
            }
            Cmd::AcceptCertificate => {
                if self.view.step == Step::Trust
                    && let Some(adding) = &mut self.adding
                {
                    adding.trust = Trust::Pinned(adding.id.fingerprint);
                    self.pair();
                }
            }
            Cmd::RetryPairing => {
                if self.view.step == Step::Press && self.adding.is_some() {
                    self.pair();
                }
            }
            Cmd::Cancel => self.close_assistant(),
            Cmd::Use(id) => {
                if self.bridges.get(&id).is_some() && self.bridges.active.as_deref() != Some(&id) {
                    self.bridges.active = Some(id);
                    self.save_bridges();
                    self.refresh_rows();
                    self.connect_active();
                }
            }
            Cmd::Forget(id) => {
                if self.bridges.remove(&id).is_some() {
                    let secrets = &self.opts.secrets;
                    let _ = std::thread::scope(|s| s.spawn(|| secrets.delete(&id)).join());
                    self.save_bridges();
                    self.refresh_rows();
                    self.connect_active();
                }
            }
            Cmd::Light(id, update) => self.change(("light".into(), id), update),
            Cmd::Group(id, update) => self.change(("grouped_light".into(), id), update),
            Cmd::Create { zone, name } => self.create(zone, name),
            Cmd::Rename { id, name } => self.rename(id, name),
            Cmd::Delete(id) => self.delete(id),
            Cmd::MoveLight { light, to } => self.move_light(light, to),
            Cmd::LeaveZone { zone, light } => self.leave_zone(zone, light),
            Cmd::Recall { scene, dynamic } => self.recall(scene, dynamic),
            Cmd::RecallSmart(id) => {
                if self.bridge.is_some() {
                    let target: Target = ("smart_scene".into(), id);
                    self.intents
                        .add(target.clone(), &json!({"state": "active"}), Instant::now());
                    self.once(target, json!({"recall": {"action": "activate"}}));
                }
            }
            Cmd::Capture { group, name } => self.capture(group, name),
            Cmd::Recapture(scene) => self.recapture(scene),
            Cmd::SceneLight {
                scene,
                light,
                on,
                brightness,
            } => self.scene_light(scene, light, on, brightness),
            Cmd::SceneSpeed(scene, speed) => {
                self.request(vec![(
                    ("scene".into(), scene),
                    json!({"speed": speed.clamp(0.0, 1.0)}),
                )]);
            }
            Cmd::SceneBrightness(scene, b) => self.palette(scene, |p| {
                p["dimming"] = json!([{"brightness": b.clamp(1.0, 100.0)}]);
                if let Some(colours) = p["color"].as_array_mut() {
                    for c in colours {
                        c["dimming"] = json!({"brightness": b.clamp(1.0, 100.0)});
                    }
                }
            }),
            Cmd::PaletteFromLights(scene) => self.palette_from_lights(scene),
            Cmd::PaletteRemove(scene, i) => self.palette(scene, |p| {
                if let Some(colours) = p["color"].as_array_mut()
                    && i < colours.len()
                    && colours.len() > 1
                {
                    colours.remove(i);
                }
            }),
            Cmd::Duplicate { scene, name } => self.duplicate(scene, name),
            Cmd::SearchDevices(serials) => self.search_devices(serials),
            Cmd::Identify(device) => {
                self.once(
                    ("device".into(), device),
                    json!({"identify": {"action": "identify"}}),
                );
            }
            Cmd::DeviceRoom { device, room } => self.move_device(device, room),
            Cmd::Enable(id, on) => {
                self.request(vec![(
                    ("behavior_instance".into(), id),
                    json!({"enabled": on}),
                )]);
            }
            Cmd::Configure(id, form) => self.configure(id, form),
            Cmd::NewAutomation { script, name, form } => self.new_automation(script, name, form),
            Cmd::Settled(device) => {
                self.new_devices.retain(|d| *d != device);
                if let Some(known) = &mut self.known_devices {
                    known.push(device);
                }
            }
        }
    }

    /// A command shown by the bridge's own events only (a scene recalled, a lamp
    /// blinking): sent once, a notice if it fails.
    fn once(&mut self, target: Target, body: Value) {
        let Some(bridge) = self.connected() else {
            return;
        };
        let (era, tx) = (self.conn_era, self.tx.clone());
        tokio::spawn(async move {
            if let Err(e) = bridge.put(&target.0, &target.1, &body).await {
                let _ = tx.send(Msg::Failed(era, target, e));
            }
        });
    }

    /// Shows a scene: marked shown at once, and the others of its room or zone no
    /// longer, until the bridge says so.
    fn recall(&mut self, scene: String, dynamic: bool) {
        let Some(group) = self.scene_json(&scene).and_then(|s| {
            s.pointer("/group/rid")
                .and_then(Value::as_str)
                .map(str::to_owned)
        }) else {
            return;
        };
        if self.bridge.is_none() {
            self.notify(Notice::NotConnected, String::new());
            return;
        }
        let (status, action) = if dynamic {
            ("dynamic_palette", "dynamic_palette")
        } else {
            ("static", "active")
        };
        let now = Instant::now();
        for other in &self.view.home.scenes {
            if other.group == group && other.id != scene && other.active && !other.smart {
                self.intents.add(
                    ("scene".into(), other.id.clone()),
                    &json!({"status": {"active": "inactive"}}),
                    now,
                );
            }
        }
        let target: Target = ("scene".into(), scene);
        self.intents
            .add(target.clone(), &json!({"status": {"active": status}}), now);
        self.once(target, json!({"recall": {"action": action}}));
    }

    /// The template of a script and the schema its configurations follow.
    fn template_of(&self, script: &str) -> Option<(Template, Value)> {
        let s = self
            .state
            .as_ref()?
            .behavior_scripts()
            .into_iter()
            .find(|s| s.id == script)?;
        Some((Template::of(&s)?, automation::schema_of(&s)?))
    }

    /// A configuration checked against its schema; a notice when it does not follow it.
    fn checked(&mut self, schema: &Value, config: Value, about: &str) -> Option<Value> {
        let problems = automation::validate(schema, &config);
        if problems.is_empty() {
            Some(config)
        } else {
            self.notify(Notice::Invalid, about.to_owned());
            None
        }
    }

    fn configure(&mut self, id: String, form: Form) {
        let Some(b) = self
            .shown()
            .and_then(|s| s.behavior_instances().into_iter().find(|b| b.id == id))
        else {
            return;
        };
        let Some((template, schema)) = self.template_of(&b.script_id) else {
            return;
        };
        let config = template.apply(&b.configuration, &form);
        if let Some(config) = self.checked(&schema, config, &b.metadata.name) {
            self.request(vec![(
                ("behavior_instance".into(), id),
                json!({"configuration": config}),
            )]);
        }
    }

    fn new_automation(&mut self, script: String, name: String, form: Form) {
        let Some(name) = clean_name(&name) else {
            return;
        };
        let Some((template, schema)) = self.template_of(&script) else {
            return;
        };
        let Some(config) = template.create(&form) else {
            return;
        };
        if let Some(config) = self.checked(&schema, config, &name) {
            self.post(
                "behavior_instance",
                json!({"script_id": script, "enabled": true, "configuration": config,
                       "metadata": {"name": name}}),
            );
        }
    }

    /// The state as shown, with the changes waiting.
    fn shown(&self) -> Option<State> {
        Some(self.intents.overlay(self.state.as_ref()?))
    }

    /// How the lights of a room or zone are now, as a scene's actions.
    fn actions_of(&self, group: &str) -> Vec<Value> {
        self.view
            .home
            .group(group)
            .map(|g| {
                g.lights
                    .iter()
                    .filter(|l| l.reachable)
                    .map(|l| {
                        json!({"target": {"rid": l.id, "rtype": "light"},
                               "action": home::capture(l)})
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn capture(&mut self, group: String, name: String) {
        let Some(name) = clean_name(&name) else {
            return;
        };
        let Some(rtype) = self.rtype_of(&group) else {
            return;
        };
        let actions = self.actions_of(&group);
        let body = json!({"metadata": {"name": name}, "group": {"rid": group, "rtype": rtype},
                          "actions": actions});
        self.post("scene", body);
    }

    fn post(&mut self, rtype: &'static str, body: Value) {
        let Some(bridge) = self.connected() else {
            return;
        };
        let (era, tx) = (self.conn_era, self.tx.clone());
        tokio::spawn(async move {
            if let Err(e) = bridge.post(rtype, &body).await {
                let _ = tx.send(Msg::Failed(era, (rtype.into(), String::new()), e));
            }
        });
    }

    fn scene_json(&self, scene: &str) -> Option<Value> {
        let s = self.shown()?;
        let v = s.get(scene)?.clone();
        (v["type"] == "scene").then_some(v)
    }

    fn recapture(&mut self, scene: String) {
        let Some(group) = self.scene_json(&scene).and_then(|s| {
            s.pointer("/group/rid")
                .and_then(Value::as_str)
                .map(str::to_owned)
        }) else {
            return;
        };
        let actions = self.actions_of(&group);
        self.request(vec![(("scene".into(), scene), json!({"actions": actions}))]);
    }

    fn scene_light(&mut self, scene: String, light: String, on: bool, brightness: f64) {
        let Some(s) = self.scene_json(&scene) else {
            return;
        };
        let mut actions = s["actions"].as_array().cloned().unwrap_or_default();
        let Some(a) = actions
            .iter_mut()
            .find(|a| a.pointer("/target/rid") == Some(&json!(light)))
        else {
            return;
        };
        a["action"]["on"] = json!({"on": on});
        if a["action"].get("dimming").is_some() || on {
            a["action"]["dimming"] = json!({"brightness": brightness.clamp(1.0, 100.0)});
        }
        self.request(vec![(("scene".into(), scene), json!({"actions": actions}))]);
    }

    /// Changes a dynamic scene's palette.
    fn palette(&mut self, scene: String, change: impl FnOnce(&mut Value)) {
        let Some(s) = self.scene_json(&scene) else {
            return;
        };
        let mut palette = s.get("palette").cloned().unwrap_or_else(
            || json!({"color": [], "dimming": [], "color_temperature": [], "effects": []}),
        );
        change(&mut palette);
        self.request(vec![(("scene".into(), scene), json!({"palette": palette}))]);
    }

    /// A palette from the colours the scene gives its lights that are on; failing
    /// that, from the colours of its room's lights that are on now.
    fn palette_from_lights(&mut self, scene: String) {
        let Some(view) = self.view.home.scene(&scene) else {
            return;
        };
        let mut rgbs: Vec<color::Rgb> =
            view.lights.iter().filter(|l| l.on).map(|l| l.rgb).collect();
        if rgbs.is_empty() {
            rgbs = self
                .view
                .home
                .group(&view.group)
                .map(|g| {
                    g.lights
                        .iter()
                        .filter(|l| l.on && l.reachable)
                        .map(|l| l.rgb)
                        .collect()
                })
                .unwrap_or_default();
        }
        let mut points: Vec<(f64, f64)> = Vec::new();
        for rgb in rgbs {
            let (xy, _) = color::rgb_to_xy(rgb);
            let p = ((xy.x * 1e4).round() / 1e4, (xy.y * 1e4).round() / 1e4);
            if !points.contains(&p) {
                points.push(p);
            }
        }
        let colours: Vec<Value> = points
            .into_iter()
            .take(9)
            .map(|(x, y)| json!({"color": {"xy": {"x": x, "y": y}}, "dimming": {"brightness": 100.0}}))
            .collect();
        if colours.is_empty() {
            return;
        }
        self.palette(scene, move |p| {
            let b = p
                .pointer("/dimming/0/brightness")
                .and_then(Value::as_f64)
                .unwrap_or(100.0);
            let mut colours = colours;
            for c in &mut colours {
                c["dimming"] = json!({"brightness": b});
            }
            p["color"] = json!(colours);
            if p["dimming"].as_array().is_none_or(|d| d.is_empty()) {
                p["dimming"] = json!([{"brightness": b}]);
            }
        });
    }

    fn duplicate(&mut self, scene: String, name: String) {
        let (Some(s), Some(name)) = (self.scene_json(&scene), clean_name(&name)) else {
            return;
        };
        let mut body = json!({"metadata": {"name": name}, "group": s["group"],
                              "actions": s["actions"]});
        for k in ["palette", "speed"] {
            if let Some(v) = s.get(k) {
                body[k] = v.clone();
            }
        }
        self.post("scene", body);
    }

    fn search_devices(&mut self, typed: String) {
        let Some(serials) = serials(&typed) else {
            self.notify(Notice::BadSerial, String::new());
            return;
        };
        let Some(bridge) = self.connected() else {
            return;
        };
        self.known_devices = self
            .state
            .as_ref()
            .map(|s| s.devices().into_iter().map(|d| d.id).collect());
        let (era, tx) = (self.conn_era, self.tx.clone());
        tokio::spawn(async move {
            if let Err(e) = bridge.search_devices(&serials).await {
                let _ = tx.send(Msg::Failed(
                    era,
                    ("zigbee_device_discovery".into(), String::new()),
                    e,
                ));
            }
        });
    }

    // --- The lights, rooms and zones ---------------------------------------------

    fn disconnected(&mut self) {
        self.state = None;
        self.bridge = None;
        self.commander = None;
        self.intents.clear();
    }

    fn failed(&mut self, target: Target, e: &Error) {
        self.intents.drop_target(&target);
        let about = self
            .state
            .as_ref()
            .and_then(|s| s.name_of(&target.1))
            .unwrap_or_default();
        let notice = match e {
            Error::Http(_) => Notice::NoAnswer,
            _ => Notice::Refused,
        };
        self.notify(notice, about);
    }

    /// The bridge, when connected; otherwise a notice.
    fn connected(&mut self) -> Option<Arc<Bridge>> {
        let bridge = self.bridge.clone().filter(|_| self.state.is_some());
        if bridge.is_none() {
            self.notify(Notice::NotConnected, String::new());
        }
        bridge
    }

    /// A light or a group of lights: shown at once, sent at the bridge's pace.
    fn change(&mut self, target: Target, update: LightUpdate) {
        let Some(commander) = self.commander.clone() else {
            self.notify(Notice::NotConnected, String::new());
            return;
        };
        let body = update.to_json();
        self.intents.add(target.clone(), &body, Instant::now());
        commander.send(&target.0, &target.1, body);
    }

    /// Changes of rooms and zones, sent one after the other in the background; each
    /// shown at once.
    fn request(&mut self, steps: Vec<(Target, Value)>) {
        let Some(bridge) = self.connected() else {
            return;
        };
        let now = Instant::now();
        for (target, body) in &steps {
            self.intents.add(target.clone(), body, now);
        }
        let (era, tx) = (self.conn_era, self.tx.clone());
        tokio::spawn(async move {
            for ((rtype, id), body) in steps {
                if let Err(e) = bridge.put(&rtype, &id, &body).await {
                    let _ = tx.send(Msg::Failed(era, (rtype, id), e));
                    return;
                }
            }
        });
    }

    /// The type of a room or zone.
    fn rtype_of(&self, id: &str) -> Option<String> {
        let t = self.state.as_ref()?.type_of(id)?;
        matches!(t, "room" | "zone").then(|| t.to_owned())
    }

    /// The type of what can be renamed or deleted: a room, zone, scene or device.
    fn named_type_of(&self, id: &str) -> Option<String> {
        let t = self.state.as_ref()?.type_of(id)?;
        matches!(
            t,
            "room" | "zone" | "scene" | "device" | "behavior_instance"
        )
        .then(|| t.to_owned())
    }

    fn create(&mut self, zone: bool, name: String) {
        let Some(name) = clean_name(&name) else {
            return;
        };
        let Some(bridge) = self.connected() else {
            return;
        };
        let rtype = if zone { "zone" } else { "room" };
        let body = json!({"metadata": {"name": name, "archetype": "other"}, "children": []});
        let (era, tx) = (self.conn_era, self.tx.clone());
        tokio::spawn(async move {
            if let Err(e) = bridge.post(rtype, &body).await {
                let _ = tx.send(Msg::Failed(era, (rtype.into(), String::new()), e));
            }
        });
    }

    fn rename(&mut self, id: String, name: String) {
        let (Some(name), Some(rtype)) = (clean_name(&name), self.named_type_of(&id)) else {
            return;
        };
        self.request(vec![((rtype, id), json!({"metadata": {"name": name}}))]);
    }

    fn delete(&mut self, id: String) {
        let Some(rtype) = self.named_type_of(&id) else {
            return;
        };
        let Some(bridge) = self.connected() else {
            return;
        };
        self.intents.delete(&id, Instant::now());
        let (era, tx) = (self.conn_era, self.tx.clone());
        tokio::spawn(async move {
            if let Err(e) = bridge.delete(&rtype, &id).await {
                let _ = tx.send(Msg::Failed(era, (rtype, id), e));
            }
        });
    }

    /// The children of a room or zone, with the changes waiting laid over.
    fn children(&self, id: &str) -> Option<Vec<Value>> {
        let state = self.intents.overlay(self.state.as_ref()?);
        state.get(id)?.get("children")?.as_array().cloned()
    }

    fn move_light(&mut self, light: String, to: String) {
        let Some(rtype) = self.rtype_of(&to) else {
            return;
        };
        let Some(state) = &self.state else {
            return;
        };
        let Some(device) = state
            .get(&light)
            .and_then(|l| l.pointer("/owner/rid"))
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return;
        };
        if rtype == "room" {
            self.move_device(device, to);
            return;
        }
        let Some(mut into) = self.children(&to) else {
            return;
        };
        let mut steps = Vec::new();
        if rtype == "room" {
            // A device is in one room: out of the one it is in, then into the new one.
            let from = self
                .intents
                .overlay(state)
                .rooms()
                .into_iter()
                .find(|r| r.children.iter().any(|c| c.rid == device))
                .map(|r| r.id);
            if from.as_deref() == Some(to.as_str()) {
                return;
            }
            if let Some(from) = from
                && let Some(mut out) = self.children(&from)
            {
                out.retain(|c| c["rid"] != device.as_str());
                steps.push((("room".into(), from), json!({"children": out})));
            }
            into.push(json!({"rid": device, "rtype": "device"}));
        } else {
            if into
                .iter()
                .any(|c| c["rid"] == light.as_str() || c["rid"] == device.as_str())
            {
                return;
            }
            into.push(json!({"rid": light, "rtype": "light"}));
        }
        steps.push(((rtype, to), json!({"children": into})));
        self.request(steps);
    }

    /// Puts a device in a room: out of the one it is in, then into the new one.
    fn move_device(&mut self, device: String, to: String) {
        if self.rtype_of(&to).as_deref() != Some("room") {
            return;
        }
        let (Some(state), Some(mut into)) = (self.shown(), self.children(&to)) else {
            return;
        };
        let from = state
            .rooms()
            .into_iter()
            .find(|r| r.children.iter().any(|c| c.rid == device))
            .map(|r| r.id);
        if from.as_deref() == Some(to.as_str()) {
            return;
        }
        let mut steps = Vec::new();
        if let Some(from) = from
            && let Some(mut out) = self.children(&from)
        {
            out.retain(|c| c["rid"] != device.as_str());
            steps.push((("room".into(), from), json!({"children": out})));
        }
        into.push(json!({"rid": device, "rtype": "device"}));
        steps.push((("room".into(), to), json!({"children": into})));
        self.request(steps);
    }

    fn leave_zone(&mut self, zone: String, light: String) {
        if self.rtype_of(&zone).as_deref() != Some("zone") {
            return;
        }
        let device = self
            .state
            .as_ref()
            .and_then(|s| s.get(&light))
            .and_then(|l| l.pointer("/owner/rid"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_default();
        let Some(mut children) = self.children(&zone) else {
            return;
        };
        let before = children.len();
        children.retain(|c| c["rid"] != light.as_str() && c["rid"] != device.as_str());
        if children.len() != before {
            self.request(vec![(("zone".into(), zone), json!({"children": children}))]);
        }
    }

    // --- The assistant -----------------------------------------------------------

    fn open_assistant(&mut self) {
        self.reset_assistant();
        self.view.adding = true;
        self.search();
    }

    fn close_assistant(&mut self) {
        self.reset_assistant();
        self.view.adding = false;
    }

    fn reset_assistant(&mut self) {
        self.era += 1;
        for t in self.tasks.drain(..) {
            t.abort();
        }
        self.adding = None;
        let old = std::mem::take(&mut self.view);
        self.view = View {
            status: old.status,
            bridge_name: old.bridge_name,
            lights: old.lights,
            rooms: old.rooms,
            bridges: old.bridges,
            keys_in_file: old.keys_in_file,
            home: old.home,
            notice: old.notice,
            notice_about: old.notice_about,
            ..View::default()
        };
    }

    fn spawn(&mut self, task: impl Future<Output = ()> + Send + 'static) {
        self.tasks.retain(|t| !t.is_finished());
        self.tasks.push(tokio::spawn(task));
    }

    fn search(&mut self) {
        self.view.searching = true;
        self.view.problem = Problem::None;
        let (era, tx, opts) = (self.era, self.tx.clone(), self.opts.clone());
        let known: Vec<String> = self.bridges.list.iter().map(|b| b.id.clone()).collect();
        self.spawn(async move {
            let discover = opts.discover.clone();
            let window = opts.search_window;
            let found = tokio::task::spawn_blocking(move || discover(window, None))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let result = match found {
                Ok(found) => {
                    // Each announcement confirmed by the bridge itself, all at once.
                    let probes = found.into_iter().map(|f| {
                        let roots = opts.roots.clone();
                        let known = &known;
                        async move {
                            let id = hue::probe_with(&f.address, roots).await.ok()?;
                            Some(Candidate {
                                known: known.contains(&id.id),
                                id: id.id,
                                name: id.name,
                                model: id.model,
                                address: f.address,
                                signed: id.signify,
                            })
                        }
                    });
                    let mut list: Vec<Candidate> = futures_util::future::join_all(probes)
                        .await
                        .into_iter()
                        .flatten()
                        .collect();
                    list.sort_by(|a, b| a.id.cmp(&b.id));
                    list.dedup_by(|a, b| a.id == b.id);
                    Ok(list)
                }
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Searched(era, result));
        });
    }

    fn probe(&mut self, address: String) {
        if address.is_empty() || hue::client::base_url(&address).is_err() {
            self.view.problem = Problem::Address;
            return;
        }
        self.view.busy = true;
        self.view.problem = Problem::None;
        let (era, tx, roots) = (self.era, self.tx.clone(), self.opts.roots.clone());
        self.spawn(async move {
            let result = hue::probe_with(&address, roots).await;
            let _ = tx.send(Msg::Probed(era, address, result));
        });
    }

    fn probed(&mut self, id: Identity, address: String) {
        self.view.candidate = id.name.clone();
        match id.trust() {
            Some(trust) => {
                self.adding = Some(Adding { id, address, trust });
                self.pair();
            }
            None => {
                // Two lines of 16 bytes, easier to compare by eye.
                let text = fingerprint_text(&id.fingerprint);
                self.view.fingerprint = match text.get(..47) {
                    Some(head) => format!("{head}\n{}", &text[48..]),
                    None => text,
                };
                self.view.step = Step::Trust;
                // Until accepted, the bridge is only trusted for what it is now.
                let trust = Trust::Pinned(id.fingerprint);
                self.adding = Some(Adding { id, address, trust });
            }
        }
    }

    fn pair(&mut self) {
        let Some(adding) = &self.adding else { return };
        self.era += 1;
        for t in self.tasks.drain(..) {
            t.abort();
        }
        self.view.step = Step::Press;
        self.view.problem = Problem::None;
        self.view.seconds_left = self.opts.pairing_window.as_secs_f32().ceil() as u32;
        let bridge = Bridge::with_roots(
            &adding.address,
            adding.trust.clone(),
            None,
            self.opts.roots.clone(),
        );
        let (era, tx, instance) = (self.era, self.tx.clone(), self.opts.instance.clone());
        let window = self.opts.pairing_window;
        self.spawn(async move {
            let bridge = match bridge {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(Msg::Paired(era, Err(e)));
                    return;
                }
            };
            let end = Instant::now() + window;
            loop {
                match bridge.pair("lightdeck", &instance).await {
                    Err(Error::LinkButton) if Instant::now() < end => {
                        let left = end.saturating_duration_since(Instant::now());
                        let _ = tx.send(Msg::PairingTick(era, left.as_secs_f32().ceil() as u32));
                        // Count the seconds down while waiting for the next try.
                        let next = Instant::now() + PAIRING_EVERY;
                        while Instant::now() < next.min(end) {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            let left = end.saturating_duration_since(Instant::now());
                            let _ =
                                tx.send(Msg::PairingTick(era, left.as_secs_f32().ceil() as u32));
                        }
                    }
                    result => {
                        let _ = tx.send(Msg::Paired(era, result));
                        return;
                    }
                }
            }
        });
    }

    fn paired(&mut self, creds: hue::Credentials) {
        let Some(adding) = self.adding.take() else {
            return;
        };
        let keys = Keys {
            app_key: creds.app_key,
            client_key: creds.client_key,
        };
        // The keyring may ask the user to unlock it: never on this loop.
        let place = std::thread::scope(|s| {
            s.spawn(|| self.opts.secrets.set(&adding.id.id, &keys))
                .join()
        });
        match place {
            Ok(Ok(Place::Keyring | Place::File)) => {}
            _ => {
                self.view.problem = Problem::NotSaved;
                self.adding = Some(adding);
                return;
            }
        }
        let pin = match adding.trust {
            Trust::Pinned(fp) => Some(fingerprint_text(&fp)),
            Trust::Signify { .. } => None,
        };
        self.bridges.upsert(SavedBridge {
            id: adding.id.id.clone(),
            name: adding.id.name.clone(),
            model: adding.id.model.clone(),
            address: adding.address,
            pin,
        });
        self.bridges.active = Some(adding.id.id);
        self.save_bridges();
        self.close_assistant();
        self.refresh_rows();
        self.connect_active();
    }

    // --- The saved bridges -------------------------------------------------------

    fn save_bridges(&mut self) {
        if let Err(e) = self.bridges.save(&self.opts.bridges_file) {
            eprintln!("bridges not saved: {e}");
        }
    }

    fn refresh_rows(&mut self) {
        self.view.keys_in_file = self.opts.secrets.uses_file();
        let active = self.bridges.active.clone();
        self.view.bridges = self
            .bridges
            .list
            .iter()
            .map(|b| Row {
                id: b.id.clone(),
                name: b.name.clone(),
                address: b.address.clone(),
                active: active.as_deref() == Some(&b.id),
            })
            .collect();
    }

    /// (Re)connects to the active bridge, dropping any other connection.
    fn connect_active(&mut self) {
        self.conn_era += 1;
        if let Some(c) = self.conn.take() {
            c.abort();
        }
        self.disconnected();
        self.view.lights = 0;
        self.view.rooms = 0;
        let Some(saved) = self.bridges.active().cloned() else {
            self.view.status = Status::None;
            self.view.bridge_name.clear();
            return;
        };
        self.view.status = Status::Connecting;
        self.view.bridge_name = saved.name.clone();
        let (era, tx, opts) = (self.conn_era, self.tx.clone(), self.opts.clone());
        self.conn = Some(tokio::spawn(async move {
            let send: Report = Arc::new(move |e| {
                let _ = tx.send(Msg::Conn(era, e));
            });
            let o = opts.clone();
            let id = saved.id.clone();
            let keys = tokio::task::spawn_blocking(move || o.secrets.get(&id))
                .await
                .ok()
                .flatten();
            let Some(keys) = keys else {
                send(ConnEvent::Status(Status::KeyRefused));
                return;
            };
            stay_connected(saved, keys, opts, send).await;
        }));
    }
}

/// A name for a room or zone as the bridge takes it: trimmed, 1 to 32 characters.
pub fn clean_name(name: &str) -> Option<String> {
    let name: String = name.trim().chars().take(NAME_MAX).collect();
    (!name.is_empty()).then_some(name)
}

/// The serial numbers typed: 6 hexadecimal characters each, separated by spaces or
/// commas, 10 at most. None when one of them is not a serial number.
pub fn serials(typed: &str) -> Option<Vec<String>> {
    let codes: Vec<String> = typed
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_uppercase)
        .collect();
    let valid = codes.len() <= 10
        && codes
            .iter()
            .all(|c| c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()));
    valid.then_some(codes)
}

/// Where a connection reports.
type Report = Arc<dyn Fn(ConnEvent) + Send + Sync>;

fn problem(e: &Error) -> Problem {
    match e {
        Error::Address(_) => Problem::Address,
        Error::Http(_) => Problem::NoAnswer,
        Error::Certificate(_) => Problem::Refused,
        Error::NotABridge | Error::Protocol(_) | Error::BridgeId(_) => Problem::NotABridge,
        Error::LinkButton => Problem::ButtonTimeout,
        Error::Unauthorized | Error::Api(_) => Problem::Refused,
    }
}

fn trust_of(saved: &SavedBridge) -> Option<Trust> {
    match &saved.pin {
        Some(pin) => parse_fingerprint(pin).map(Trust::Pinned),
        None => Some(Trust::Signify {
            bridge_id: saved.id.clone(),
        }),
    }
}

/// Keeps the connection with a saved bridge: reads everything, then follows the
/// events; when the bridge stops answering, retries ever more slowly and looks for it
/// on the network by its id, in case its address changed.
async fn stay_connected(mut saved: SavedBridge, keys: Keys, opts: Arc<Options>, send: Report) {
    let Some(trust) = trust_of(&saved) else {
        send(ConnEvent::Status(Status::KeyRefused));
        return;
    };
    let mut failures = 0u32;
    loop {
        match session(&saved, &trust, &keys, &opts, &send).await {
            Err(Error::Unauthorized) => {
                send(ConnEvent::Status(Status::KeyRefused));
                return;
            }
            // A pinned certificate that changed: never retried behind the user's back.
            // (With Signify's authorities, a refused certificate is another device at
            // that address: the bridge is searched by its id below.)
            Err(Error::Certificate(_)) if matches!(trust, Trust::Pinned(_)) => {
                send(ConnEvent::Status(Status::CertificateChanged));
                return;
            }
            Ok(()) => failures = 0,
            Err(_) => failures += 1,
        }
        send(ConnEvent::Status(if failures == 0 {
            Status::Connecting
        } else {
            Status::Unreachable
        }));
        if failures >= 2 {
            // Maybe a new address: the bridge says its id over mDNS.
            let discover = opts.discover.clone();
            let id = saved.id.clone();
            let window = opts.search_window;
            if let Ok(Ok(found)) =
                tokio::task::spawn_blocking(move || discover(window, Some(id))).await
                && let Some(f) = found
                    .into_iter()
                    .find(|f| f.id.as_deref() == Some(&saved.id))
                && f.address != saved.address
            {
                saved.address = f.address.clone();
                send(ConnEvent::Moved(f.address));
                continue;
            }
        }
        let pause = [1, 2, 5, 10, 30, 60][(failures as usize).min(5)];
        tokio::time::sleep(Duration::from_secs(pause)).await;
    }
}

/// One connection: Ok when the event stream ended after working, Err when it could not
/// start or broke.
async fn session(
    saved: &SavedBridge,
    trust: &Trust,
    keys: &Keys,
    opts: &Options,
    send: &Report,
) -> Result<(), Error> {
    let bridge = Bridge::with_roots(
        &saved.address,
        trust.clone(),
        Some(keys.app_key.clone()),
        opts.roots.clone(),
    )?;
    let bridge = Arc::new(bridge);
    // The stream first, so no change is missed between the reading and the stream.
    let mut stream = bridge.events().await?;
    let state: State = bridge.state().await?;
    let failed = send.clone();
    let commander = Commander::spawn(bridge.clone(), move |target, e| {
        failed(ConnEvent::Failed(target, e));
    });
    send(ConnEvent::Loaded {
        state,
        bridge: bridge.clone(),
        commander,
    });
    send(ConnEvent::Status(Status::Connected));
    loop {
        match tokio::time::timeout(QUIET, stream.next()).await {
            Ok(Some(Ok(events))) => send(ConnEvent::Events(events)),
            Ok(Some(Err(e))) => return Err(e),
            Ok(None) => return Ok(()),
            // Quiet for long: still there?
            Err(_) => {
                bridge.list("bridge").await?;
            }
        }
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
