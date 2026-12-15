//! The link with the bridges, on a Tokio runtime of its own: finding them, adding one
//! (certificate, link button), keeping the active one connected, and telling the
//! window what to show ([`View`]) after every change.
//!
//! The window sends [`Cmd`]s; every task started here reports back to the same loop
//! ([`Msg`]), which alone changes the state. A task's result carries the generation it
//! was started in, so a cancelled search or pairing cannot come back to life.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use discovery::Found;
use hue::tls::{fingerprint_text, parse_fingerprint};
use hue::{Bridge, Error, Identity, Roots, State, Trust};
use store::{Bridges, Keys, Place, SavedBridge, Secrets};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// How long the link button is waited for (the bridge accepts for 30 s once pressed).
pub const PAIRING_WINDOW: Duration = Duration::from_secs(30);
/// How often pairing is tried while waiting.
const PAIRING_EVERY: Duration = Duration::from_secs(2);
/// An event stream silent for this long is checked.
const QUIET: Duration = Duration::from_secs(120);

/// What the window asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
    Searched(u64, Result<Vec<Candidate>, String>),
    Probed(u64, String, Result<Identity, Error>),
    PairingTick(u64, u32),
    Paired(u64, Result<hue::Credentials, Error>),
    Conn(u64, ConnEvent),
}

#[derive(Debug)]
enum ConnEvent {
    Status(Status),
    Counts {
        lights: usize,
        rooms: usize,
    },
    /// Found again at another address.
    Moved(String),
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
        while let Some(msg) = rx.recv().await {
            self.handle(msg);
            self.publish();
        }
    }

    fn publish(&self) {
        (self.show)(self.view.clone());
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
            Msg::Conn(era, event) if era == self.conn_era => match event {
                ConnEvent::Status(status) => self.view.status = status,
                ConnEvent::Counts { lights, rooms } => {
                    self.view.lights = lights;
                    self.view.rooms = rooms;
                }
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
        let keep = (
            self.view.status,
            self.view.bridge_name.clone(),
            self.view.lights,
            self.view.rooms,
        );
        let rows = std::mem::take(&mut self.view.bridges);
        let in_file = self.view.keys_in_file;
        self.view = View {
            status: keep.0,
            bridge_name: keep.1,
            lights: keep.2,
            rooms: keep.3,
            bridges: rows,
            keys_in_file: in_file,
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
            let send = |e| {
                let _ = tx.send(Msg::Conn(era, e));
            };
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
async fn stay_connected(
    mut saved: SavedBridge,
    keys: Keys,
    opts: Arc<Options>,
    send: impl Fn(ConnEvent),
) {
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
    send: &impl Fn(ConnEvent),
) -> Result<(), Error> {
    let bridge = Bridge::with_roots(
        &saved.address,
        trust.clone(),
        Some(keys.app_key.clone()),
        opts.roots.clone(),
    )?;
    // The stream first, so no change is missed between the reading and the stream.
    let mut stream = bridge.events().await?;
    let mut state: State = bridge.state().await?;
    send(ConnEvent::Status(Status::Connected));
    let counts = |s: &State| ConnEvent::Counts {
        lights: s.lights().len(),
        rooms: s.rooms().len(),
    };
    send(counts(&state));
    loop {
        match tokio::time::timeout(QUIET, stream.next()).await {
            Ok(Some(Ok(events))) => {
                for e in &events {
                    state.apply(e);
                }
                send(counts(&state));
            }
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
