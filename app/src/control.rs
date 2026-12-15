//! The rooms, zones, lights, scenes and devices in the window: what the link reports
//! ([`Home`]) shown in the `Home` global, and the window's commands sent to the link.
//!
//! The lists are updated in place, row by row, so a slider being dragged is never
//! rebuilt under the pointer by a change arriving meanwhile.

use std::cell::RefCell;
use std::collections::HashMap;

use hue::LightUpdate;
use hue::color::{self, Rgb};
use hue::model::{Gamut, kelvin_to_mirek};
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

use crate::home::{DeviceView, GroupView, Home, Kind, LightView, SceneView};
use crate::link::{self, Cmd, Notice};
use crate::{AppWindow, DeviceItem, GroupItem, LightItem, SceneItem, SceneLightItem, Tint};

/// How many recent colours are kept.
const RECENT: usize = 8;
/// The colour wheel's size in pixels (drawn at 220 logical pixels; sharp up to 2x).
const WHEEL_PIXELS: u32 = 440;

thread_local! {
    /// What the link reported last.
    static LAST: RefCell<Home> = RefCell::default();
    /// The colours picked recently, newest first.
    static RECENT_COLOURS: RefCell<Vec<[u8; 3]>> = const { RefCell::new(Vec::new()) };
    /// The colour last picked on the wheel, by light.
    static PICKED: RefCell<HashMap<String, [u8; 3]>> = RefCell::default();
    /// The wheels drawn, by gamut.
    static WHEELS: RefCell<Vec<([u64; 6], Image)>> = const { RefCell::new(Vec::new()) };
    /// The favourite scenes, kept in the settings.
    static FAVOURITES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The favourite scenes, from the settings.
pub fn set_favourites(ids: Vec<String>) {
    FAVOURITES.with(|f| *f.borrow_mut() = ids);
}

fn favourite(id: &str) -> bool {
    FAVOURITES.with(|f| f.borrow().iter().any(|x| x == id))
}

/// Shows again what the link reported last (after a change of the favourites).
pub fn refresh(ui: &AppWindow) {
    LAST.with(|h| {
        let home = h.borrow();
        show_lists(ui, &home);
        show_open(ui, &home);
    });
}

/// The window's commands for the lights, rooms and zones, to the link.
pub fn wire(ui: &AppWindow, handle: link::Handle) {
    let g = ui.global::<crate::Home>();
    let send = move |cmd: Cmd| handle.send(cmd);

    let s = send.clone();
    g.on_group_on(move |id, on| s(Cmd::Group(id.into(), LightUpdate::on(on))));
    let s = send.clone();
    g.on_group_brightness(move |id, v| s(Cmd::Group(id.into(), dim(v))));
    let s = send.clone();
    g.on_light_on(move |id, on| s(Cmd::Light(id.into(), LightUpdate::on(on))));
    let s = send.clone();
    g.on_light_brightness(move |id, v| s(Cmd::Light(id.into(), dim(v))));
    let s = send.clone();
    g.on_light_kelvin(move |id, k| {
        let mut u = LightUpdate::mirek(kelvin_to_mirek(k.max(1) as u32));
        u.on = Some(hue::model::On { on: true });
        s(Cmd::Light(id.into(), u));
    });
    let s = send.clone();
    g.on_light_pick(move |id, x, y| {
        let rgb = color::wheel_to_rgb(f64::from(x), f64::from(y));
        PICKED.with(|p| p.borrow_mut().insert(id.to_string(), rgb.to_u8()));
        s(Cmd::Light(id.to_string(), tint(&id, rgb)));
    });
    g.on_light_picked({
        let weak = ui.as_weak();
        move |id| {
            let Some(c) = PICKED.with(|p| p.borrow_mut().remove(id.as_str())) else {
                return;
            };
            remember(c);
            if let Some(ui) = weak.upgrade() {
                show_recent(&ui);
            }
        }
    });
    let s = send.clone();
    g.on_light_swatch(move |id, c| {
        let rgb = Rgb::from_u8(c.red(), c.green(), c.blue());
        s(Cmd::Light(id.to_string(), tint(&id, rgb)));
    });
    let s = send.clone();
    g.on_light_effect(move |id, e| {
        let name = if e.is_empty() {
            "no_effect"
        } else {
            e.as_str()
        };
        let mut u = LightUpdate::effect(name);
        u.on = Some(hue::model::On { on: true });
        s(Cmd::Light(id.into(), u));
    });
    let s = send.clone();
    g.on_create(move |zone, name| {
        s(Cmd::Create {
            zone,
            name: name.into(),
        })
    });
    let s = send.clone();
    g.on_rename(move |id, name| {
        s(Cmd::Rename {
            id: id.into(),
            name: name.into(),
        })
    });
    let s = send.clone();
    g.on_delete(move |id| s(Cmd::Delete(id.into())));
    let s = send.clone();
    g.on_move_light(move |light, to| {
        s(Cmd::MoveLight {
            light: light.into(),
            to: to.into(),
        })
    });
    let s = send.clone();
    g.on_leave_zone(move |zone, light| {
        s(Cmd::LeaveZone {
            zone: zone.into(),
            light: light.into(),
        })
    });
    let s = send.clone();
    g.on_recall(move |scene, dynamic| {
        s(Cmd::Recall {
            scene: scene.into(),
            dynamic,
        })
    });
    let s = send.clone();
    g.on_recall_smart(move |id| s(Cmd::RecallSmart(id.into())));
    let s = send.clone();
    g.on_capture(move |group, name| {
        s(Cmd::Capture {
            group: group.into(),
            name: name.into(),
        })
    });
    let s = send.clone();
    g.on_recapture(move |scene| s(Cmd::Recapture(scene.into())));
    let s = send.clone();
    g.on_scene_light(move |scene, light, on, brightness| {
        s(Cmd::SceneLight {
            scene: scene.into(),
            light: light.into(),
            on,
            brightness: f64::from(brightness),
        })
    });
    let s = send.clone();
    g.on_scene_speed(move |scene, v| s(Cmd::SceneSpeed(scene.into(), f64::from(v))));
    let s = send.clone();
    g.on_scene_brightness(move |scene, v| s(Cmd::SceneBrightness(scene.into(), f64::from(v))));
    let s = send.clone();
    g.on_palette_from_lights(move |scene| s(Cmd::PaletteFromLights(scene.into())));
    let s = send.clone();
    g.on_palette_remove(move |scene, i| {
        s(Cmd::PaletteRemove(
            scene.into(),
            usize::try_from(i).unwrap_or(usize::MAX),
        ))
    });
    let s = send.clone();
    g.on_duplicate(move |scene, name| {
        s(Cmd::Duplicate {
            scene: scene.into(),
            name: name.into(),
        })
    });
    let s = send.clone();
    g.on_search_devices(move |typed| s(Cmd::SearchDevices(typed.into())));
    let s = send.clone();
    g.on_identify(move |device| s(Cmd::Identify(device.into())));
    let s = send.clone();
    g.on_device_room(move |device, room| {
        s(Cmd::DeviceRoom {
            device: device.into(),
            room: room.into(),
        })
    });
    g.on_settled(move |device| send(Cmd::Settled(device.into())));
    g.on_opened({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                LAST.with(|h| show_open(&ui, &h.borrow()));
            }
        }
    });
}

/// A brightness from a slider: dragging it lights the lamp too.
fn dim(v: f32) -> LightUpdate {
    let mut u = LightUpdate::brightness(f64::from(v));
    u.on = Some(hue::model::On { on: true });
    u
}

/// A colour for a light, brought within its gamut; it lights the lamp too.
fn tint(id: &str, rgb: Rgb) -> LightUpdate {
    let gamut = LAST.with(|h| h.borrow().light(id).map(|l| l.gamut));
    let (xy, _) = color::rgb_to_xy(rgb);
    let xy = gamut.map_or(xy, |g| color::clip_to_gamut(xy, &g));
    let mut u = LightUpdate::xy(xy.x, xy.y);
    u.on = Some(hue::model::On { on: true });
    u
}

fn remember(c: [u8; 3]) {
    RECENT_COLOURS.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|x| *x != c);
        r.insert(0, c);
        r.truncate(RECENT);
    });
}

fn show_recent(ui: &AppWindow) {
    let rows: Vec<slint::Color> = RECENT_COLOURS.with(|r| {
        r.borrow()
            .iter()
            .map(|[r, g, b]| slint::Color::from_rgb_u8(*r, *g, *b))
            .collect()
    });
    let g = ui.global::<crate::Home>();
    if let Some(m) = sync(g.get_recent(), rows) {
        g.set_recent(m);
    }
}

/// Shows what the link reports.
pub fn show(ui: &AppWindow, home: &Home, notice: Notice, about: &str) {
    let g = ui.global::<crate::Home>();
    show_lists(ui, home);
    g.set_notice(match notice {
        Notice::None => 0,
        Notice::Refused => 1,
        Notice::NoAnswer => 2,
        Notice::NotConnected => 3,
        Notice::BadSerial => 4,
    });
    g.set_notice_about(about.into());
    LAST.with(|h| *h.borrow_mut() = home.clone());
    show_open(ui, home);
}

/// The rooms, zones, scenes and devices.
fn show_lists(ui: &AppWindow, home: &Home) {
    let g = ui.global::<crate::Home>();
    let rooms: Vec<GroupItem> = home.rooms.iter().map(group_item).collect();
    if let Some(m) = sync(g.get_rooms(), rooms) {
        g.set_rooms(m);
    }
    let zones: Vec<GroupItem> = home.zones.iter().map(group_item).collect();
    if let Some(m) = sync(g.get_zones(), zones) {
        g.set_zones(m);
    }
    let scenes: Vec<SceneItem> = home.scenes.iter().map(scene_item).collect();
    if let Some(m) = sync(g.get_scenes(), scenes) {
        g.set_scenes(m);
    }
    let devices: Vec<DeviceItem> = home.devices.iter().map(device_item).collect();
    if let Some(m) = sync(g.get_devices(), devices) {
        g.set_devices(m);
    }
    g.set_searching(home.searching);
}

/// The room or zone open and the light whose panel is open; closed when gone.
fn show_open(ui: &AppWindow, home: &Home) {
    let g = ui.global::<crate::Home>();
    let open = g.get_open_group();
    let group = home.group(&open);
    if group.is_none() && !open.is_empty() {
        g.set_open_group(SharedString::new());
    }
    let lights: Vec<LightItem> = group
        .map(|grp| grp.lights.iter().map(light_item).collect())
        .unwrap_or_default();
    if let Some(m) = sync(g.get_lights(), lights) {
        g.set_lights(m);
    }
    if let Some(grp) = group {
        g.set_group(group_item(grp));
    }
    // The scenes of the room or zone open, favourites first.
    let mut scenes: Vec<SceneItem> = home
        .scenes
        .iter()
        .filter(|s| group.is_some_and(|grp| grp.id == s.group))
        .map(scene_item)
        .collect();
    scenes.sort_by_key(|s| !s.favourite);
    if let Some(m) = sync(g.get_group_scenes(), scenes) {
        g.set_group_scenes(m);
    }

    let open = g.get_open_scene();
    let scene = home.scene(&open).filter(|s| !s.smart);
    match scene {
        Some(s) => g.set_scene(scene_item(s)),
        None if !open.is_empty() => g.set_open_scene(SharedString::new()),
        None => {}
    }
    let lights: Vec<SceneLightItem> = scene
        .map(|s| {
            s.lights
                .iter()
                .map(|l| SceneLightItem {
                    light: l.light.as_str().into(),
                    name: l.name.as_str().into(),
                    on: l.on,
                    brightness: l.brightness as f32,
                    colour: colour(l.rgb),
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(m) = sync(g.get_scene_lights(), lights) {
        g.set_scene_lights(m);
    }

    let open = g.get_open_device();
    match home.device(&open) {
        Some(d) => g.set_device(device_item(d)),
        None if !open.is_empty() => g.set_open_device(SharedString::new()),
        None => {}
    }

    let open = g.get_open_light();
    match home.light(&open) {
        Some(l) => {
            g.set_light(light_item(l));
            if l.has_color {
                g.set_wheel(wheel(&l.gamut));
            }
            show_recent(ui);
        }
        None if !open.is_empty() => g.set_open_light(SharedString::new()),
        None => {}
    }
}

fn colour(c: Rgb) -> slint::Color {
    let [r, g, b] = c.to_u8();
    slint::Color::from_rgb_u8(r, g, b)
}

fn group_item(g: &GroupView) -> GroupItem {
    let lit: Vec<slint::Color> = g
        .lights
        .iter()
        .filter(|l| l.on && l.reachable)
        .map(|l| colour(l.rgb))
        .collect();
    let tints: Vec<Tint> = match lit.len() {
        0 => Vec::new(),
        1 => vec![Tint {
            from: lit[0],
            to: lit[0],
        }],
        _ => lit
            .windows(2)
            .map(|w| Tint {
                from: w[0],
                to: w[1],
            })
            .collect(),
    };
    GroupItem {
        id: g.id.as_str().into(),
        grouped: g.grouped.as_str().into(),
        name: g.name.as_str().into(),
        zone: g.zone,
        on: g.on,
        brightness: g.brightness as f32,
        dimmable: g.lights.iter().any(|l| l.dimmable),
        count: g.lights.len().min(i32::MAX as usize) as i32,
        unreachable: g
            .lights
            .iter()
            .filter(|l| !l.reachable)
            .count()
            .min(i32::MAX as usize) as i32,
        tints: ModelRc::new(VecModel::from(tints)),
        pending: g.pending,
    }
}

fn colours(c: &[Rgb]) -> ModelRc<slint::Color> {
    ModelRc::new(VecModel::from(
        c.iter().copied().map(colour).collect::<Vec<_>>(),
    ))
}

fn scene_item(s: &SceneView) -> SceneItem {
    SceneItem {
        id: s.id.as_str().into(),
        name: s.name.as_str().into(),
        group: s.group.as_str().into(),
        group_name: s.group_name.as_str().into(),
        smart: s.smart,
        active: s.active,
        dynamic_active: s.dynamic_active,
        colours: colours(&s.colours),
        palette: colours(&s.palette),
        speed: s.speed as f32,
        palette_brightness: s.palette_brightness as f32,
        favourite: favourite(&s.id),
        pending: s.pending,
    }
}

fn device_item(d: &DeviceView) -> DeviceItem {
    DeviceItem {
        id: d.id.as_str().into(),
        name: d.name.as_str().into(),
        kind: match d.kind {
            Kind::Lamp => 0,
            Kind::Switch => 1,
            Kind::Sensor => 2,
            Kind::Other => 3,
        },
        product: d.product.as_str().into(),
        model: d.model_id.as_str().into(),
        manufacturer: d.manufacturer.as_str().into(),
        firmware: d.firmware.as_str().into(),
        update: match d.update.as_str() {
            "no_update" => 1,
            "update_pending" | "ready_to_install" => 2,
            "installing" => 3,
            _ => 0,
        },
        battery: d.battery.map_or(-1, i32::from),
        reachable: d.reachable,
        room: d.room.as_str().into(),
        room_name: d.room_name.as_str().into(),
        new: d.new,
        pending: d.pending,
    }
}

fn light_item(l: &LightView) -> LightItem {
    let (kmin, kmax) = l.kelvin_range.unwrap_or((2000, 6500));
    let (wx, wy) = match l.xy {
        Some(xy) => color::rgb_to_wheel(color::xy_to_rgb(xy)),
        None => (0.5, 0.5),
    };
    // "No effect" first, when there are effects to choose from.
    let effects: Vec<SharedString> = if l.effects.is_empty() {
        Vec::new()
    } else {
        std::iter::once(SharedString::new())
            .chain(l.effects.iter().map(|e| e.as_str().into()))
            .collect()
    };
    LightItem {
        id: l.id.as_str().into(),
        name: l.name.as_str().into(),
        on: l.on,
        reachable: l.reachable,
        dimmable: l.dimmable,
        brightness: l.brightness as f32,
        colour: colour(l.rgb),
        has_colour: l.has_color,
        has_white: l.kelvin_range.is_some(),
        white: l.kelvin.is_some(),
        kelvin: l.kelvin.unwrap_or((kmin + kmax) / 2).min(i32::MAX as u32) as i32,
        kelvin_min: kmin.min(i32::MAX as u32) as i32,
        kelvin_max: kmax.min(i32::MAX as u32) as i32,
        wheel_x: wx as f32,
        wheel_y: wy as f32,
        effects: ModelRc::new(VecModel::from(effects)),
        effect: l.effect.as_str().into(),
        pending: l.pending,
    }
}

/// The colour wheel for a gamut, drawn once.
fn wheel(g: &Gamut) -> Image {
    let key = [g.red.x, g.red.y, g.green.x, g.green.y, g.blue.x, g.blue.y].map(f64::to_bits);
    WHEELS.with(|w| {
        if let Some((_, img)) = w.borrow().iter().find(|(k, _)| *k == key) {
            return img.clone();
        }
        let px = color::wheel_pixels(WHEEL_PIXELS, g);
        let buf =
            SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, WHEEL_PIXELS, WHEEL_PIXELS);
        let img = Image::from_rgba8(buf);
        w.borrow_mut().push((key, img.clone()));
        img
    })
}

/// Puts `rows` in the model shown, in place when it is one of ours: rows of the same
/// length are changed one by one, so the elements showing them stay. Returns a new
/// model to set when the one shown is not ours yet.
fn sync<T: Clone + PartialEq + 'static>(shown: ModelRc<T>, rows: Vec<T>) -> Option<ModelRc<T>> {
    let Some(model) = shown.as_any().downcast_ref::<VecModel<T>>() else {
        return Some(ModelRc::new(VecModel::from(rows)));
    };
    if model.row_count() == rows.len() {
        for (i, row) in rows.into_iter().enumerate() {
            if model.row_data(i).as_ref() != Some(&row) {
                model.set_row_data(i, row);
            }
        }
    } else {
        model.set_vec(rows);
    }
    None
}
