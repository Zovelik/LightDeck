//! Colours as people see them (sRGB) and as the bridge speaks them (CIE 1931 xy, and
//! whites in mirek), following the conversions of Philips' developer guide.
//!
//! A light reproduces only the colours inside its gamut, a triangle of the xy plane
//! (A, B or C, as the bridge reports). Colours outside it are brought to the nearest
//! point the light can show, so what is drawn is what the lamp gives.

use crate::model::{Gamut, Xy};

/// A colour of the screen, each channel 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Rgb {
    pub const fn new(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b }
    }

    /// From 8-bit channels.
    pub fn from_u8(r: u8, g: u8, b: u8) -> Self {
        Self::new(
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
        )
    }

    /// As 8-bit channels, rounded.
    pub fn to_u8(self) -> [u8; 3] {
        let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.r), c(self.g), c(self.b)]
    }

    /// The same colour scaled by `k` (0 black, 1 unchanged).
    pub fn scaled(self, k: f64) -> Self {
        Self::new(self.r * k, self.g * k, self.b * k)
    }

    /// Hue (0 to 360 degrees), saturation and value (0 to 1).
    pub fn to_hsv(self) -> (f64, f64, f64) {
        let max = self.r.max(self.g).max(self.b);
        let min = self.r.min(self.g).min(self.b);
        let d = max - min;
        let h = if d <= f64::EPSILON {
            0.0
        } else if max == self.r {
            60.0 * ((self.g - self.b) / d).rem_euclid(6.0)
        } else if max == self.g {
            60.0 * ((self.b - self.r) / d + 2.0)
        } else {
            60.0 * ((self.r - self.g) / d + 4.0)
        };
        let s = if max <= f64::EPSILON { 0.0 } else { d / max };
        (h, s, max)
    }

    /// From hue (degrees), saturation and value (0 to 1).
    pub fn from_hsv(h: f64, s: f64, v: f64) -> Self {
        let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let h = h.rem_euclid(360.0) / 60.0;
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Self::new(r + m, g + m, b + m)
    }
}

/// The white of the screen (D65), where black and greys land.
pub const WHITE_POINT: Xy = Xy {
    x: 0.3127,
    y: 0.3290,
};

/// The gamuts the bridge names, for lights that give only their letter.
pub const GAMUT_A: Gamut = Gamut {
    red: Xy { x: 0.704, y: 0.296 },
    green: Xy {
        x: 0.2151,
        y: 0.7106,
    },
    blue: Xy { x: 0.138, y: 0.08 },
};
pub const GAMUT_B: Gamut = Gamut {
    red: Xy { x: 0.675, y: 0.322 },
    green: Xy { x: 0.409, y: 0.518 },
    blue: Xy { x: 0.167, y: 0.04 },
};
pub const GAMUT_C: Gamut = Gamut {
    red: Xy {
        x: 0.6915,
        y: 0.3083,
    },
    green: Xy { x: 0.17, y: 0.7 },
    blue: Xy {
        x: 0.1532,
        y: 0.0475,
    },
};

/// The gamut of a light: the triangle it reports, else the one its letter names, else
/// C (the most common today).
pub fn gamut_of(kind: &str, given: Option<Gamut>) -> Gamut {
    if let Some(g) = given {
        return g;
    }
    match kind {
        "A" => GAMUT_A,
        "B" => GAMUT_B,
        _ => GAMUT_C,
    }
}

fn to_linear(v: f64) -> f64 {
    if v > 0.04045 {
        ((v + 0.055) / 1.055).powf(2.4)
    } else {
        v / 12.92
    }
}

fn from_linear(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// A screen colour to xy, with its relative luminance (0 to 1). Black gives the white
/// point and 0.
pub fn rgb_to_xy(c: Rgb) -> (Xy, f64) {
    let (r, g, b) = (
        to_linear(c.r.clamp(0.0, 1.0)),
        to_linear(c.g.clamp(0.0, 1.0)),
        to_linear(c.b.clamp(0.0, 1.0)),
    );
    // Wide RGB D65, as the guide gives it.
    let x = r * 0.664_511 + g * 0.154_324 + b * 0.162_028;
    let y = r * 0.283_881 + g * 0.668_433 + b * 0.047_685;
    let z = r * 0.000_088 + g * 0.072_310 + b * 0.986_039;
    let sum = x + y + z;
    if sum <= f64::EPSILON {
        return (WHITE_POINT, 0.0);
    }
    (
        Xy {
            x: x / sum,
            y: y / sum,
        },
        y.min(1.0),
    )
}

/// An xy point to the brightest screen colour of that hue.
pub fn xy_to_rgb(p: Xy) -> Rgb {
    if p.y <= f64::EPSILON {
        return Rgb::new(0.0, 0.0, 0.0);
    }
    let big_y = 1.0;
    let big_x = big_y / p.y * p.x;
    let big_z = big_y / p.y * (1.0 - p.x - p.y);
    let r = big_x * 1.656_492 - big_y * 0.354_851 - big_z * 0.255_038;
    let g = -big_x * 0.707_196 + big_y * 1.655_397 + big_z * 0.036_152;
    let b = big_x * 0.051_713 - big_y * 0.121_364 + big_z * 1.011_530;
    let (r, g, b) = (r.max(0.0), g.max(0.0), b.max(0.0));
    let max = r.max(g).max(b);
    if max <= f64::EPSILON {
        return Rgb::new(0.0, 0.0, 0.0);
    }
    Rgb::new(
        from_linear(r / max),
        from_linear(g / max),
        from_linear(b / max),
    )
}

fn cross(o: Xy, a: Xy, b: Xy) -> f64 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// Whether the light can show `p`.
pub fn in_gamut(p: Xy, g: &Gamut) -> bool {
    let d1 = cross(g.red, g.green, p);
    let d2 = cross(g.green, g.blue, p);
    let d3 = cross(g.blue, g.red, p);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

fn closest_on_segment(p: Xy, a: Xy, b: Xy) -> Xy {
    let (abx, aby) = (b.x - a.x, b.y - a.y);
    let len = abx * abx + aby * aby;
    let t = if len <= f64::EPSILON {
        0.0
    } else {
        (((p.x - a.x) * abx + (p.y - a.y) * aby) / len).clamp(0.0, 1.0)
    };
    Xy {
        x: a.x + abx * t,
        y: a.y + aby * t,
    }
}

/// `p` if the light can show it, else the nearest point it can.
pub fn clip_to_gamut(p: Xy, g: &Gamut) -> Xy {
    if in_gamut(p, g) {
        return p;
    }
    let dist = |q: Xy| (q.x - p.x).powi(2) + (q.y - p.y).powi(2);
    [
        closest_on_segment(p, g.red, g.green),
        closest_on_segment(p, g.green, g.blue),
        closest_on_segment(p, g.blue, g.red),
    ]
    .into_iter()
    .min_by(|a, b| dist(*a).total_cmp(&dist(*b)))
    .unwrap_or(p)
}

/// The screen colour closest to what a white of this temperature looks like (Tanner
/// Helland's fit of the black body, 1000 K to 40000 K).
pub fn kelvin_to_rgb(kelvin: u32) -> Rgb {
    let t = f64::from(kelvin.clamp(1000, 40000)) / 100.0;
    let r = if t <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
    };
    let g = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    Rgb::new(
        (r / 255.0).clamp(0.0, 1.0),
        (g / 255.0).clamp(0.0, 1.0),
        (b / 255.0).clamp(0.0, 1.0),
    )
}

/// A point of a colour wheel (hue around, saturation outwards; value 1) and back.
/// `nx`, `ny` go from 0 to 1 across the wheel's square, y downwards; the hue is 0 (red)
/// on the right and turns anticlockwise.
pub fn wheel_to_rgb(nx: f64, ny: f64) -> Rgb {
    let (dx, dy) = (nx - 0.5, 0.5 - ny);
    let s = (2.0 * (dx * dx + dy * dy).sqrt()).min(1.0);
    let h = dy.atan2(dx).to_degrees();
    Rgb::from_hsv(h, s, 1.0)
}

/// Where a colour sits on the wheel (its value ignored).
pub fn rgb_to_wheel(c: Rgb) -> (f64, f64) {
    let (h, s, _) = c.to_hsv();
    let a = h.to_radians();
    (0.5 + 0.5 * s * a.cos(), 0.5 - 0.5 * s * a.sin())
}

/// A colour wheel `size` pixels wide, as RGBA, showing what a light of gamut `g` gives
/// at each point: the colours it cannot reach are drawn as the nearest it can, a little
/// darker, so its reach shows.
pub fn wheel_pixels(size: u32, g: &Gamut) -> Vec<u8> {
    let n = size.max(1) as usize;
    let mut out = vec![0u8; n * n * 4];
    let r = n as f64 / 2.0;
    for py in 0..n {
        for px in 0..n {
            let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
            let d = ((cx - r).powi(2) + (cy - r).powi(2)).sqrt();
            // Soft edge over one pixel.
            let alpha = (r - d + 0.5).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let c = wheel_to_rgb(cx / n as f64, cy / n as f64);
            let (xy, _) = rgb_to_xy(c);
            let shown = if in_gamut(xy, g) {
                c
            } else {
                xy_to_rgb(clip_to_gamut(xy, g)).scaled(0.8)
            };
            let [rr, gg, bb] = shown.to_u8();
            let i = (py * n + px) * 4;
            out[i] = rr;
            out[i + 1] = gg;
            out[i + 2] = bb;
            out[i + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn primaries_and_white() {
        let (red, l) = rgb_to_xy(Rgb::new(1.0, 0.0, 0.0));
        assert!(
            near(red.x, 0.7006, 0.002) && near(red.y, 0.2993, 0.002),
            "{red:?}"
        );
        assert!(near(l, 0.2839, 0.001));
        let (white, l) = rgb_to_xy(Rgb::new(1.0, 1.0, 1.0));
        assert!(
            near(white.x, 0.3227, 0.002) && near(white.y, 0.329, 0.002),
            "{white:?}"
        );
        assert!(near(l, 1.0, 0.001));
        assert_eq!(rgb_to_xy(Rgb::default()), (WHITE_POINT, 0.0));
    }

    #[test]
    fn xy_and_back_keeps_the_hue() {
        for c in [
            Rgb::new(1.0, 0.0, 0.0),
            Rgb::new(0.0, 1.0, 0.0),
            Rgb::new(0.0, 0.0, 1.0),
            Rgb::new(1.0, 0.5, 0.0),
            Rgb::new(0.2, 0.6, 1.0),
        ] {
            let back = xy_to_rgb(rgb_to_xy(c).0);
            let (h1, s1, _) = c.to_hsv();
            let (h2, s2, v2) = back.to_hsv();
            assert!(near(h1, h2, 1.0), "{c:?} came back as {back:?}");
            assert!(near(s1, s2, 0.02), "{c:?} came back as {back:?}");
            assert!(near(v2, 1.0, 1e-9), "brightest");
        }
    }

    #[test]
    fn points_outside_the_gamut_come_to_its_edge() {
        // Pure screen green is outside gamut B (a narrow green corner).
        let (green, _) = rgb_to_xy(Rgb::new(0.0, 1.0, 0.0));
        assert!(!in_gamut(green, &GAMUT_B));
        let c = clip_to_gamut(green, &GAMUT_B);
        assert!(
            in_gamut(
                Xy {
                    x: c.x,
                    y: c.y - 1e-9
                },
                &GAMUT_B
            ) || in_gamut(c, &GAMUT_B)
        );
        // Nearest: no corner of the triangle is closer than the clipped point.
        let d = |q: Xy| (q.x - green.x).hypot(q.y - green.y);
        for corner in [GAMUT_B.red, GAMUT_B.green, GAMUT_B.blue] {
            assert!(d(c) <= d(corner) + 1e-12);
        }
        // Inside stays as it is.
        assert_eq!(clip_to_gamut(WHITE_POINT, &GAMUT_C), WHITE_POINT);
        // Far outside lands on a corner.
        let far = clip_to_gamut(Xy { x: 0.9, y: 0.1 }, &GAMUT_C);
        assert!(near(far.x, GAMUT_C.red.x, 0.05));
    }

    #[test]
    fn gamuts_by_letter() {
        assert_eq!(gamut_of("A", None), GAMUT_A);
        assert_eq!(gamut_of("B", None), GAMUT_B);
        assert_eq!(gamut_of("other", None), GAMUT_C);
        assert_eq!(
            gamut_of("A", Some(GAMUT_B)),
            GAMUT_B,
            "the reported one wins"
        );
    }

    #[test]
    fn hsv_round_trip() {
        for (h, s, v) in [(0.0, 1.0, 1.0), (120.0, 0.5, 0.8), (300.0, 0.25, 0.4)] {
            let (h2, s2, v2) = Rgb::from_hsv(h, s, v).to_hsv();
            assert!(near(h, h2, 1e-9) && near(s, s2, 1e-9) && near(v, v2, 1e-9));
        }
        assert_eq!(Rgb::from_hsv(0.0, 0.0, 1.0).to_u8(), [255, 255, 255]);
    }

    #[test]
    fn the_wheel_and_back() {
        assert_eq!(wheel_to_rgb(0.5, 0.5).to_u8(), [255, 255, 255]);
        assert_eq!(
            wheel_to_rgb(1.0, 0.5).to_u8(),
            [255, 0, 0],
            "red on the right"
        );
        let (x, y) = rgb_to_wheel(Rgb::new(0.0, 0.0, 1.0));
        let back = wheel_to_rgb(x, y).to_u8();
        assert_eq!(back, [0, 0, 255]);
        // Beyond the rim: full saturation.
        assert_eq!(wheel_to_rgb(1.5, 0.5).to_u8(), [255, 0, 0]);
    }

    #[test]
    fn whites() {
        let warm = kelvin_to_rgb(2200);
        let cool = kelvin_to_rgb(6500);
        assert!(warm.b < cool.b && warm.r >= cool.r);
        assert_eq!(kelvin_to_rgb(6600).to_u8()[0], 255);
    }

    #[test]
    fn the_wheel_image_is_round_and_clipped() {
        let px = wheel_pixels(64, &GAMUT_B);
        assert_eq!(px.len(), 64 * 64 * 4);
        assert_eq!(px[3], 0, "corner transparent");
        let centre = (32 * 64 + 32) * 4;
        assert_eq!(px[centre + 3], 255);
        assert!(px[centre] > 240 && px[centre + 1] > 240 && px[centre + 2] > 240);
    }
}
