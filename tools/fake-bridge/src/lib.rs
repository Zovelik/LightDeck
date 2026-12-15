//! A simulated Hue bridge: the parts of the bridge's local API that LightDeck uses,
//! over HTTPS, with a virtual link button.
//!
//! - `GET /api/0/config` (no key), `POST /api` (pairing, once the button is pressed);
//! - `GET`, `PUT`, `POST`, `DELETE /clip/v2/resource/...` with `hue-application-key`;
//!   a room's or zone's `grouped_light` and a scene's `recall` change the lights, and
//!   a device search adds a new lamp after a moment;
//! - `GET /eventstream/clip/v2`: every change as server-sent events.
//!
//! Its certificate is self-signed like an old bridge's, or signed by a test authority
//! of its own like a recent one's (then [`FakeBridge::ca_pem`] gives the authority).

pub mod demo;

use std::collections::HashSet;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, routing::post};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

/// How the simulated bridge's certificate is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertKind {
    /// Self-signed, as bridges with old firmware.
    SelfSigned,
    /// Signed by a test authority, its common name the bridge id, as recent bridges.
    SignedByTestCa,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub cert: CertKind,
    /// Where to listen; port 0 picks a free one.
    pub listen: SocketAddr,
    /// How long a device search lasts before the new lamp appears.
    pub search_time: Duration,
    /// The bridge id (16 hexadecimal digits).
    pub bridge_id: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cert: CertKind::SelfSigned,
            listen: SocketAddr::from(([127, 0, 0, 1], 0)),
            search_time: Duration::from_secs(3),
            bridge_id: "001788fffe00c0de".into(),
        }
    }
}

/// How long the bridge accepts pairing after its button is pressed.
const BUTTON_WINDOW: Duration = Duration::from_secs(30);

struct Model {
    resources: Vec<Value>,
    keys: HashSet<String>,
    button_until: Option<Instant>,
    ids: demo::Ids,
    added: u32,
}

struct Shared {
    model: Mutex<Model>,
    events: broadcast::Sender<Value>,
    bridge_id: String,
    search_time: Duration,
}

type App = Arc<Shared>;

/// A running simulated bridge; it stops when dropped.
pub struct FakeBridge {
    pub addr: SocketAddr,
    pub bridge_id: String,
    /// SHA-256 of the certificate it presents.
    pub fingerprint: [u8; 32],
    /// The test authority that signed its certificate ([`CertKind::SignedByTestCa`]).
    pub ca_pem: Option<String>,
    shared: App,
    handle: axum_server::Handle<SocketAddr>,
}

impl Drop for FakeBridge {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

impl FakeBridge {
    /// Starts the bridge on the current Tokio runtime.
    pub async fn start(opts: Options) -> anyhow::Result<Self> {
        let bridge_id = opts.bridge_id.to_ascii_lowercase();
        let (chain, key, ca_pem) = certificate(opts.cert, &bridge_id)?;
        let fingerprint: [u8; 32] = Sha256::digest(&chain[0]).into();

        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(chain, key)?;
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

        let mut ids = demo::Ids::default();
        let resources = demo::resources(&mut ids, &bridge_id);
        let (events, _) = broadcast::channel(256);
        let shared = Arc::new(Shared {
            model: Mutex::new(Model {
                resources,
                keys: HashSet::new(),
                button_until: None,
                ids,
                added: 0,
            }),
            events,
            bridge_id: bridge_id.clone(),
            search_time: opts.search_time,
        });

        let app = Router::new()
            .route("/api/0/config", get(config))
            .route("/api", post(pair))
            .route("/clip/v2/resource", get(all))
            .route("/clip/v2/resource/{rtype}", get(of_type).post(create))
            .route(
                "/clip/v2/resource/{rtype}/{id}",
                get(one).put(change).delete(remove),
            )
            .route("/eventstream/clip/v2", get(stream))
            .with_state(shared.clone());

        let listener = std::net::TcpListener::bind(opts.listen)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let handle = axum_server::Handle::new();
        let server = axum_server::from_tcp_rustls(
            listener,
            axum_server::tls_rustls::RustlsConfig::from_config(Arc::new(tls)),
        )?
        .handle(handle.clone());
        tokio::spawn(async move {
            let _ = server.serve(app.into_make_service()).await;
        });
        Ok(Self {
            addr,
            bridge_id,
            fingerprint,
            ca_pem,
            shared,
            handle,
        })
    }

    /// "127.0.0.1:port", as LightDeck takes a bridge's address.
    pub fn address(&self) -> String {
        self.addr.to_string()
    }

    /// Presses the link button: pairing is accepted for 30 seconds.
    pub fn press_button(&self) {
        self.shared.model.lock().unwrap().button_until = Some(Instant::now() + BUTTON_WINDOW);
    }

    /// A resource as the bridge holds it now.
    pub fn resource(&self, id: &str) -> Option<Value> {
        let m = self.shared.model.lock().unwrap();
        m.resources.iter().find(|r| r["id"] == id).cloned()
    }

    /// The first resource of a type with this name.
    pub fn find(&self, rtype: &str, name: &str) -> Option<Value> {
        let m = self.shared.model.lock().unwrap();
        m.resources
            .iter()
            .find(|r| r["type"] == rtype && r["metadata"]["name"] == name)
            .cloned()
    }
}

type Chain = Vec<rustls::pki_types::CertificateDer<'static>>;
type Key = rustls::pki_types::PrivateKeyDer<'static>;

/// The certificate chain and key the bridge presents, and the test authority.
fn certificate(kind: CertKind, bridge_id: &str) -> anyhow::Result<(Chain, Key, Option<String>)> {
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.distinguished_name.push(DnType::CountryName, "NL");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "Philips Hue");
    params
        .distinguished_name
        .push(DnType::CommonName, bridge_id);
    let key = KeyPair::generate()?;
    let private = Key::try_from(key.serialize_der()).map_err(anyhow::Error::msg)?;
    match kind {
        CertKind::SelfSigned => {
            let cert = params.self_signed(&key)?;
            Ok((vec![cert.der().clone()], private, None))
        }
        CertKind::SignedByTestCa => {
            let mut ca = CertificateParams::new(Vec::<String>::new())?;
            ca.distinguished_name
                .push(DnType::CommonName, "fake-root-bridge");
            ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            let ca_key = KeyPair::generate()?;
            let ca_cert = ca.self_signed(&ca_key)?;
            let issuer = Issuer::new(ca, ca_key);
            let cert = params.signed_by(&key, &issuer)?;
            Ok((vec![cert.der().clone()], private, Some(ca_cert.pem())))
        }
    }
}

/// A random-looking key, for the simulated pairing only.
fn token(len: usize) -> String {
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut out = String::new();
    let mut counter = 0u32;
    while out.len() < len {
        let digest = Sha256::digest(format!("{seed}-{counter}-{:p}", &out));
        out.extend(digest.iter().map(|b| format!("{b:02x}")));
        counter += 1;
    }
    out.truncate(len);
    out
}

/// An instant as the bridge writes it ("2026-12-15T20:30:09Z").
fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

impl Shared {
    fn publish(&self, kind: &str, data: Vec<Value>) {
        if data.is_empty() {
            return;
        }
        let container = json!({
            "creationtime": timestamp(),
            "id": token(32),
            "type": kind,
            "data": data,
        });
        let _ = self.events.send(container);
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let key = headers
            .get("hue-application-key")
            .and_then(|v| v.to_str().ok());
        key.is_some_and(|k| self.model.lock().unwrap().keys.contains(k))
    }
}

fn clip(status: StatusCode, data: Vec<Value>, errors: &[&str]) -> Response {
    let errors: Vec<Value> = errors.iter().map(|e| json!({"description": e})).collect();
    (status, Json(json!({"data": data, "errors": errors}))).into_response()
}

fn forbidden() -> Response {
    clip(StatusCode::FORBIDDEN, vec![], &["unauthorized user"])
}

fn not_found() -> Response {
    clip(StatusCode::NOT_FOUND, vec![], &["Not Found"])
}

async fn config(State(app): State<App>) -> Json<Value> {
    Json(json!({
        "name": "Hue Bridge",
        "datastoreversion": "172",
        "swversion": "1970064010",
        "apiversion": "1.70.0",
        "mac": "00:17:88:00:c0:de",
        "bridgeid": app.bridge_id.to_ascii_uppercase(),
        "factorynew": false,
        "replacesbridgeid": null,
        "modelid": "BSB002",
        "starterkitid": ""
    }))
}

async fn pair(State(app): State<App>, Json(body): Json<Value>) -> Json<Value> {
    let error = |kind: u32, text: &str| {
        Json(json!([{"error": {"type": kind, "address": "", "description": text}}]))
    };
    if body.get("devicetype").and_then(Value::as_str).is_none() {
        return error(5, "invalid/missing parameters in body");
    }
    let mut m = app.model.lock().unwrap();
    if m.button_until.is_none_or(|t| Instant::now() > t) {
        return error(101, "link button not pressed");
    }
    let key = token(40);
    m.keys.insert(key.clone());
    let mut success = json!({"username": key});
    if body.get("generateclientkey") == Some(&json!(true)) {
        success["clientkey"] = json!(token(32).to_ascii_uppercase());
    }
    Json(json!([{ "success": success }]))
}

async fn all(State(app): State<App>, headers: HeaderMap) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    let data = app.model.lock().unwrap().resources.clone();
    clip(StatusCode::OK, data, &[])
}

async fn of_type(
    State(app): State<App>,
    headers: HeaderMap,
    Path(rtype): Path<String>,
) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    let m = app.model.lock().unwrap();
    let data: Vec<Value> = m
        .resources
        .iter()
        .filter(|r| r["type"] == rtype.as_str())
        .cloned()
        .collect();
    clip(StatusCode::OK, data, &[])
}

async fn one(
    State(app): State<App>,
    headers: HeaderMap,
    Path((rtype, id)): Path<(String, String)>,
) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    let m = app.model.lock().unwrap();
    match m
        .resources
        .iter()
        .find(|r| r["type"] == rtype.as_str() && r["id"] == id.as_str())
    {
        Some(r) => clip(StatusCode::OK, vec![r.clone()], &[]),
        None => not_found(),
    }
}

/// Merges `patch` into `target`, objects field by field.
fn merge(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t), Value::Object(p)) => {
            for (k, v) in p {
                match t.get_mut(k) {
                    Some(existing) => merge(existing, v),
                    None => {
                        t.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

/// The light services of a room (through its devices) or of a zone.
fn lights_of(resources: &[Value], group_id: &str) -> Vec<String> {
    let Some(group) = resources.iter().find(|r| r["id"] == group_id) else {
        return Vec::new();
    };
    let mut lights = Vec::new();
    for child in group["children"].as_array().into_iter().flatten() {
        let rid = child["rid"].as_str().unwrap_or_default();
        match child["rtype"].as_str() {
            Some("light") => lights.push(rid.to_owned()),
            Some("device") => {
                let services = resources
                    .iter()
                    .find(|r| r["id"] == rid)
                    .map(|d| d["services"].clone())
                    .unwrap_or_default();
                for s in services.as_array().into_iter().flatten() {
                    if s["rtype"] == "light" {
                        lights.extend(s["rid"].as_str().map(str::to_owned));
                    }
                }
            }
            _ => {}
        }
    }
    lights
}

/// Applies a change to a light, returning the update event's data.
fn change_light(resources: &mut [Value], id: &str, patch: &Value) -> Option<Value> {
    let light = resources.iter_mut().find(|r| r["id"] == id)?;
    let mut changed = json!({"id": id, "type": "light"});
    for k in ["on", "dimming", "color", "color_temperature"] {
        if let Some(v) = patch.get(k) {
            merge(&mut light[k], v);
            changed[k] = v.clone();
        }
    }
    // As a bridge does: a colour ends the white, a white makes the temperature valid,
    // and the effect asked becomes the one shown.
    if patch.get("color").is_some() && patch.get("color_temperature").is_none() {
        let ct = json!({"mirek": null, "mirek_valid": false});
        merge(&mut light["color_temperature"], &ct);
        changed["color_temperature"] = ct;
    }
    if patch.pointer("/color_temperature/mirek").is_some() {
        light["color_temperature"]["mirek_valid"] = json!(true);
        changed["color_temperature"]["mirek_valid"] = json!(true);
    }
    if let Some(effect) = patch.pointer("/effects/effect") {
        let e = json!({"status": effect});
        merge(&mut light["effects"], &e);
        changed["effects"] = e;
    }
    Some(changed)
}

async fn change(
    State(app): State<App>,
    headers: HeaderMap,
    Path((rtype, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    if !body.is_object() {
        return clip(StatusCode::BAD_REQUEST, vec![], &["body must be an object"]);
    }
    let mut events = Vec::new();
    let mut search = false;
    {
        let mut m = app.model.lock().unwrap();
        let Some(pos) = m
            .resources
            .iter()
            .position(|r| r["type"] == rtype.as_str() && r["id"] == id.as_str())
        else {
            return not_found();
        };
        match rtype.as_str() {
            "light" => {
                events.extend(change_light(&mut m.resources, &id, &body));
            }
            "grouped_light" => {
                let owner = m.resources[pos]["owner"]["rid"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                for light in lights_of(&m.resources, &owner) {
                    events.extend(change_light(&mut m.resources, &light, &body));
                }
                merge(&mut m.resources[pos], &body);
            }
            "scene" if body.pointer("/recall/action").is_some() => {
                let actions = m.resources[pos]["actions"].clone();
                for a in actions.as_array().into_iter().flatten() {
                    let target = a["target"]["rid"].as_str().unwrap_or_default();
                    events.extend(change_light(&mut m.resources, target, &a["action"]));
                }
                let active = if body.pointer("/recall/action") == Some(&json!("dynamic_palette")) {
                    "dynamic_palette"
                } else {
                    "static"
                };
                // Recalling one scene ends the others of the same room or zone.
                let group = m.resources[pos]["group"]["rid"].clone();
                for r in m.resources.iter_mut() {
                    if r["type"] == "scene" && r["group"]["rid"] == group && r["id"] != id.as_str()
                    {
                        r["status"] = json!({"active": "inactive"});
                        events.push(json!({"id": r["id"], "type": "scene", "status": {"active": "inactive"}}));
                    }
                }
                m.resources[pos]["status"] = json!({"active": active});
                events.push(json!({"id": id, "type": "scene", "status": {"active": active}}));
            }
            "smart_scene" if body.pointer("/recall/action").is_some() => {
                let state = if body.pointer("/recall/action") == Some(&json!("deactivate")) {
                    "inactive"
                } else {
                    "active"
                };
                m.resources[pos]["state"] = json!(state);
                events.push(json!({"id": id, "type": "smart_scene", "state": state}));
            }
            // The lamp blinks; nothing to keep.
            "device" if body.get("identify").is_some() => {}
            // An automation: its configuration replaced whole; enabled, it runs.
            "behavior_instance" => {
                let r = &mut m.resources[pos];
                if let Some(c) = body.get("configuration") {
                    r["configuration"] = c.clone();
                }
                if let Some(name) = body.pointer("/metadata/name") {
                    r["metadata"]["name"] = name.clone();
                }
                if let Some(on) = body.get("enabled").and_then(Value::as_bool) {
                    r["enabled"] = json!(on);
                    r["status"] = json!(if on { "running" } else { "disabled" });
                    r["last_error"] = json!("");
                }
                let mut changed = json!({"id": id, "type": "behavior_instance"});
                for k in [
                    "configuration",
                    "metadata",
                    "enabled",
                    "status",
                    "last_error",
                ] {
                    changed[k] = r[k].clone();
                }
                events.push(changed);
            }
            "zigbee_device_discovery"
                if body.pointer("/action/action_type") == Some(&json!("search")) =>
            {
                m.resources[pos]["status"] = json!("active");
                search = true;
            }
            _ => {
                let mut patch = body.clone();
                if let Some(o) = patch.as_object_mut() {
                    o.remove("id");
                    o.remove("type");
                }
                merge(&mut m.resources[pos], &patch);
            }
        }
        // An action (recall, identify) changes no field of its own.
        let recall = body.get("recall").is_some()
            || body.get("identify").is_some()
            || rtype == "behavior_instance";
        if rtype != "light" && !recall {
            let mut own = body.clone();
            own["id"] = json!(id);
            own["type"] = json!(rtype);
            if search {
                own = json!({"id": id, "type": rtype, "status": "active"});
            }
            events.push(own);
        }
    }
    app.publish("update", events);
    if search {
        tokio::spawn(finish_search(app.clone(), id.clone()));
    }
    clip(
        StatusCode::OK,
        vec![json!({"rid": id, "rtype": rtype})],
        &[],
    )
}

/// After a search: a new lamp has joined.
async fn finish_search(app: App, discovery: String) {
    tokio::time::sleep(app.search_time).await;
    let (added, status) = {
        let mut m = app.model.lock().unwrap();
        m.added += 1;
        let name = format!("Hue color lamp {}", m.added);
        let mut new = Vec::new();
        let mut ids = std::mem::take(&mut m.ids);
        demo::lamp(&mut ids, &mut new, &name, true, 100.0);
        m.ids = ids;
        m.resources.extend(new.iter().cloned());
        if let Some(d) = m
            .resources
            .iter_mut()
            .find(|r| r["id"] == discovery.as_str())
        {
            d["status"] = json!("ready");
        }
        (
            new,
            json!({"id": discovery, "type": "zigbee_device_discovery", "status": "ready"}),
        )
    };
    app.publish("add", added);
    app.publish("update", vec![status]);
}

async fn create(
    State(app): State<App>,
    headers: HeaderMap,
    Path(rtype): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    if !matches!(
        rtype.as_str(),
        "scene" | "room" | "zone" | "behavior_instance"
    ) || !body.is_object()
    {
        return clip(
            StatusCode::METHOD_NOT_ALLOWED,
            vec![],
            &["cannot create this resource"],
        );
    }
    let added = {
        let mut m = app.model.lock().unwrap();
        let mut r = body.clone();
        let id = m.ids.fresh();
        r["id"] = json!(id);
        r["type"] = json!(rtype);
        if rtype == "behavior_instance" {
            let on = r["enabled"].as_bool().unwrap_or(false);
            r["enabled"] = json!(on);
            r["status"] = json!(if on { "running" } else { "disabled" });
            r["last_error"] = json!("");
        }
        let mut added = Vec::new();
        // A room or zone comes with the grouped_light that commands its lights.
        if matches!(rtype.as_str(), "room" | "zone") {
            let group = m.ids.fresh();
            r["services"] = json!([{"rid": group, "rtype": "grouped_light"}]);
            if r.get("children").is_none() {
                r["children"] = json!([]);
            }
            added.push(json!({
                "id": group, "type": "grouped_light", "owner": {"rid": id, "rtype": rtype},
                "on": {"on": false}, "dimming": {"brightness": 0.0}
            }));
        }
        added.insert(0, r);
        m.resources.extend(added.iter().cloned());
        added
    };
    let id = added[0]["id"].clone();
    app.publish("add", added);
    clip(
        StatusCode::OK,
        vec![json!({"rid": id, "rtype": rtype})],
        &[],
    )
}

async fn remove(
    State(app): State<App>,
    headers: HeaderMap,
    Path((rtype, id)): Path<(String, String)>,
) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    if !matches!(
        rtype.as_str(),
        "scene" | "room" | "zone" | "behavior_instance" | "device"
    ) {
        return clip(
            StatusCode::METHOD_NOT_ALLOWED,
            vec![],
            &["cannot delete this resource"],
        );
    }
    let mut gone = vec![json!({"id": id, "type": rtype})];
    {
        let mut m = app.model.lock().unwrap();
        let before = m.resources.len();
        m.resources
            .retain(|r| !(r["type"] == rtype.as_str() && r["id"] == id.as_str()));
        if m.resources.len() == before {
            return not_found();
        }
        // A room's or zone's grouped_light goes with it; a device's services too.
        m.resources.retain(|r| {
            let owned = r["owner"]["rid"] == id.as_str()
                && (r["type"] == "grouped_light" || rtype == "device");
            if owned {
                gone.push(json!({"id": r["id"], "type": r["type"]}));
            }
            !owned
        });
        // A device leaves its room, a light its zones.
        let services: Vec<Value> = gone.iter().map(|g| g["id"].clone()).collect();
        let mut changed = Vec::new();
        for r in m.resources.iter_mut() {
            if !matches!(r["type"].as_str(), Some("room" | "zone")) {
                continue;
            }
            let (rid, rt) = (r["id"].clone(), r["type"].clone());
            if let Some(children) = r["children"].as_array_mut() {
                let before = children.len();
                children.retain(|c| !services.contains(&c["rid"]));
                if children.len() != before {
                    changed.push(json!({"id": rid, "type": rt, "children": children.clone()}));
                }
            }
        }
        if !changed.is_empty() {
            drop(m);
            app.publish("update", changed);
        }
    }
    app.publish("delete", gone);
    clip(
        StatusCode::OK,
        vec![json!({"rid": id, "rtype": rtype})],
        &[],
    )
}

async fn stream(State(app): State<App>, headers: HeaderMap) -> Response {
    if !app.authorized(&headers) {
        return forbidden();
    }
    let rx = app.events.subscribe();
    let events = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(container) => {
                    let id = format!(
                        "{}:0",
                        container["creationtime"].as_str().unwrap_or_default()
                    );
                    let data = Value::Array(vec![container]).to_string();
                    let event = Event::default().id(id).data(data);
                    return Some((Ok::<_, Infallible>(event), rx));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_iso_8601() {
        let t = timestamp();
        assert_eq!(t.len(), 20);
        assert!(t.ends_with('Z') && t.as_bytes()[10] == b'T');
    }

    #[test]
    fn tokens_have_the_length_asked() {
        assert_eq!(token(40).len(), 40);
        assert!(token(40).chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn the_demo_has_its_rooms_and_lights() {
        let mut ids = demo::Ids::default();
        let r = demo::resources(&mut ids, "001788fffe00c0de");
        let count = |t: &str| r.iter().filter(|x| x["type"] == t).count();
        assert_eq!(count("light"), 5);
        assert_eq!(count("room"), 2);
        assert_eq!(count("zone"), 1);
        assert_eq!(count("scene"), 4);
        assert_eq!(count("smart_scene"), 1);
        let living = r
            .iter()
            .find(|x| x["metadata"]["name"] == "Living room")
            .unwrap();
        assert_eq!(lights_of(&r, living["id"].as_str().unwrap()).len(), 3);
        let zone = r.iter().find(|x| x["type"] == "zone").unwrap();
        assert_eq!(lights_of(&r, zone["id"].as_str().unwrap()).len(), 5);
    }
}
