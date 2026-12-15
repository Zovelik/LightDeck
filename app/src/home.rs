//! The rooms, zones and lights as the window shows them ([`Home`]), read from the
//! bridge's state with the user's changes not yet confirmed laid over it
//! ([`Intents`]): the window reacts at once, the bridge's events confirm.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use hue::State;
use hue::color::{self, Rgb};
use hue::model::{Device, Gamut, Group, GroupedLight, Light, Xy, mirek_to_kelvin};
use hue::state::merge;
use serde_json::{Value, json};

/// How long a change waits for the bridge to report it before the bridge's own state
/// is shown again. The bridge accepted it (a refusal is reported at once), so this only
/// covers a value it rounded or changed in between.
pub const CONFIRM_WITHIN: Duration = Duration::from_secs(8);

/// Where a command goes: the resource's type and id.
pub type Target = (String, String);

/// Everything the window shows of the rooms and zones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Home {
    pub rooms: Vec<GroupView>,
    pub zones: Vec<GroupView>,
}

impl Home {
    pub fn group(&self, id: &str) -> Option<&GroupView> {
        self.rooms.iter().chain(&self.zones).find(|g| g.id == id)
    }

    pub fn light(&self, id: &str) -> Option<&LightView> {
        self.rooms
            .iter()
            .chain(&self.zones)
            .flat_map(|g| &g.lights)
            .find(|l| l.id == id)
    }
}

/// A room or a zone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroupView {
    pub id: String,
    /// The `grouped_light` commanding all its lights; empty if the bridge gave none.
    pub grouped: String,
    pub name: String,
    pub zone: bool,
    pub on: bool,
    /// 0 to 100.
    pub brightness: f64,
    pub lights: Vec<LightView>,
    /// A change of the user's waits for the bridge.
    pub pending: bool,
}

/// One light.
#[derive(Debug, Clone, PartialEq)]
pub struct LightView {
    pub id: String,
    pub device: String,
    pub name: String,
    pub on: bool,
    /// Answers on the Zigbee network.
    pub reachable: bool,
    pub dimmable: bool,
    /// 0 to 100.
    pub brightness: f64,
    /// The colour it gives, at full brightness, for the screen.
    pub rgb: Rgb,
    pub has_color: bool,
    pub gamut: Gamut,
    /// Its colour (when it shows a colour rather than a white).
    pub xy: Option<Xy>,
    /// Its white, in kelvin (when it shows a white).
    pub kelvin: Option<u32>,
    /// The whites it can give, in kelvin (warmest, coolest).
    pub kelvin_range: Option<(u32, u32)>,
    /// The effects it offers ("candle", "fire", ...), without "no_effect".
    pub effects: Vec<String>,
    /// The effect shown, empty when none.
    pub effect: String,
    pub pending: bool,
}

impl Default for LightView {
    fn default() -> Self {
        Self {
            id: String::new(),
            device: String::new(),
            name: String::new(),
            on: false,
            reachable: true,
            dimmable: false,
            brightness: 0.0,
            rgb: WARM,
            has_color: false,
            gamut: color::GAMUT_C,
            xy: None,
            kelvin: None,
            kelvin_range: None,
            effects: Vec::new(),
            effect: String::new(),
            pending: false,
        }
    }
}

/// The colour shown for a lamp that says nothing of its colour: a warm white.
const WARM: Rgb = Rgb::new(1.0, 0.78, 0.5);

/// The window's view of a state (with the intents already laid over it).
pub fn build(state: &State, intents: &Intents) -> Home {
    let group = |g: Group, zone: bool| -> Option<GroupView> {
        if intents.deleting.contains_key(&g.id) {
            return None;
        }
        let grouped_id = state.grouped_light_of(&g.id).unwrap_or_default();
        let grouped: Option<GroupedLight> = state.one(&grouped_id);
        let mut lights: Vec<LightView> = state
            .lights_of(&g.id)
            .iter()
            .filter_map(|id| state.one::<Light>(id))
            .map(|l| light(state, intents, l))
            .collect();
        lights.sort_by_key(|l| l.name.to_lowercase());
        let on = grouped
            .as_ref()
            .and_then(|g| g.on)
            .map_or_else(|| lights.iter().any(|l| l.on), |o| o.on);
        let brightness = grouped.as_ref().and_then(|g| g.dimming).map_or_else(
            || {
                let lit: Vec<f64> = lights
                    .iter()
                    .filter(|l| l.on)
                    .map(|l| l.brightness)
                    .collect();
                if lit.is_empty() {
                    0.0
                } else {
                    lit.iter().sum::<f64>() / lit.len() as f64
                }
            },
            |d| d.brightness,
        );
        let rtype = if zone { "zone" } else { "room" };
        Some(GroupView {
            pending: intents.waits("grouped_light", &grouped_id) || intents.waits(rtype, &g.id),
            id: g.id,
            grouped: grouped_id,
            name: g.metadata.name,
            zone,
            on,
            brightness,
            lights,
        })
    };
    let sorted = |mut v: Vec<GroupView>| {
        v.sort_by_key(|g| g.name.to_lowercase());
        v
    };
    Home {
        rooms: sorted(
            state
                .rooms()
                .into_iter()
                .filter_map(|g| group(g, false))
                .collect(),
        ),
        zones: sorted(
            state
                .zones()
                .into_iter()
                .filter_map(|g| group(g, true))
                .collect(),
        ),
    }
}

fn light(state: &State, intents: &Intents, l: Light) -> LightView {
    let name = if l.metadata.name.is_empty() {
        state
            .one::<Device>(&l.owner.rid)
            .map(|d| d.metadata.name)
            .unwrap_or_default()
    } else {
        l.metadata.name.clone()
    };
    let ct = l
        .color_temperature
        .filter(|c| c.mirek_schema.mirek_maximum > 0);
    let white = ct.and_then(|c| c.mirek.filter(|_| c.mirek_valid));
    let gamut = l
        .color
        .as_ref()
        .map_or(color::GAMUT_C, |c| color::gamut_of(&c.gamut_type, c.gamut));
    let xy = match (&l.color, white) {
        (Some(c), None) => Some(c.xy),
        _ => None,
    };
    let rgb = match (xy, white) {
        (Some(p), _) => color::xy_to_rgb(p),
        (None, Some(m)) => color::kelvin_to_rgb(mirek_to_kelvin(m)),
        _ => WARM,
    };
    let effects = l.effects.unwrap_or_default();
    LightView {
        pending: intents.waits("light", &l.id),
        reachable: state.reachable(&l.owner.rid),
        device: l.owner.rid,
        name,
        on: l.on.on,
        dimmable: l.dimming.is_some(),
        brightness: l.dimming.map_or(100.0, |d| d.brightness),
        rgb,
        has_color: l.color.is_some(),
        gamut,
        xy,
        kelvin: white.map(mirek_to_kelvin),
        kelvin_range: ct.map(|c| {
            (
                mirek_to_kelvin(c.mirek_schema.mirek_maximum),
                mirek_to_kelvin(c.mirek_schema.mirek_minimum),
            )
        }),
        effects: effects
            .effect_values
            .into_iter()
            .filter(|e| e != "no_effect")
            .collect(),
        effect: if effects.status == "no_effect" {
            String::new()
        } else {
            effects.status
        },
        id: l.id,
    }
}

/// A change sent to the bridge, not confirmed yet.
#[derive(Debug, Clone)]
struct Intent {
    /// What was asked, to recognise the bridge's confirmation.
    asked: Value,
    /// The same, as the bridge describes the resource, to lay over its state.
    shape: Value,
    since: Instant,
}

/// The user's changes waiting for the bridge's confirmation.
#[derive(Debug, Default)]
pub struct Intents {
    changes: HashMap<Target, Intent>,
    /// Resources being deleted, hidden meanwhile.
    deleting: HashMap<String, Instant>,
}

impl Intents {
    /// A change sent: shown at once, until the bridge reports it.
    pub fn add(&mut self, target: Target, body: &Value, now: Instant) {
        let shape = shape(body);
        match self.changes.get_mut(&target) {
            Some(i) => {
                merge(&mut i.asked, body);
                merge(&mut i.shape, &shape);
                i.since = now;
            }
            None => {
                self.changes.insert(
                    target,
                    Intent {
                        asked: body.clone(),
                        shape,
                        since: now,
                    },
                );
            }
        }
    }

    /// A deletion asked: the resource is hidden until the bridge removes it.
    pub fn delete(&mut self, id: &str, now: Instant) {
        self.deleting.insert(id.to_owned(), now);
    }

    /// Whether a change of this resource waits.
    pub fn waits(&self, rtype: &str, id: &str) -> bool {
        !id.is_empty()
            && self
                .changes
                .contains_key(&(rtype.to_owned(), id.to_owned()))
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.deleting.is_empty()
    }

    /// Forgets what waits for `target` (the bridge refused it); true if anything did.
    pub fn drop_target(&mut self, target: &Target) -> bool {
        let a = self.changes.remove(target).is_some();
        let b = self.deleting.remove(&target.1).is_some();
        a || b
    }

    /// Forgets everything (the connection is gone).
    pub fn clear(&mut self) {
        self.changes.clear();
        self.deleting.clear();
    }

    /// Forgets what the bridge has done, and what waited too long.
    pub fn settle(&mut self, state: &State, now: Instant) {
        self.changes.retain(|(_, id), i| {
            now.duration_since(i.since) < CONFIRM_WITHIN
                && state.get(id).is_some_and(|r| !confirms(r, &i.asked))
        });
        self.deleting.retain(|id, since| {
            now.duration_since(*since) < CONFIRM_WITHIN && state.get(id).is_some()
        });
    }

    /// The state with the waiting changes laid over it. A change of a room's or zone's
    /// lights together shows on each of its lights too.
    pub fn overlay(&self, state: &State) -> State {
        let mut out = state.clone();
        for ((rtype, id), i) in &self.changes {
            out.patch(id, &i.shape);
            if rtype == "grouped_light" {
                let owner = state
                    .get(id)
                    .and_then(|g| g.pointer("/owner/rid"))
                    .and_then(Value::as_str);
                let mut each = serde_json::Map::new();
                for k in ["on", "dimming"] {
                    if let Some(v) = i.shape.get(k) {
                        each.insert(k.to_owned(), v.clone());
                    }
                }
                if let Some(owner) = owner
                    && !each.is_empty()
                {
                    let each = Value::Object(each);
                    for light in state.lights_of(owner) {
                        // A light's own change, newer, stays on top.
                        if !self.waits("light", &light) {
                            out.patch(&light, &each);
                        }
                    }
                }
            }
        }
        for id in self.deleting.keys() {
            out.remove(id);
        }
        out
    }
}

/// A command's body as the bridge then describes the resource: a colour ends the
/// white, a white is valid, the effect asked is the one shown.
fn shape(body: &Value) -> Value {
    let mut s = body.clone();
    if body.get("color").is_some() && body.get("color_temperature").is_none() {
        s["color_temperature"] = json!({"mirek": null, "mirek_valid": false});
    }
    if body.pointer("/color_temperature/mirek").is_some() {
        s["color_temperature"]["mirek_valid"] = json!(true);
    }
    if let Some(e) = body.pointer("/effects/effect") {
        s["effects"] = json!({"status": e});
    }
    s
}

/// Whether the resource as the bridge reports it shows what was asked. Numbers within
/// the bridge's rounding; lists in any order.
pub fn confirms(resource: &Value, asked: &Value) -> bool {
    fn same(key: &str, have: &Value, want: &Value) -> bool {
        match (have, want) {
            (Value::Object(h), Value::Object(w)) => w.iter().all(|(k, wv)| {
                // An effect asked is reported as the one shown.
                let (k2, hv) = if key == "effects" && k == "effect" {
                    ("status", h.get("status"))
                } else {
                    (k.as_str(), h.get(k))
                };
                hv.is_some_and(|hv| same(k2, hv, wv))
            }),
            (Value::Number(h), Value::Number(w)) => {
                let (h, w) = (
                    h.as_f64().unwrap_or(f64::NAN),
                    w.as_f64().unwrap_or(f64::NAN),
                );
                let tolerance = match key {
                    "x" | "y" => 0.015,
                    "brightness" => 1.0,
                    "mirek" => 2.0,
                    _ => 0.0,
                };
                (h - w).abs() <= tolerance
            }
            (Value::Array(h), Value::Array(w)) => {
                let key = |v: &Value| v.to_string();
                let mut h: Vec<String> = h.iter().map(key).collect();
                let mut w: Vec<String> = w.iter().map(key).collect();
                h.sort();
                w.sort();
                h == w
            }
            (h, w) => h == w,
        }
    }
    same("", resource, asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> State {
        State::from_resources(vec![
            json!({"id": "d1", "type": "device", "metadata": {"name": "Floor"},
                   "services": [{"rid": "l1", "rtype": "light"}]}),
            json!({"id": "d2", "type": "device", "metadata": {"name": "Sofa"},
                   "services": [{"rid": "l2", "rtype": "light"}]}),
            json!({"id": "l1", "type": "light", "owner": {"rid": "d1", "rtype": "device"},
                   "metadata": {"name": "Floor"}, "on": {"on": true},
                   "dimming": {"brightness": 80.0},
                   "color_temperature": {"mirek": 370, "mirek_valid": true,
                       "mirek_schema": {"mirek_minimum": 153, "mirek_maximum": 500}},
                   "color": {"xy": {"x": 0.45, "y": 0.41}, "gamut_type": "C"},
                   "effects": {"effect_values": ["no_effect", "candle"], "status": "no_effect"}}),
            json!({"id": "l2", "type": "light", "owner": {"rid": "d2", "rtype": "device"},
                   "metadata": {"name": "Sofa"}, "on": {"on": false}}),
            json!({"id": "zc", "type": "zigbee_connectivity", "owner": {"rid": "d2", "rtype": "device"},
                   "status": "disconnected"}),
            json!({"id": "r", "type": "room", "metadata": {"name": "Living"},
                   "children": [{"rid": "d2", "rtype": "device"}, {"rid": "d1", "rtype": "device"}],
                   "services": [{"rid": "g", "rtype": "grouped_light"}]}),
            json!({"id": "g", "type": "grouped_light", "owner": {"rid": "r", "rtype": "room"},
                   "on": {"on": true}, "dimming": {"brightness": 80.0}}),
            json!({"id": "z", "type": "zone", "metadata": {"name": "All"},
                   "children": [{"rid": "l1", "rtype": "light"}]}),
        ])
    }

    #[test]
    fn rooms_zones_and_lights() {
        let home = build(&demo(), &Intents::default());
        assert_eq!(home.rooms.len(), 1);
        let room = &home.rooms[0];
        assert_eq!(
            (room.name.as_str(), room.on, room.brightness),
            ("Living", true, 80.0)
        );
        assert_eq!(room.grouped, "g");
        let names: Vec<_> = room.lights.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Floor", "Sofa"], "by name");
        let floor = &room.lights[0];
        assert_eq!(floor.kelvin, Some(2702));
        assert_eq!(floor.kelvin_range, Some((2000, 6535)));
        assert!(floor.xy.is_none(), "a white shown");
        assert_eq!(floor.effects, ["candle"]);
        assert!(floor.has_color && floor.dimmable && floor.reachable);
        let sofa = &room.lights[1];
        assert!(!sofa.reachable && !sofa.dimmable && !sofa.has_color);
        // A zone without grouped_light: from its lights.
        let zone = &home.zones[0];
        assert!(zone.zone && zone.on && zone.grouped.is_empty());
        assert_eq!(zone.brightness, 80.0);
    }

    #[test]
    fn a_change_shows_at_once_then_the_bridge_confirms() {
        let mut state = demo();
        let mut intents = Intents::default();
        let t0 = Instant::now();
        let target = ("light".to_owned(), "l1".to_owned());
        intents.add(
            target.clone(),
            &json!({"color": {"xy": {"x": 0.2, "y": 0.3}}}),
            t0,
        );
        let home = build(&intents.overlay(&state), &intents);
        let l = home.light("l1").unwrap();
        assert!(l.pending);
        assert_eq!(l.xy, Some(Xy { x: 0.2, y: 0.3 }));
        assert_eq!(l.kelvin, None, "the colour ends the white");

        // An older value comes back from the bridge: the intent stays.
        state.patch("l1", &json!({"color": {"xy": {"x": 0.3, "y": 0.3}}}));
        intents.settle(&state, t0);
        assert!(intents.waits("light", "l1"));
        // Then the bridge reports it, rounded.
        state.patch("l1", &json!({"color": {"xy": {"x": 0.2004, "y": 0.2998}}}));
        intents.settle(&state, t0);
        assert!(intents.is_empty());
    }

    #[test]
    fn a_change_not_reported_in_time_gives_way_to_the_bridge() {
        let state = demo();
        let mut intents = Intents::default();
        let t0 = Instant::now();
        intents.add(
            ("light".into(), "l1".into()),
            &json!({"on": {"on": false}}),
            t0,
        );
        intents.settle(&state, t0 + Duration::from_secs(1));
        assert!(!intents.is_empty());
        intents.settle(&state, t0 + CONFIRM_WITHIN);
        assert!(intents.is_empty());
    }

    #[test]
    fn a_group_change_shows_on_its_lights() {
        let state = demo();
        let mut intents = Intents::default();
        let now = Instant::now();
        intents.add(
            ("grouped_light".into(), "g".into()),
            &json!({"dimming": {"brightness": 20.0}}),
            now,
        );
        intents.add(
            ("light".into(), "l1".into()),
            &json!({"dimming": {"brightness": 50.0}}),
            now,
        );
        let home = build(&intents.overlay(&state), &intents);
        let room = &home.rooms[0];
        assert!(room.pending);
        assert_eq!(room.brightness, 20.0);
        assert_eq!(
            home.light("l1").unwrap().brightness,
            50.0,
            "its own change wins"
        );
    }

    #[test]
    fn a_deleted_room_hides_until_the_bridge_removes_it() {
        let mut state = demo();
        let mut intents = Intents::default();
        let now = Instant::now();
        intents.delete("r", now);
        assert!(build(&intents.overlay(&state), &intents).rooms.is_empty());
        intents.settle(&state, now);
        assert!(!intents.is_empty());
        state.remove("r");
        intents.settle(&state, now);
        assert!(intents.is_empty());
        // Refused: it shows again.
        intents.delete("z", now);
        assert!(intents.drop_target(&("zone".into(), "z".into())));
        assert_eq!(build(&state, &intents).zones.len(), 1);
    }

    #[test]
    fn confirmations() {
        let r = json!({"on": {"on": true}, "dimming": {"brightness": 49.6},
                       "effects": {"status": "candle"},
                       "children": [{"rid": "a"}, {"rid": "b"}]});
        assert!(confirms(&r, &json!({"on": {"on": true}})));
        assert!(confirms(&r, &json!({"dimming": {"brightness": 50.0}})));
        assert!(!confirms(&r, &json!({"dimming": {"brightness": 52.0}})));
        assert!(confirms(&r, &json!({"effects": {"effect": "candle"}})));
        assert!(confirms(
            &r,
            &json!({"children": [{"rid": "b"}, {"rid": "a"}]})
        ));
        assert!(!confirms(&r, &json!({"children": [{"rid": "a"}]})));
        assert!(!confirms(&r, &json!({"metadata": {"name": "x"}})));
    }
}
