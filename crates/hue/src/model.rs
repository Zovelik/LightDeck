//! Typed views of the CLIP v2 resources the application uses.
//!
//! The bridge's state is kept as JSON ([`crate::State`]), because events carry only
//! the properties that changed; these types read it. Every field the bridge may leave
//! out has a default, and unknown fields are ignored, so newer firmware does not break
//! them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A reference to another resource: its id and type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResourceRef {
    pub rid: String,
    pub rtype: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Metadata {
    pub name: String,
    pub archetype: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct On {
    pub on: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dimming {
    /// 0 to 100 %.
    pub brightness: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MirekSchema {
    pub mirek_minimum: u16,
    pub mirek_maximum: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ColorTemperature {
    /// None while the light shows a colour rather than a white.
    pub mirek: Option<u16>,
    pub mirek_valid: bool,
    pub mirek_schema: MirekSchema,
}

/// A point of the CIE 1931 colour space.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Xy {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub struct Gamut {
    pub red: Xy,
    pub green: Xy,
    pub blue: Xy,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Color {
    pub xy: Xy,
    /// "A", "B", "C" or "other".
    pub gamut_type: String,
    pub gamut: Option<Gamut>,
}

/// A light service (a lamp, or one segment of a lamp).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Light {
    pub id: String,
    /// The device it belongs to.
    pub owner: ResourceRef,
    pub metadata: Metadata,
    pub on: On,
    /// Absent on lamps that only switch.
    pub dimming: Option<Dimming>,
    pub color_temperature: Option<ColorTemperature>,
    pub color: Option<Color>,
    /// Absent on lamps without effects.
    pub effects: Option<Effects>,
}

/// The effects a light offers (candle, fire, ...) and the one it shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// Always with "no_effect" first on the bridge.
    pub effect_values: Vec<String>,
    /// The effect shown, "no_effect" when none.
    pub status: String,
}

/// All the lights of a room or a zone, controlled together.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct GroupedLight {
    pub id: String,
    /// The room or zone (or the bridge, for every light).
    pub owner: ResourceRef,
    pub on: Option<On>,
    pub dimming: Option<Dimming>,
}

/// A room (its children are devices) or a zone (its children are light services).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: String,
    pub metadata: Metadata,
    pub children: Vec<ResourceRef>,
    pub services: Vec<ResourceRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ProductData {
    pub model_id: String,
    pub manufacturer_name: String,
    pub product_name: String,
    pub software_version: String,
}

/// A physical device: a lamp, a switch, a sensor, the bridge itself.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub metadata: Metadata,
    pub product_data: ProductData,
    pub services: Vec<ResourceRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SceneAction {
    pub target: ResourceRef,
    /// The light's settings in the scene (`on`, `dimming`, `color`, ...).
    pub action: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SceneStatus {
    /// "inactive", "static" or "dynamic_palette".
    pub active: String,
}

/// A scene of a room or a zone.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub id: String,
    pub metadata: Metadata,
    /// The room or zone it belongs to.
    pub group: ResourceRef,
    pub actions: Vec<SceneAction>,
    pub palette: Option<Value>,
    pub speed: Option<f64>,
    pub status: Option<SceneStatus>,
}

/// A time-based scene: other scenes through the day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SmartScene {
    pub id: String,
    pub metadata: Metadata,
    pub group: ResourceRef,
    /// "active" or "inactive".
    pub state: String,
}

/// Whether a device's firmware can be updated.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DeviceSoftwareUpdate {
    pub id: String,
    pub owner: ResourceRef,
    /// "no_update", "update_pending", "ready_to_install", "installing" or "unknown".
    pub state: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PowerState {
    /// "normal", "low" or "critical".
    pub battery_state: String,
    pub battery_level: Option<u8>,
}

/// The battery of a device that has one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DevicePower {
    pub id: String,
    pub owner: ResourceRef,
    pub power_state: PowerState,
}

/// The search for new Zigbee devices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ZigbeeDeviceDiscovery {
    pub id: String,
    pub owner: ResourceRef,
    /// "active" while searching, "ready" otherwise.
    pub status: String,
}

/// Whether a device answers on the Zigbee network.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ZigbeeConnectivity {
    pub id: String,
    pub owner: ResourceRef,
    /// "connected", "disconnected", "connectivity_issue" or "unidirectional_incoming".
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ScriptMetadata {
    pub name: String,
    pub category: String,
}

/// A template of automation offered by the bridge (wake up, timer, ...).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BehaviorScript {
    pub id: String,
    pub description: String,
    pub metadata: ScriptMetadata,
    pub configuration_schema: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct InstanceMetadata {
    pub name: String,
}

/// An automation: an instance of a [`BehaviorScript`].
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BehaviorInstance {
    pub id: String,
    pub script_id: String,
    pub enabled: bool,
    pub configuration: Value,
    pub metadata: InstanceMetadata,
    /// "initializing", "running", "disabled" or "errored".
    pub status: String,
    pub last_error: String,
}

/// The bridge itself, as a resource.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct BridgeResource {
    pub id: String,
    pub owner: ResourceRef,
    pub bridge_id: String,
}

/// The settings to change on a light or a group of lights; what is left out stays.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LightUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<On>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dimming: Option<Dimming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_temperature: Option<MirekUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<EffectUpdate>,
    /// The transition, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<Dynamics>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MirekUpdate {
    pub mirek: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ColorUpdate {
    pub xy: Xy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectUpdate {
    pub effect: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Dynamics {
    pub duration: u32,
}

impl LightUpdate {
    pub fn on(on: bool) -> Self {
        Self {
            on: Some(On { on }),
            ..Self::default()
        }
    }

    /// Brightness in percent, clamped to 0..=100.
    pub fn brightness(percent: f64) -> Self {
        Self {
            dimming: Some(Dimming {
                brightness: percent.clamp(0.0, 100.0),
            }),
            ..Self::default()
        }
    }

    /// A white, in mirek (1 000 000 / kelvin).
    pub fn mirek(mirek: u16) -> Self {
        Self {
            color_temperature: Some(MirekUpdate { mirek }),
            ..Self::default()
        }
    }

    pub fn xy(x: f64, y: f64) -> Self {
        Self {
            color: Some(ColorUpdate {
                xy: Xy {
                    x: x.clamp(0.0, 1.0),
                    y: y.clamp(0.0, 1.0),
                },
            }),
            ..Self::default()
        }
    }

    /// An effect by its name on the bridge ("candle", "fire", ...; "no_effect" stops it).
    pub fn effect(name: &str) -> Self {
        Self {
            effects: Some(EffectUpdate {
                effect: name.to_owned(),
            }),
            ..Self::default()
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("plain data")
    }
}

/// Kelvin to mirek and back (the bridge speaks mirek, people kelvin).
pub fn kelvin_to_mirek(kelvin: u32) -> u16 {
    (1_000_000 / kelvin.max(1)).clamp(1, u16::MAX as u32) as u16
}

pub fn mirek_to_kelvin(mirek: u16) -> u32 {
    1_000_000 / u32::from(mirek.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_light_reads_with_missing_and_unknown_fields() {
        let l: Light = serde_json::from_value(json!({
            "id": "a", "type": "light", "owner": {"rid": "d", "rtype": "device"},
            "metadata": {"name": "Desk", "archetype": "sultan_bulb", "function": "mixed"},
            "on": {"on": true}, "dimming": {"brightness": 42.5, "min_dim_level": 0.2},
            "color_temperature": {"mirek": null, "mirek_valid": false,
                "mirek_schema": {"mirek_minimum": 153, "mirek_maximum": 500}},
            "color": {"xy": {"x": 0.3, "y": 0.4}, "gamut_type": "C",
                "gamut": {"red": {"x": 0.69, "y": 0.3}, "green": {"x": 0.17, "y": 0.7},
                          "blue": {"x": 0.15, "y": 0.06}}},
            "a_future_field": 1
        }))
        .unwrap();
        assert_eq!(l.metadata.name, "Desk");
        assert!(l.on.on);
        assert_eq!(l.dimming.unwrap().brightness, 42.5);
        assert_eq!(l.color_temperature.unwrap().mirek, None);
        assert_eq!(l.color.unwrap().gamut_type, "C");
        let plain: Light = serde_json::from_value(json!({"id": "b", "on": {"on": false}})).unwrap();
        assert!(plain.dimming.is_none());
    }

    #[test]
    fn updates_send_only_what_changes() {
        assert_eq!(LightUpdate::on(true).to_json(), json!({"on": {"on": true}}));
        assert_eq!(
            LightUpdate::brightness(120.0).to_json(),
            json!({"dimming": {"brightness": 100.0}})
        );
        assert_eq!(
            LightUpdate::mirek(366).to_json(),
            json!({"color_temperature": {"mirek": 366}})
        );
        assert_eq!(
            LightUpdate::xy(0.5, 1.5).to_json(),
            json!({"color": {"xy": {"x": 0.5, "y": 1.0}}})
        );
        assert_eq!(
            LightUpdate::effect("candle").to_json(),
            json!({"effects": {"effect": "candle"}})
        );
    }

    #[test]
    fn devices_details_read() {
        let u: DeviceSoftwareUpdate = serde_json::from_value(json!({"id": "u",
            "owner": {"rid": "d", "rtype": "device"}, "state": "ready_to_install", "problems": []}))
        .unwrap();
        assert_eq!(u.state, "ready_to_install");
        let p: DevicePower = serde_json::from_value(json!({"id": "p",
            "power_state": {"battery_state": "normal", "battery_level": 87}}))
        .unwrap();
        assert_eq!(p.power_state.battery_level, Some(87));
        let s: SmartScene =
            serde_json::from_value(json!({"id": "s", "metadata": {"name": "Natural light"},
            "group": {"rid": "r", "rtype": "room"}, "state": "active", "week_timeslots": []}))
            .unwrap();
        assert_eq!(
            (s.metadata.name.as_str(), s.state.as_str()),
            ("Natural light", "active")
        );
    }

    #[test]
    fn effects_read() {
        let l: Light = serde_json::from_value(json!({"id": "a",
            "effects": {"effect_values": ["no_effect", "candle", "fire"], "status": "fire",
                        "status_values": ["no_effect", "candle", "fire"]}}))
        .unwrap();
        let e = l.effects.unwrap();
        assert_eq!(e.effect_values, ["no_effect", "candle", "fire"]);
        assert_eq!(e.status, "fire");
    }

    #[test]
    fn kelvin_and_mirek() {
        assert_eq!(kelvin_to_mirek(2700), 370);
        assert_eq!(kelvin_to_mirek(6500), 153);
        assert_eq!(mirek_to_kelvin(500), 2000);
        assert_eq!(kelvin_to_mirek(0), u16::MAX);
    }
}
