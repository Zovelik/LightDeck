//! The simulated installation: two rooms, a zone, five colour lamps and a dimmer
//! switch, four scenes (one dynamic) and a time-based one, and an automation, described
//! as a bridge describes them.

use serde_json::{Value, json};

/// Ids that look like the bridge's (UUIDs), from a counter.
#[derive(Debug, Default)]
pub struct Ids(u64);

impl Ids {
    pub fn fresh(&mut self) -> String {
        self.0 += 1;
        format!("{:08x}-0000-4000-8000-{:012x}", 0x11d3_c0de_u32, self.0)
    }
}

fn r(rid: &str, rtype: &str) -> Value {
    json!({"rid": rid, "rtype": rtype})
}

/// A colour lamp: its device, light and Zigbee link. Returns (device id, light id).
pub fn lamp(
    ids: &mut Ids,
    out: &mut Vec<Value>,
    name: &str,
    on: bool,
    bri: f64,
) -> (String, String) {
    let (dev, light, zc, sw) = (ids.fresh(), ids.fresh(), ids.fresh(), ids.fresh());
    out.push(json!({
        "id": dev, "type": "device",
        "metadata": {"name": name, "archetype": "sultan_bulb"},
        "product_data": {"model_id": "LCA001", "manufacturer_name": "Signify Netherlands B.V.",
            "product_name": "Hue color lamp", "software_version": "1.122.2",
            "product_archetype": "sultan_bulb", "certified": true},
        "services": [r(&light, "light"), r(&zc, "zigbee_connectivity"),
                     r(&sw, "device_software_update")]
    }));
    out.push(json!({
        "id": sw, "type": "device_software_update", "owner": r(&dev, "device"),
        "state": "no_update", "problems": []
    }));
    out.push(json!({
        "id": light, "type": "light", "owner": r(&dev, "device"),
        "metadata": {"name": name, "archetype": "sultan_bulb"},
        "on": {"on": on},
        "dimming": {"brightness": bri, "min_dim_level": 0.2},
        "color_temperature": {"mirek": 366, "mirek_valid": true,
            "mirek_schema": {"mirek_minimum": 153, "mirek_maximum": 500}},
        "color": {"xy": {"x": 0.4573, "y": 0.41}, "gamut_type": "C",
            "gamut": {"red": {"x": 0.6915, "y": 0.3083}, "green": {"x": 0.17, "y": 0.7},
                      "blue": {"x": 0.1532, "y": 0.0475}}},
        "dynamics": {"status": "none", "speed": 0.0},
        "effects": {"effect_values": ["no_effect", "candle", "fire", "sparkle"],
            "status": "no_effect", "status_values": ["no_effect", "candle", "fire", "sparkle"]},
        "mode": "normal"
    }));
    out.push(json!({
        "id": zc, "type": "zigbee_connectivity", "owner": r(&dev, "device"),
        "status": "connected", "mac_address": "00:17:88:01:00:00:00:00"
    }));
    (dev, light)
}

/// Every resource of the simulated bridge, for the bridge `bridge_id`.
pub fn resources(ids: &mut Ids, bridge_id: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let (bdev, bres, disco) = (ids.fresh(), ids.fresh(), ids.fresh());
    out.push(json!({
        "id": bdev, "type": "device",
        "metadata": {"name": "Hue Bridge", "archetype": "bridge_v2"},
        "product_data": {"model_id": "BSB002", "manufacturer_name": "Signify Netherlands B.V.",
            "product_name": "Hue Bridge", "software_version": "1.70.1970064010"},
        "services": [r(&bres, "bridge"), r(&disco, "zigbee_device_discovery")]
    }));
    out.push(
        json!({"id": bres, "type": "bridge", "owner": r(&bdev, "device"), "bridge_id": bridge_id}),
    );
    out.push(json!({
        "id": disco, "type": "zigbee_device_discovery", "owner": r(&bdev, "device"),
        "status": "ready", "action": {"action_type_values": ["search"]}
    }));

    let room = |ids: &mut Ids,
                out: &mut Vec<Value>,
                name: &str,
                archetype: &str,
                lamps: &[(&str, bool, f64)]| {
        let mut devices = Vec::new();
        let mut lights = Vec::new();
        for (n, on, bri) in lamps {
            let (d, l) = lamp(ids, out, n, *on, *bri);
            devices.push(d);
            lights.push(l);
        }
        let (room, group) = (ids.fresh(), ids.fresh());
        out.push(json!({
            "id": room, "type": "room",
            "metadata": {"name": name, "archetype": archetype},
            "children": devices.iter().map(|d| r(d, "device")).collect::<Vec<_>>(),
            "services": [r(&group, "grouped_light")]
        }));
        out.push(json!({
            "id": group, "type": "grouped_light", "owner": r(&room, "room"),
            "on": {"on": lamps.iter().any(|l| l.1)}, "dimming": {"brightness": 60.0}
        }));
        (room, lights)
    };
    let (living, living_lights) = room(
        ids,
        &mut out,
        "Living room",
        "living_room",
        &[
            ("Floor lamp", true, 80.0),
            ("Sofa", true, 45.0),
            ("Ceiling", false, 100.0),
        ],
    );
    let (kitchen, kitchen_lights) = room(
        ids,
        &mut out,
        "Kitchen",
        "kitchen",
        &[("Counter", false, 100.0), ("Pendant", false, 70.0)],
    );

    let (zone, zgroup) = (ids.fresh(), ids.fresh());
    let all: Vec<&String> = living_lights.iter().chain(&kitchen_lights).collect();
    out.push(json!({
        "id": zone, "type": "zone",
        "metadata": {"name": "Ground floor", "archetype": "downstairs"},
        "children": all.iter().map(|l| r(l, "light")).collect::<Vec<_>>(),
        "services": [r(&zgroup, "grouped_light")]
    }));
    out.push(json!({
        "id": zgroup, "type": "grouped_light", "owner": r(&zone, "zone"),
        "on": {"on": true}, "dimming": {"brightness": 60.0}
    }));

    let scene = |ids: &mut Ids,
                 name: &str,
                 group: &str,
                 gtype: &str,
                 lights: &[&String],
                 bri: f64,
                 mirek: u16| {
        json!({
            "id": ids.fresh(), "type": "scene",
            "metadata": {"name": name},
            "group": r(group, gtype),
            "actions": lights.iter().map(|l| json!({
                "target": r(l, "light"),
                "action": {"on": {"on": true}, "dimming": {"brightness": bri},
                           "color_temperature": {"mirek": mirek}}
            })).collect::<Vec<_>>(),
            "speed": 0.6,
            "status": {"active": "inactive"}
        })
    };
    let ll: Vec<&String> = living_lights.iter().collect();
    let kl: Vec<&String> = kitchen_lights.iter().collect();
    out.push(scene(ids, "Relax", &living, "room", &ll, 55.0, 447));
    out.push(scene(ids, "Concentrate", &kitchen, "room", &kl, 100.0, 233));
    out.push(scene(ids, "Evening", &zone, "zone", &all, 40.0, 400));
    // A dynamic scene: its lights drift through a palette.
    let mut sunset = scene(ids, "Sunset", &living, "room", &ll, 70.0, 450);
    sunset["palette"] = json!({
        "color": [
            {"color": {"xy": {"x": 0.58, "y": 0.38}}, "dimming": {"brightness": 70.0}},
            {"color": {"xy": {"x": 0.50, "y": 0.41}}, "dimming": {"brightness": 70.0}},
            {"color": {"xy": {"x": 0.45, "y": 0.27}}, "dimming": {"brightness": 70.0}}
        ],
        "dimming": [{"brightness": 70.0}], "color_temperature": [], "effects": []
    });
    out.push(sunset);

    out.push(json!({
        "id": ids.fresh(), "type": "smart_scene",
        "metadata": {"name": "Natural light"},
        "group": r(&living, "room"),
        "week_timeslots": [], "transition_duration": 60000, "state": "inactive"
    }));

    // A dimmer switch on batteries, in the living room.
    let (sdev, sbtn, spow, szc) = (ids.fresh(), ids.fresh(), ids.fresh(), ids.fresh());
    out.push(json!({
        "id": sdev, "type": "device",
        "metadata": {"name": "Dimmer switch", "archetype": "unknown_archetype"},
        "product_data": {"model_id": "RWL022", "manufacturer_name": "Signify Netherlands B.V.",
            "product_name": "Hue dimmer switch", "software_version": "2.44.0",
            "product_archetype": "unknown_archetype", "certified": true},
        "services": [r(&sbtn, "button"), r(&spow, "device_power"), r(&szc, "zigbee_connectivity")]
    }));
    out.push(
        json!({"id": sbtn, "type": "button", "owner": r(&sdev, "device"),
        "metadata": {"control_id": 1}, "button": {"last_event": "short_release"}}),
    );
    out.push(
        json!({"id": spow, "type": "device_power", "owner": r(&sdev, "device"),
        "power_state": {"battery_state": "normal", "battery_level": 87}}),
    );
    out.push(
        json!({"id": szc, "type": "zigbee_connectivity", "owner": r(&sdev, "device"),
        "status": "connected", "mac_address": "00:17:88:01:00:00:00:01"}),
    );

    // Automation templates, as a bridge lists them (their schemas by reference), and
    // an automation of each kind LightDeck edits, one it does not, and one in error.
    let mut script = |ids: &mut Ids, name: &str, schema: &str, description: &str| {
        let id = ids.fresh();
        out.push(json!({
            "id": id, "type": "behavior_script", "description": description,
            "metadata": {"name": name, "category": "automation"},
            "configuration_schema": {"$ref": schema},
            "trigger_schema": {}, "state_schema": {}, "version": "0.0.1",
            "supported_features": []
        }));
        id
    };
    let wake = script(
        ids,
        "Wake up",
        "basic_wake_up_config.json#",
        "Get your body in the mood to wake up by fading on the lights in the morning.",
    );
    let sleep = script(
        ids,
        "Go to sleep",
        "basic_goto_sleep_config.json#",
        "Fade the lights out slowly before bed.",
    );
    let timer = script(
        ids,
        "Timer",
        "timer_config.json#",
        "Turn the lights off after a while.",
    );
    let _schedule = script(
        ids,
        "Schedule",
        "schedule_config.json#",
        "Turn the lights on at a time of day.",
    );
    let motion = script(
        ids,
        "Motion sensor",
        "motion_sensor_config.json#",
        "Turn the lights on when motion is detected.",
    );
    let switch = script(
        ids,
        "Hue dimmer switch",
        "dimmer_switch_config.json#",
        "What the buttons of a dimmer switch do.",
    );
    let natural = script(
        ids,
        "Natural light",
        "natural_light_config.json#",
        "Follow the light of the day.",
    );
    let mut instance =
        |ids: &mut Ids, script: &str, name: &str, enabled: bool, configuration: Value| {
            out.push(json!({
                "id": ids.fresh(), "type": "behavior_instance",
                "script_id": script, "enabled": enabled, "configuration": configuration,
                "metadata": {"name": name},
                "status": if enabled { "running" } else { "disabled" }, "last_error": "",
                "dependees": []
            }));
        };
    instance(
        ids,
        &wake,
        "Weekday wake up",
        true,
        json!({"when": {"time_point": {"type": "time", "time": {"hour": 7, "minute": 0}},
                        "recurrence_days": ["monday", "tuesday", "wednesday", "thursday", "friday"]},
               "where": [{"group": r(&living, "room")}], "fade_in_duration": {"seconds": 1800},
               "style": "sunrise"}),
    );
    instance(
        ids,
        &sleep,
        "Bedtime",
        false,
        json!({"when": {"time_point": {"type": "time", "time": {"hour": 23, "minute": 15}},
                        "recurrence_days": ["sunday", "monday", "tuesday", "wednesday", "thursday"]},
               "where": [{"group": r(&living, "room")}], "fade_out_duration": {"seconds": 900},
               "end_state": "turn_off"}),
    );
    instance(
        ids,
        &timer,
        "Kitchen timer",
        false,
        json!({"duration": {"seconds": 600}, "where": [{"group": r(&kitchen, "room")}],
               "end_state": "turn_off"}),
    );
    instance(
        ids,
        &motion,
        "Hallway motion",
        true,
        json!({"motion": {"motion_service": {"rid": "11d3c0de-0000-4000-8000-0000000000ff", "rtype": "motion"}},
               "where": [{"group": r(&kitchen, "room")}],
               "when": {"timeslots": [{"start_time": {"kind": "sunset"},
                                       "on_motion": {"recall_single": [{"action": "all_on"}]},
                                       "on_no_motion": {"after": {"minutes": 5},
                                                        "recall_single": [{"action": "all_off"}]}}]}}),
    );
    instance(
        ids,
        &switch,
        "Dimmer switch",
        true,
        json!({"device": r(&sdev, "device"), "model_id": "RWL022",
               "buttons": {sbtn.clone(): {"on_short_release": {"recall_single": [{"action": "all_on"}]}}},
               "where": [{"group": r(&living, "room")}]}),
    );
    instance(
        ids,
        &natural,
        "Living room daylight",
        true,
        json!({"where": [{"group": r(&living, "room")}], "colour": "natural"}),
    );
    // An automation the bridge could not run.
    instance(ids, &natural, "Old daylight", true, json!({"where": []}));
    let last = out.len() - 1;
    out[last]["status"] = json!("errored");
    out[last]["last_error"] = json!("no group found");
    out
}
