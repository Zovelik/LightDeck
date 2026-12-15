//! Talking to a bridge: its public description, pairing, resources, commands and the
//! event stream, over HTTPS checked as [`crate::tls`] describes.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::events::{Event, SseParser};
use crate::model::ResourceRef;
use crate::state::State;
use crate::tls::{self, Fingerprint, Mode, Roots, Trust};

/// How long a request may take (the event stream has no limit).
const TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Largest answer read from a bridge, the full state of a big installation included.
const MAX_BODY: usize = 16 * 1024 * 1024;

/// What a bridge says of itself before pairing (`/api/0/config`), and how its
/// certificate looked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// 16 lowercase hexadecimal digits.
    pub id: String,
    pub name: String,
    pub model: String,
    pub software: String,
    pub api_version: String,
    pub fingerprint: Fingerprint,
    /// The certificate is signed by Signify's bridge authorities for this bridge id.
    pub signify: bool,
}

impl Identity {
    /// The trust to use from now on, when the certificate proves the bridge's identity;
    /// None for a self-signed certificate, which the user must accept
    /// ([`Trust::Pinned`] with [`Identity::fingerprint`]).
    pub fn trust(&self) -> Option<Trust> {
        self.signify.then(|| Trust::Signify {
            bridge_id: self.id.clone(),
        })
    }
}

/// The keys a bridge gives an application when its link button is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    /// Sent with every request (`hue-application-key`).
    pub app_key: String,
    /// For the Entertainment streaming API.
    pub client_key: Option<String>,
}

/// `https://` and the address, checked: an IP address (v4 or v6) or a host name, with
/// an optional port.
pub fn base_url(addr: &str) -> Result<String> {
    let addr = addr.trim();
    let bad = addr.is_empty()
        || addr
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '@' | '?' | '#' | '\\'));
    if bad {
        return Err(Error::Address(addr.to_owned()));
    }
    if addr.parse::<std::net::Ipv6Addr>().is_ok() {
        return Ok(format!("https://[{addr}]"));
    }
    Ok(format!("https://{addr}"))
}

fn http_client(mode: Mode, roots: Roots) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .tls_backend_preconfigured(tls::client_config(mode, roots))
        .connect_timeout(CONNECT_TIMEOUT)
        .no_proxy()
        .build()?)
}

/// Reads a bridge's description and its certificate, trusting nothing yet: only public
/// information is read.
pub async fn probe(addr: &str) -> Result<Identity> {
    probe_with(addr, Roots::signify()).await
}

/// [`probe`], with other certificate authorities (a simulated bridge).
pub async fn probe_with(addr: &str, roots: Roots) -> Result<Identity> {
    let seen = Arc::new(Mutex::new(None));
    let http = http_client(Mode::Observe(seen.clone()), roots)?;
    let resp = http
        .get(format!("{}/api/0/config", base_url(addr)?))
        .timeout(TIMEOUT)
        .send()
        .await?;
    let config: Value = read_json(resp).await?;
    let id = config
        .get("bridgeid")
        .and_then(Value::as_str)
        .ok_or(Error::NotABridge)
        .and_then(tls::normalize_bridge_id)?;
    let text = |k: &str| {
        config
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let seen = seen
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .ok_or_else(|| Error::Protocol("no certificate seen".into()))?;
    Ok(Identity {
        signify: seen.signify && seen.common_name.as_deref() == Some(id.as_str()),
        id,
        name: text("name"),
        model: text("modelid"),
        software: text("swversion"),
        api_version: text("apiversion"),
        fingerprint: seen.fingerprint,
    })
}

/// Reads a JSON answer, at most [`MAX_BODY`] bytes.
async fn read_json<T: serde::de::DeserializeOwned>(mut resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized);
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(Error::Protocol("answer too large".into()));
        }
        body.extend_from_slice(&chunk);
    }
    if !status.is_success() && status != reqwest::StatusCode::MULTI_STATUS {
        // CLIP v2 explains its refusals in `errors`.
        let reasons = serde_json::from_slice::<ClipAnswer>(&body)
            .map(|a| a.reasons())
            .unwrap_or_default();
        return Err(Error::Api(if reasons.is_empty() {
            status.to_string()
        } else {
            reasons
        }));
    }
    serde_json::from_slice(&body).map_err(|e| Error::Protocol(e.to_string()))
}

/// The envelope of every CLIP v2 answer.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ClipAnswer {
    data: Vec<Value>,
    errors: Vec<ClipError>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ClipError {
    description: String,
}

impl ClipAnswer {
    fn reasons(&self) -> String {
        self.errors
            .iter()
            .map(|e| e.description.as_str())
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The data, or the bridge's reasons when it gave errors and no data.
    fn into_data(self) -> Result<Vec<Value>> {
        if self.data.is_empty() && !self.errors.is_empty() {
            return Err(Error::Api(self.reasons()));
        }
        Ok(self.data)
    }
}

/// A bridge, reached over HTTPS with its certificate checked.
#[derive(Debug, Clone)]
pub struct Bridge {
    http: reqwest::Client,
    base: String,
    key: Option<String>,
}

impl Bridge {
    /// A bridge at `addr`, trusted as `trust`; `key` once paired.
    pub fn new(addr: &str, trust: Trust, key: Option<String>) -> Result<Self> {
        Self::with_roots(addr, trust, key, Roots::signify())
    }

    /// [`Bridge::new`], with other certificate authorities (a simulated bridge).
    pub fn with_roots(addr: &str, trust: Trust, key: Option<String>, roots: Roots) -> Result<Self> {
        Ok(Self {
            http: http_client(Mode::Verify(trust), roots)?,
            base: base_url(addr)?,
            key,
        })
    }

    pub fn with_key(mut self, key: String) -> Self {
        self.key = Some(key);
        self
    }

    fn request(&self, method: reqwest::Method, path: &str) -> Result<reqwest::RequestBuilder> {
        let key = self.key.as_deref().ok_or(Error::Unauthorized)?;
        Ok(self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("hue-application-key", key))
    }

    /// Asks the bridge for an application key. Fails with [`Error::LinkButton`] until the
    /// bridge's button has been pressed (it then accepts for 30 seconds).
    /// `app` and `instance` name the application on the bridge ("lightdeck#pc").
    pub async fn pair(&self, app: &str, instance: &str) -> Result<Credentials> {
        let clip = |s: &str, n: usize| -> String {
            s.chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' '))
                .take(n)
                .collect()
        };
        let devicetype = format!("{}#{}", clip(app, 20), clip(instance, 19));
        let resp = self
            .http
            .post(format!("{}/api", self.base))
            .json(&json!({"devicetype": devicetype, "generateclientkey": true}))
            .timeout(TIMEOUT)
            .send()
            .await?;
        let answer: Vec<Value> = read_json(resp).await?;
        let first = answer
            .first()
            .ok_or_else(|| Error::Protocol("empty answer".into()))?;
        if let Some(err) = first.get("error") {
            if err.get("type").and_then(Value::as_i64) == Some(101) {
                return Err(Error::LinkButton);
            }
            let text = err
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("pairing refused");
            return Err(Error::Api(text.to_owned()));
        }
        let ok = first
            .get("success")
            .ok_or_else(|| Error::Protocol("no success nor error".into()))?;
        let app_key = ok
            .get("username")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| Error::Protocol("no application key".into()))?;
        Ok(Credentials {
            app_key: app_key.to_owned(),
            client_key: ok
                .get("clientkey")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    async fn clip(&self, req: reqwest::RequestBuilder) -> Result<Vec<Value>> {
        let resp = req.timeout(TIMEOUT).send().await?;
        read_json::<ClipAnswer>(resp).await?.into_data()
    }

    /// Every resource of the bridge.
    pub async fn resources(&self) -> Result<Vec<Value>> {
        self.clip(self.request(reqwest::Method::GET, "/clip/v2/resource")?)
            .await
    }

    /// The bridge's whole state.
    pub async fn state(&self) -> Result<State> {
        Ok(State::from_resources(self.resources().await?))
    }

    /// The resources of one type ("light", "scene", ...).
    pub async fn list(&self, rtype: &str) -> Result<Vec<Value>> {
        let path = format!("/clip/v2/resource/{}", segment(rtype)?);
        self.clip(self.request(reqwest::Method::GET, &path)?).await
    }

    /// Changes a resource; `body` holds only what changes.
    pub async fn put(&self, rtype: &str, id: &str, body: &Value) -> Result<()> {
        let path = format!("/clip/v2/resource/{}/{}", segment(rtype)?, segment(id)?);
        self.clip(self.request(reqwest::Method::PUT, &path)?.json(body))
            .await
            .map(|_| ())
    }

    /// Creates a resource (a scene, a zone, an automation); returns it.
    pub async fn post(&self, rtype: &str, body: &Value) -> Result<ResourceRef> {
        let path = format!("/clip/v2/resource/{}", segment(rtype)?);
        let data = self
            .clip(self.request(reqwest::Method::POST, &path)?.json(body))
            .await?;
        data.into_iter()
            .next()
            .and_then(|d| serde_json::from_value(d).ok())
            .ok_or_else(|| Error::Protocol("no resource created".into()))
    }

    /// Deletes a resource.
    pub async fn delete(&self, rtype: &str, id: &str) -> Result<()> {
        let path = format!("/clip/v2/resource/{}/{}", segment(rtype)?, segment(id)?);
        self.clip(self.request(reqwest::Method::DELETE, &path)?)
            .await
            .map(|_| ())
    }

    /// Starts the search for new Zigbee devices, all of them or those with these serial
    /// numbers (the 6 characters printed on a lamp; at most 10).
    pub async fn search_devices(&self, serials: &[String]) -> Result<()> {
        let discovery = self.list("zigbee_device_discovery").await?;
        let id = discovery
            .first()
            .and_then(|d| d.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Protocol("no device discovery on this bridge".into()))?
            .to_owned();
        let mut action = json!({"action_type": "search"});
        let codes: Vec<String> = serials
            .iter()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .take(10)
            .collect();
        if !codes.is_empty() {
            action["search_codes"] = json!(codes);
        }
        self.put("zigbee_device_discovery", &id, &json!({"action": action}))
            .await
    }

    /// Opens the event stream.
    pub async fn events(&self) -> Result<EventStream> {
        let resp = self
            .request(reqwest::Method::GET, "/eventstream/clip/v2")?
            .header("accept", "text/event-stream")
            .send()
            .await?;
        let status = resp.status();
        if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized);
        }
        if !status.is_success() {
            return Err(Error::Api(status.to_string()));
        }
        Ok(EventStream {
            resp,
            parser: SseParser::default(),
        })
    }
}

/// One segment of a path: ids and types are letters, digits, `-` and `_` only.
fn segment(s: &str) -> Result<&str> {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Ok(s)
    } else {
        Err(Error::Protocol(format!("invalid resource name {s:?}")))
    }
}

/// The bridge's events as they come.
#[derive(Debug)]
pub struct EventStream {
    resp: reqwest::Response,
    parser: SseParser,
}

impl EventStream {
    /// The next batch of events; None when the bridge closed the stream.
    pub async fn next(&mut self) -> Option<Result<Vec<Event>>> {
        loop {
            match self.resp.chunk().await {
                Ok(Some(chunk)) => {
                    let events = self.parser.feed(&chunk);
                    if !events.is_empty() {
                        return Some(Ok(events));
                    }
                }
                Ok(None) => return None,
                Err(e) => return Some(Err(e.into())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(base_url("192.0.2.10").unwrap(), "https://192.0.2.10");
        assert_eq!(
            base_url(" 192.0.2.10:8443 ").unwrap(),
            "https://192.0.2.10:8443"
        );
        assert_eq!(base_url("fe80::1").unwrap(), "https://[fe80::1]");
        assert_eq!(base_url("[fe80::1]:443").unwrap(), "https://[fe80::1]:443");
        assert_eq!(base_url("hue.local").unwrap(), "https://hue.local");
        for bad in ["", "a b", "x/y", "user@host", "h?x", "h#x"] {
            assert!(base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn path_segments() {
        assert!(segment("light").is_ok());
        assert!(segment("3f2a9c1e-5b7d-4e8a-9c21-7d4e5f6a8b90").is_ok());
        assert!(segment("../api").is_err());
        assert!(segment("").is_err());
    }

    #[test]
    fn clip_errors_become_reasons() {
        let a: ClipAnswer = serde_json::from_value(json!({
            "data": [], "errors": [{"description": "invalid value"}, {"description": "busy"}]
        }))
        .unwrap();
        assert!(matches!(a.into_data(), Err(Error::Api(r)) if r == "invalid value; busy"));
    }
}
