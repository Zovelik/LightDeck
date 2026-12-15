//! The bridge's state in memory: every resource as the bridge describes it, kept up to
//! date by the event stream.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::events::{Event, EventKind};
use crate::model::{
    BehaviorInstance, BehaviorScript, Device, DevicePower, DeviceSoftwareUpdate, Group,
    GroupedLight, Light, Scene, SmartScene, ZigbeeConnectivity, ZigbeeDeviceDiscovery,
};

/// Every resource of a bridge, by id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    resources: HashMap<String, Value>,
}

impl State {
    /// The state from the bridge's list of resources (`GET /clip/v2/resource`).
    pub fn from_resources(list: Vec<Value>) -> Self {
        let mut state = Self::default();
        for r in list {
            if let Some(id) = r.get("id").and_then(Value::as_str) {
                state.resources.insert(id.to_owned(), r);
            }
        }
        state
    }

    pub fn len(&self) -> usize {
        self.resources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resources.is_empty()
    }

    /// A resource as JSON.
    pub fn get(&self, id: &str) -> Option<&Value> {
        self.resources.get(id)
    }

    /// The type of a resource ("light", "room", ...).
    pub fn type_of(&self, id: &str) -> Option<&str> {
        self.get(id)?.get("type")?.as_str()
    }

    /// Merges `patch` into a known resource (as an update event would).
    pub fn patch(&mut self, id: &str, patch: &Value) {
        if let Some(known) = self.resources.get_mut(id) {
            merge(known, patch);
        }
    }

    /// Forgets a resource.
    pub fn remove(&mut self, id: &str) {
        self.resources.remove(id);
    }

    /// Applies one event of the stream. Updates carry only what changed: they are merged
    /// into what is known.
    pub fn apply(&mut self, event: &Event) {
        for data in &event.data {
            let Some(id) = data.get("id").and_then(Value::as_str) else {
                continue;
            };
            match event.kind {
                EventKind::Add => {
                    self.resources.insert(id.to_owned(), data.clone());
                }
                EventKind::Update => match self.resources.get_mut(id) {
                    Some(known) => merge(known, data),
                    // An update for something not known yet: what it says is all we know.
                    None => {
                        self.resources.insert(id.to_owned(), data.clone());
                    }
                },
                EventKind::Delete => {
                    self.resources.remove(id);
                }
                EventKind::Error | EventKind::Other => {}
            }
        }
    }

    /// The resources of one type, read as `T`; those that do not read are left out.
    pub fn all<T: DeserializeOwned>(&self, rtype: &str) -> Vec<T> {
        let mut list: Vec<(&String, T)> = self
            .resources
            .iter()
            .filter(|(_, r)| r.get("type").and_then(Value::as_str) == Some(rtype))
            .filter_map(|(id, r)| Some((id, serde_json::from_value(r.clone()).ok()?)))
            .collect();
        // A stable order, whatever the map's.
        list.sort_by(|a, b| a.0.cmp(b.0));
        list.into_iter().map(|(_, r)| r).collect()
    }

    /// One resource read as `T`.
    pub fn one<T: DeserializeOwned>(&self, id: &str) -> Option<T> {
        serde_json::from_value(self.get(id)?.clone()).ok()
    }

    pub fn lights(&self) -> Vec<Light> {
        self.all("light")
    }
    pub fn grouped_lights(&self) -> Vec<GroupedLight> {
        self.all("grouped_light")
    }
    pub fn rooms(&self) -> Vec<Group> {
        self.all("room")
    }
    pub fn zones(&self) -> Vec<Group> {
        self.all("zone")
    }
    pub fn devices(&self) -> Vec<Device> {
        self.all("device")
    }
    pub fn scenes(&self) -> Vec<Scene> {
        self.all("scene")
    }
    pub fn smart_scenes(&self) -> Vec<SmartScene> {
        self.all("smart_scene")
    }

    /// The firmware state of a device, when the bridge reports it.
    pub fn software_update_of(&self, device_id: &str) -> Option<DeviceSoftwareUpdate> {
        self.all::<DeviceSoftwareUpdate>("device_software_update")
            .into_iter()
            .find(|u| u.owner.rid == device_id)
    }

    /// The battery of a device, when it has one.
    pub fn power_of(&self, device_id: &str) -> Option<DevicePower> {
        self.all::<DevicePower>("device_power")
            .into_iter()
            .find(|p| p.owner.rid == device_id)
    }

    pub fn behavior_scripts(&self) -> Vec<BehaviorScript> {
        self.all("behavior_script")
    }
    pub fn behavior_instances(&self) -> Vec<BehaviorInstance> {
        self.all("behavior_instance")
    }
    pub fn zigbee_device_discovery(&self) -> Option<ZigbeeDeviceDiscovery> {
        self.all("zigbee_device_discovery").into_iter().next()
    }
    pub fn zigbee_connectivity(&self) -> Vec<ZigbeeConnectivity> {
        self.all("zigbee_connectivity")
    }

    /// The light named `name` (case ignored) or with this id.
    pub fn find_light(&self, name_or_id: &str) -> Option<Light> {
        self.lights()
            .into_iter()
            .find(|l| l.id == name_or_id || l.metadata.name.eq_ignore_ascii_case(name_or_id))
    }

    /// The light services of a room (its children are devices) or of a zone (its
    /// children are lights, or devices), in the order of its children.
    pub fn lights_of(&self, group_id: &str) -> Vec<String> {
        let Some(group) = self.one::<Group>(group_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for child in &group.children {
            match child.rtype.as_str() {
                "light" => out.push(child.rid.clone()),
                "device" => {
                    if let Some(d) = self.one::<Device>(&child.rid) {
                        out.extend(
                            d.services
                                .iter()
                                .filter(|s| s.rtype == "light")
                                .map(|s| s.rid.clone()),
                        );
                    }
                }
                _ => {}
            }
        }
        out.dedup();
        out
    }

    /// The `grouped_light` that commands all the lights of a room or zone.
    pub fn grouped_light_of(&self, group_id: &str) -> Option<String> {
        self.one::<Group>(group_id)?
            .services
            .into_iter()
            .find(|s| s.rtype == "grouped_light")
            .map(|s| s.rid)
    }

    /// The room a device is in, if any (a device is in one room at most).
    pub fn room_of_device(&self, device_id: &str) -> Option<String> {
        self.rooms()
            .into_iter()
            .find(|r| r.children.iter().any(|c| c.rid == device_id))
            .map(|r| r.id)
    }

    /// Whether a device answers on the Zigbee network; true when the bridge does not
    /// say (a device without Zigbee, or not reported yet).
    pub fn reachable(&self, device_id: &str) -> bool {
        self.zigbee_connectivity()
            .into_iter()
            .find(|z| z.owner.rid == device_id)
            .is_none_or(|z| z.status == "connected" || z.status.is_empty())
    }

    /// The name of a resource: its own, or its owner's (a light takes its device's).
    pub fn name_of(&self, id: &str) -> Option<String> {
        let r = self.get(id)?;
        if let Some(name) = r.pointer("/metadata/name").and_then(Value::as_str) {
            return Some(name.to_owned());
        }
        let owner = r.pointer("/owner/rid").and_then(Value::as_str)?;
        if owner == id {
            return None;
        }
        self.name_of(owner)
    }
}

/// Merges `patch` into `target`: objects field by field, anything else replaced.
pub fn merge(target: &mut Value, patch: &Value) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn light(id: &str, name: &str, on: bool, bri: f64) -> Value {
        json!({"id": id, "type": "light", "metadata": {"name": name},
               "on": {"on": on}, "dimming": {"brightness": bri},
               "owner": {"rid": "dev", "rtype": "device"}})
    }

    fn event(kind: EventKind, data: Vec<Value>) -> Event {
        Event {
            id: "e".into(),
            kind,
            data,
        }
    }

    #[test]
    fn updates_merge_into_what_is_known() {
        let mut s = State::from_resources(vec![light("l1", "Desk", false, 50.0)]);
        s.apply(&event(
            EventKind::Update,
            vec![json!({"id": "l1", "type": "light", "on": {"on": true}})],
        ));
        let l = s.find_light("desk").unwrap();
        assert!(l.on.on);
        assert_eq!(l.dimming.unwrap().brightness, 50.0, "kept");
        assert_eq!(l.metadata.name, "Desk", "kept");
    }

    #[test]
    fn adds_and_deletes() {
        let mut s = State::default();
        s.apply(&event(
            EventKind::Add,
            vec![light("l2", "Lamp", true, 10.0)],
        ));
        assert_eq!(s.lights().len(), 1);
        assert_eq!(s.type_of("l2"), Some("light"));
        s.apply(&event(
            EventKind::Delete,
            vec![json!({"id": "l2", "type": "light"})],
        ));
        assert!(s.is_empty());
    }

    #[test]
    fn a_light_takes_its_devices_name_when_it_has_none() {
        let s = State::from_resources(vec![
            json!({"id": "l", "type": "light", "owner": {"rid": "dev", "rtype": "device"}}),
            json!({"id": "dev", "type": "device", "metadata": {"name": "Hall"}}),
        ]);
        assert_eq!(s.name_of("l").as_deref(), Some("Hall"));
        assert_eq!(s.name_of("missing"), None);
    }

    #[test]
    fn the_lights_of_rooms_and_zones() {
        let s = State::from_resources(vec![
            json!({"id": "d1", "type": "device", "services": [{"rid": "l1", "rtype": "light"},
                {"rid": "z1", "rtype": "zigbee_connectivity"}]}),
            json!({"id": "d2", "type": "device", "services": [{"rid": "l2", "rtype": "light"}]}),
            json!({"id": "z1", "type": "zigbee_connectivity", "owner": {"rid": "d1", "rtype": "device"},
                   "status": "connectivity_issue"}),
            json!({"id": "r", "type": "room", "children": [{"rid": "d1", "rtype": "device"},
                {"rid": "d2", "rtype": "device"}], "services": [{"rid": "g", "rtype": "grouped_light"}]}),
            json!({"id": "z", "type": "zone", "children": [{"rid": "l2", "rtype": "light"}]}),
        ]);
        assert_eq!(s.lights_of("r"), ["l1", "l2"]);
        assert_eq!(s.lights_of("z"), ["l2"]);
        assert!(s.lights_of("missing").is_empty());
        assert_eq!(s.grouped_light_of("r").as_deref(), Some("g"));
        assert_eq!(s.grouped_light_of("z"), None);
        assert_eq!(s.room_of_device("d2").as_deref(), Some("r"));
        assert_eq!(s.room_of_device("d9"), None);
        assert!(!s.reachable("d1"));
        assert!(s.reachable("d2"), "nothing said: reachable");
    }

    #[test]
    fn merge_replaces_arrays_and_values() {
        let mut v = json!({"a": {"b": 1, "c": [1, 2]}, "d": 1});
        merge(&mut v, &json!({"a": {"c": [3]}, "d": {"e": 2}}));
        assert_eq!(v, json!({"a": {"b": 1, "c": [3]}, "d": {"e": 2}}));
    }

    #[test]
    fn lists_are_in_a_stable_order() {
        let s = State::from_resources(vec![
            light("b", "Two", true, 1.0),
            light("a", "One", true, 1.0),
        ]);
        let names: Vec<_> = s.lights().into_iter().map(|l| l.metadata.name).collect();
        assert_eq!(names, ["One", "Two"]);
    }
}
