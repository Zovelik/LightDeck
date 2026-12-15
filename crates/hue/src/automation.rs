//! Automations: which bridge templates (`behavior_script`) LightDeck knows how to edit,
//! the JSON schemas their configurations must follow, and a validator for them.
//!
//! A bridge describes a template's configuration with a JSON schema. Most bridges give
//! only a reference to it (`{"$ref": "basic_wake_up_config.json#"}`), not the schema
//! itself: for the templates it edits, LightDeck carries its own schema of the fields
//! it writes, and checks every configuration against the bridge's schema when the
//! bridge gives it, and against its own otherwise. A template LightDeck does not know
//! is never edited, so a configuration is never corrupted.

use serde_json::{Value, json};

use crate::model::BehaviorScript;

/// The templates with an editor in LightDeck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    WakeUp,
    GoToSleep,
    Timer,
    Schedule,
    Motion,
    Switch,
}

impl Template {
    /// The template of a bridge's script, when LightDeck has an editor for it: by the
    /// name of its schema, else by its own name.
    pub fn of(script: &BehaviorScript) -> Option<Template> {
        let reference = script
            .configuration_schema
            .get("$ref")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let name = script.metadata.name.to_ascii_lowercase();
        let has = |words: &[&str]| {
            words
                .iter()
                .any(|w| reference.contains(w) || name.contains(w))
        };
        if has(&["wake_up", "wake up", "wakeup"]) {
            Some(Template::WakeUp)
        } else if has(&["goto_sleep", "go_to_sleep", "go to sleep", "sleep"]) {
            Some(Template::GoToSleep)
        } else if has(&["timer"]) {
            Some(Template::Timer)
        } else if has(&["schedule"]) {
            Some(Template::Schedule)
        } else if has(&["motion"]) {
            Some(Template::Motion)
        } else if has(&["switch", "dimmer", "tap"]) {
            Some(Template::Switch)
        } else {
            None
        }
    }

    /// LightDeck can make a new automation of this template from nothing: those that
    /// need a sensor's or a switch's own settings are edited only.
    pub fn creatable(self) -> bool {
        matches!(
            self,
            Template::WakeUp | Template::GoToSleep | Template::Timer | Template::Schedule
        )
    }

    /// The fields its editor shows.
    pub fn fields(self) -> &'static [Field] {
        use Field::*;
        match self {
            Template::WakeUp => &[Time, Days, Rooms, FadeIn, OffAfter],
            Template::GoToSleep => &[Time, Days, Rooms, FadeOut],
            Template::Timer => &[Duration, Rooms, EndState],
            Template::Schedule => &[Time, Days, Rooms],
            Template::Motion => &[Rooms, NoMotion],
            Template::Switch => &[],
        }
    }

    /// LightDeck's own schema of the fields it writes. Other fields are left as the
    /// bridge has them, and allowed.
    pub fn schema(self) -> Value {
        let time = json!({
            "type": "object", "required": ["hour", "minute"],
            "properties": {
                "hour": {"type": "integer", "minimum": 0, "maximum": 23},
                "minute": {"type": "integer", "minimum": 0, "maximum": 59}
            }
        });
        let when = json!({
            "type": "object", "required": ["time_point"],
            "properties": {
                "time_point": {"type": "object", "required": ["type", "time"],
                    "properties": {"type": {"enum": ["time"]}, "time": time}},
                "recurrence_days": {"type": "array", "uniqueItems": true, "maxItems": 7,
                    "items": {"enum": DAYS}}
            }
        });
        let groups = json!({
            "type": "array", "minItems": 1,
            "items": {"type": "object", "required": ["group"], "properties": {
                "group": {"type": "object", "required": ["rid", "rtype"], "properties": {
                    "rid": {"type": "string", "minLength": 1},
                    "rtype": {"enum": ["room", "zone"]}
                }}
            }}
        });
        let seconds = |max: u64| {
            json!({"type": "object", "required": ["seconds"], "properties": {
                "seconds": {"type": "integer", "minimum": 0, "maximum": max}}})
        };
        match self {
            Template::WakeUp => json!({
                "type": "object", "required": ["when", "where", "fade_in_duration"],
                "properties": {"when": when, "where": groups, "fade_in_duration": seconds(3600),
                               "turn_lights_off_after": seconds(14400)}
            }),
            Template::GoToSleep => json!({
                "type": "object", "required": ["when", "where", "fade_out_duration"],
                "properties": {"when": when, "where": groups, "fade_out_duration": seconds(3600)}
            }),
            Template::Timer => json!({
                "type": "object", "required": ["duration", "where"],
                "properties": {"duration": seconds(86400), "where": groups,
                               "end_state": {"enum": ["turn_off", "last_state"]}}
            }),
            Template::Schedule => json!({
                "type": "object", "required": ["when", "where"],
                "properties": {"when": when, "where": groups}
            }),
            Template::Motion => json!({"type": "object", "properties": {"where": groups}}),
            Template::Switch => json!({"type": "object"}),
        }
    }

    /// A new configuration, the editor's fields set by `form`.
    pub fn create(self, form: &Form) -> Option<Value> {
        let base = match self {
            Template::WakeUp => json!({"style": "sunrise", "fade_in_duration": {"seconds": 1800}}),
            Template::GoToSleep => {
                json!({"end_state": "turn_off", "fade_out_duration": {"seconds": 1800}})
            }
            Template::Timer => json!({"end_state": "turn_off"}),
            Template::Schedule => json!({}),
            Template::Motion | Template::Switch => return None,
        };
        Some(self.apply(&base, form))
    }

    /// `config` with the editor's fields set by `form`; every other field as it was.
    pub fn apply(self, config: &Value, form: &Form) -> Value {
        let mut c = config.clone();
        if !c.is_object() {
            c = json!({});
        }
        for field in self.fields() {
            match field {
                Field::Time => {
                    set(&mut c, "/when/time_point/type", json!("time"));
                    set(
                        &mut c,
                        "/when/time_point/time",
                        json!({"hour": form.hour.min(23), "minute": form.minute.min(59)}),
                    );
                }
                Field::Days => {
                    let days: Vec<&str> = DAYS
                        .iter()
                        .zip(form.days)
                        .filter(|(_, on)| *on)
                        .map(|(d, _)| *d)
                        .collect();
                    set(&mut c, "/when/recurrence_days", json!(days));
                }
                Field::Rooms => {
                    let groups: Vec<Value> = form
                        .rooms
                        .iter()
                        .map(|(rid, rtype)| json!({"group": {"rid": rid, "rtype": rtype}}))
                        .collect();
                    set(&mut c, "/where", json!(groups));
                }
                Field::FadeIn => set(
                    &mut c,
                    "/fade_in_duration/seconds",
                    json!(form.minutes * 60),
                ),
                Field::FadeOut => set(
                    &mut c,
                    "/fade_out_duration/seconds",
                    json!(form.minutes * 60),
                ),
                Field::Duration => set(&mut c, "/duration/seconds", json!(form.minutes * 60)),
                Field::OffAfter => {
                    if form.off_after_minutes == 0 {
                        if let Some(o) = c.as_object_mut() {
                            o.remove("turn_lights_off_after");
                        }
                    } else {
                        set(
                            &mut c,
                            "/turn_lights_off_after/seconds",
                            json!(form.off_after_minutes * 60),
                        );
                    }
                }
                Field::EndState => set(
                    &mut c,
                    "/end_state",
                    json!(if form.end_off {
                        "turn_off"
                    } else {
                        "last_state"
                    }),
                ),
                Field::NoMotion => {
                    // Every time slot's "no motion" delay.
                    if let Some(slots) = c
                        .pointer_mut("/when/timeslots")
                        .and_then(Value::as_array_mut)
                    {
                        for slot in slots {
                            if slot.pointer("/on_no_motion/after").is_some() {
                                set(
                                    slot,
                                    "/on_no_motion/after",
                                    json!({"minutes": form.minutes}),
                                );
                            }
                        }
                    }
                }
            }
        }
        c
    }

    /// The editor's fields as `config` has them.
    pub fn read(self, config: &Value) -> Form {
        let num = |p: &str| config.pointer(p).and_then(Value::as_u64).unwrap_or(0);
        let mut form = Form {
            hour: num("/when/time_point/time/hour").min(23) as u8,
            minute: num("/when/time_point/time/minute").min(59) as u8,
            off_after_minutes: (num("/turn_lights_off_after/seconds") / 60) as u32,
            end_off: config.get("end_state").and_then(Value::as_str) != Some("last_state"),
            ..Form::default()
        };
        if let Some(days) = config
            .pointer("/when/recurrence_days")
            .and_then(Value::as_array)
        {
            for (i, d) in DAYS.iter().enumerate() {
                form.days[i] = days.iter().any(|x| x == d);
            }
        }
        form.rooms = config
            .get("where")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|w| {
                let rid = w.pointer("/group/rid")?.as_str()?.to_owned();
                let rtype = w.pointer("/group/rtype")?.as_str()?.to_owned();
                Some((rid, rtype))
            })
            .collect();
        let seconds = match self {
            Template::WakeUp => num("/fade_in_duration/seconds"),
            Template::GoToSleep => num("/fade_out_duration/seconds"),
            Template::Timer => num("/duration/seconds"),
            _ => 0,
        };
        form.minutes = (seconds / 60) as u32;
        if self == Template::Motion {
            form.minutes = config
                .pointer("/when/timeslots")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find_map(|s| s.pointer("/on_no_motion/after/minutes")?.as_u64())
                .unwrap_or(0) as u32;
        }
        form
    }
}

/// The days of the week, as the bridge names them, Monday first.
pub const DAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// A field of an editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The time it starts.
    Time,
    /// The days it repeats.
    Days,
    /// The rooms or zones it acts on.
    Rooms,
    /// How long the lights take to come on, in minutes.
    FadeIn,
    /// How long they take to go off, in minutes.
    FadeOut,
    /// A timer's length, in minutes.
    Duration,
    /// Wake-up: lights off again after this many minutes (0: left on).
    OffAfter,
    /// Timer: lights off at the end, or back as they were.
    EndState,
    /// Motion sensor: lights off after this many minutes without motion.
    NoMotion,
}

/// What an editor shows and the user changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Form {
    pub hour: u8,
    pub minute: u8,
    /// Monday first.
    pub days: [bool; 7],
    /// (id, "room" or "zone").
    pub rooms: Vec<(String, String)>,
    /// A fade, a timer's length, or the delay without motion.
    pub minutes: u32,
    pub off_after_minutes: u32,
    pub end_off: bool,
}

/// Sets the value at a JSON pointer, making the objects on the way.
fn set(target: &mut Value, pointer: &str, value: Value) {
    let mut at = target;
    let parts: Vec<&str> = pointer.split('/').skip(1).collect();
    for (i, part) in parts.iter().enumerate() {
        if !at.is_object() {
            *at = json!({});
        }
        let o = at.as_object_mut().expect("an object");
        if i == parts.len() - 1 {
            o.insert((*part).to_owned(), value);
            return;
        }
        at = o.entry((*part).to_owned()).or_insert_with(|| json!({}));
    }
}

/// The schema to check a configuration of this script against: the bridge's own when
/// it gives one, else LightDeck's for the templates it knows.
pub fn schema_of(script: &BehaviorScript) -> Option<Value> {
    let given = &script.configuration_schema;
    let inline = given
        .as_object()
        .is_some_and(|o| o.contains_key("type") || o.contains_key("properties"));
    if inline {
        Some(given.clone())
    } else {
        Template::of(script).map(Template::schema)
    }
}

/// Checks `value` against a JSON schema: the keywords configuration schemas use
/// (`type`, `properties`, `required`, `additionalProperties`, `items`, `enum`,
/// `const`, `minimum`, `maximum`, `minLength`, `maxLength`, `minItems`, `maxItems`,
/// `uniqueItems`, `oneOf`, `anyOf`, `allOf`, and `$ref` within the schema). Returns
/// the problems found, with where they are; empty when it follows the schema.
pub fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    check(schema, schema, value, "", &mut problems, 0);
    problems
}

fn check(root: &Value, schema: &Value, value: &Value, at: &str, out: &mut Vec<String>, depth: u32) {
    let place = if at.is_empty() { "/" } else { at };
    if depth > 64 {
        out.push(format!("{place}: schema too deep"));
        return;
    }
    let Some(s) = schema.as_object() else {
        // `true` or a missing schema accepts anything; `false` nothing.
        if schema == &Value::Bool(false) {
            out.push(format!("{place}: not allowed"));
        }
        return;
    };
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        // A reference outside this schema cannot be checked here.
        if let Some(Some(target)) = r.strip_prefix('#').map(|p| root.pointer(p)) {
            check(root, target, value, at, out, depth + 1);
        }
    }
    if let Some(t) = s.get("type") {
        let types: Vec<&str> = match t {
            Value::String(one) => vec![one.as_str()],
            Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        if !types.is_empty() && !types.iter().any(|t| is_type(value, t)) {
            out.push(format!("{place}: should be {}", types.join(" or ")));
            return;
        }
    }
    if let Some(choices) = s.get("enum").and_then(Value::as_array)
        && !choices.contains(value)
    {
        out.push(format!("{place}: not one of the values allowed"));
    }
    if let Some(c) = s.get("const")
        && c != value
    {
        out.push(format!("{place}: should be {c}"));
    }
    if let Some(n) = value.as_f64() {
        if let Some(min) = s.get("minimum").and_then(Value::as_f64)
            && n < min
        {
            out.push(format!("{place}: below {min}"));
        }
        if let Some(max) = s.get("maximum").and_then(Value::as_f64)
            && n > max
        {
            out.push(format!("{place}: above {max}"));
        }
    }
    if let Some(text) = value.as_str() {
        let len = text.chars().count() as u64;
        if let Some(min) = s.get("minLength").and_then(Value::as_u64)
            && len < min
        {
            out.push(format!("{place}: shorter than {min}"));
        }
        if let Some(max) = s.get("maxLength").and_then(Value::as_u64)
            && len > max
        {
            out.push(format!("{place}: longer than {max}"));
        }
    }
    if let Some(items) = value.as_array() {
        let len = items.len() as u64;
        if let Some(min) = s.get("minItems").and_then(Value::as_u64)
            && len < min
        {
            out.push(format!("{place}: fewer than {min} items"));
        }
        if let Some(max) = s.get("maxItems").and_then(Value::as_u64)
            && len > max
        {
            out.push(format!("{place}: more than {max} items"));
        }
        if s.get("uniqueItems") == Some(&Value::Bool(true))
            && items
                .iter()
                .enumerate()
                .any(|(i, x)| items[..i].contains(x))
        {
            out.push(format!("{place}: items repeated"));
        }
        if let Some(each) = s.get("items") {
            for (i, item) in items.iter().enumerate() {
                check(root, each, item, &format!("{at}/{i}"), out, depth + 1);
            }
        }
    }
    if let Some(o) = value.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        for key in s
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !o.contains_key(key) {
                out.push(format!("{at}/{key}: missing"));
            }
        }
        for (key, v) in o {
            let path = format!("{at}/{key}");
            match props.and_then(|p| p.get(key)) {
                Some(sub) => check(root, sub, v, &path, out, depth + 1),
                None => match s.get("additionalProperties") {
                    Some(Value::Bool(false)) => out.push(format!("{path}: not allowed")),
                    Some(sub @ Value::Object(_)) => check(root, sub, v, &path, out, depth + 1),
                    _ => {}
                },
            }
        }
    }
    if let Some(all) = s.get("allOf").and_then(Value::as_array) {
        for sub in all {
            check(root, sub, value, at, out, depth + 1);
        }
    }
    let passing = |subs: &Vec<Value>| {
        subs.iter()
            .filter(|sub| {
                let mut p = Vec::new();
                check(root, sub, value, at, &mut p, depth + 1);
                p.is_empty()
            })
            .count()
    };
    if let Some(any) = s.get("anyOf").and_then(Value::as_array)
        && passing(any) == 0
    {
        out.push(format!("{place}: matches none of the forms allowed"));
    }
    if let Some(one) = s.get("oneOf").and_then(Value::as_array)
        && passing(one) != 1
    {
        out.push(format!("{place}: should match exactly one form"));
    }
}

fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ScriptMetadata;

    fn script(name: &str, schema: Value) -> BehaviorScript {
        BehaviorScript {
            id: "s".into(),
            description: String::new(),
            metadata: ScriptMetadata {
                name: name.into(),
                ..ScriptMetadata::default()
            },
            configuration_schema: schema,
        }
    }

    #[test]
    fn templates_are_known_by_their_schema_or_name() {
        let by_ref = |r: &str| Template::of(&script("x", json!({"$ref": r})));
        assert_eq!(by_ref("basic_wake_up_config.json#"), Some(Template::WakeUp));
        assert_eq!(
            by_ref("basic_goto_sleep_config.json#"),
            Some(Template::GoToSleep)
        );
        assert_eq!(by_ref("timer_config.json#"), Some(Template::Timer));
        assert_eq!(by_ref("natural_light_config.json#"), None);
        assert_eq!(
            Template::of(&script("Motion sensor", json!({}))),
            Some(Template::Motion)
        );
        assert_eq!(
            Template::of(&script("Hue dimmer switch", json!({}))),
            Some(Template::Switch)
        );
    }

    #[test]
    fn the_schema_used_is_the_bridges_when_given() {
        let inline = json!({"type": "object", "required": ["x"]});
        assert_eq!(schema_of(&script("Wake up", inline.clone())), Some(inline));
        assert!(schema_of(&script("Wake up", json!({"$ref": "a.json#"}))).is_some());
        assert_eq!(
            schema_of(&script("Natural light", json!({"$ref": "n.json#"}))),
            None
        );
    }

    #[test]
    fn a_form_round_trips_and_keeps_other_fields() {
        let config = json!({
            "when": {"time_point": {"type": "time", "time": {"hour": 7, "minute": 0}},
                     "recurrence_days": ["monday", "friday"]},
            "where": [{"group": {"rid": "r1", "rtype": "room"}}],
            "fade_in_duration": {"seconds": 1800},
            "style": "sunrise", "unknown": {"kept": true}
        });
        let t = Template::WakeUp;
        let mut form = t.read(&config);
        assert_eq!((form.hour, form.minute, form.minutes), (7, 0, 30));
        assert_eq!(form.days, [true, false, false, false, true, false, false]);
        assert_eq!(form.rooms, vec![("r1".to_string(), "room".to_string())]);
        form.hour = 6;
        form.minute = 45;
        form.days[5] = true;
        form.minutes = 20;
        form.off_after_minutes = 60;
        let out = t.apply(&config, &form);
        assert_eq!(out["unknown"], json!({"kept": true}));
        assert_eq!(out["style"], "sunrise");
        assert_eq!(
            out["when"]["time_point"]["time"],
            json!({"hour": 6, "minute": 45})
        );
        assert_eq!(
            out["when"]["recurrence_days"],
            json!(["monday", "friday", "saturday"])
        );
        assert_eq!(out["fade_in_duration"]["seconds"], 1200);
        assert_eq!(out["turn_lights_off_after"]["seconds"], 3600);
        assert!(validate(&t.schema(), &out).is_empty());
        assert_eq!(t.read(&out), form);
    }

    #[test]
    fn new_configurations_follow_their_schema() {
        let form = Form {
            hour: 22,
            minute: 30,
            days: [true; 7],
            rooms: vec![("r1".into(), "room".into()), ("z1".into(), "zone".into())],
            minutes: 15,
            off_after_minutes: 0,
            end_off: false,
        };
        for t in [
            Template::WakeUp,
            Template::GoToSleep,
            Template::Timer,
            Template::Schedule,
        ] {
            let c = t.create(&form).unwrap();
            assert!(validate(&t.schema(), &c).is_empty(), "{t:?}: {c}");
        }
        assert_eq!(
            Template::Timer.create(&form).unwrap()["end_state"],
            "last_state"
        );
        assert!(Template::Motion.create(&form).is_none());
        // No room: refused before it is sent.
        let none = Form {
            rooms: vec![],
            ..form
        };
        let c = Template::Timer.create(&none).unwrap();
        assert_eq!(
            validate(&Template::Timer.schema(), &c),
            vec!["/where: fewer than 1 items"]
        );
    }

    #[test]
    fn the_motion_delay_changes_only_where_it_is() {
        let config = json!({"when": {"timeslots": [
            {"on_motion": {}, "on_no_motion": {"after": {"minutes": 5}, "x": 1}},
            {"on_motion": {}}
        ]}});
        let t = Template::Motion;
        let mut form = t.read(&config);
        assert_eq!(form.minutes, 5);
        form.minutes = 12;
        form.rooms = vec![("r".into(), "room".into())];
        let out = t.apply(&config, &form);
        assert_eq!(
            out["when"]["timeslots"][0]["on_no_motion"],
            json!({"after": {"minutes": 12}, "x": 1})
        );
        assert!(out["when"]["timeslots"][1].get("on_no_motion").is_none());
    }

    #[test]
    fn validation_finds_each_problem() {
        let schema = json!({
            "type": "object",
            "required": ["a", "b"],
            "additionalProperties": false,
            "definitions": {"small": {"type": "integer", "maximum": 3}},
            "properties": {
                "a": {"$ref": "#/definitions/small"},
                "b": {"type": "array", "items": {"enum": ["x", "y"]}, "uniqueItems": true},
                "c": {"oneOf": [{"type": "string"}, {"type": "integer"}]},
                "d": {"type": "string", "minLength": 2}
            }
        });
        assert!(validate(&schema, &json!({"a": 2, "b": ["x"], "c": 1, "d": "ok"})).is_empty());
        let problems = validate(
            &schema,
            &json!({"a": 5, "b": ["x", "x", "z"], "c": true, "e": 1, "d": "k"}),
        );
        assert_eq!(
            problems,
            vec![
                "/a: above 3",
                "/b: items repeated",
                "/b/2: not one of the values allowed",
                "/c: should match exactly one form",
                "/d: shorter than 2",
                "/e: not allowed",
            ]
        );
        assert_eq!(validate(&schema, &json!([])), vec!["/: should be object"]);
        assert_eq!(validate(&schema, &json!({"a": 1}))[0], "/b: missing");
    }
}
