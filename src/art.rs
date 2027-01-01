//! Procedurally painted cover art, so that every game has a poster of its own.

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};

use crate::covers::{self, Source};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// 2:3 poster, like Steam's, darkened at the bottom for the title.
    Card,
    /// Wide banner, darkened on the left for text.
    Hero,
}

impl Shape {
    pub fn size(self) -> [usize; 2] {
        match self {
            Self::Card => [360, 540],
            Self::Hero => [1440, 420],
        }
    }
}

/// A texture ready to draw.
#[derive(Clone)]
pub struct Cover {
    pub texture: TextureHandle,
    /// The picture carries the game's logo, so no title is needed on top.
    pub has_title: bool,
}

pub struct Art {
    /// Where downloaded and user pictures live; `None` in demo mode.
    pub root: Option<PathBuf>,
    cache: HashMap<(u64, Shape), Cover>,
}

impl Art {
    pub fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            cache: HashMap::new(),
        }
    }

    /// The game's picture, or generated art when it has none that loads.
    pub fn cover(&mut self, ctx: &Context, id: u64, name: &str, shape: Shape) -> Cover {
        let root = self.root.as_deref();
        self.cache
            .entry((id, shape))
            .or_insert_with(|| {
                let stored = root
                    .and_then(|root| covers::find(root, id, shape))
                    .and_then(|(path, source)| {
                        let image = covers::load(&path, source, shape).ok()?;
                        Some((image, source == Source::Steam && shape == Shape::Card))
                    });
                let (image, has_title) = stored.unwrap_or_else(|| (paint(name, shape), false));
                Cover {
                    texture: ctx.load_texture(name, image, TextureOptions::LINEAR),
                    has_title,
                }
            })
            .clone()
    }

    /// Drops a game's textures so that they are loaded again.
    pub fn forget(&mut self, id: u64) {
        self.cache.retain(|key, _| key.0 != id);
    }
}

type Rgb = [f32; 3];

struct Palette {
    top: u32,
    bottom: u32,
    glow: u32,
    ground: u32,
}

const PALETTES: [Palette; 8] = [
    Palette {
        top: 0x1B1148,
        bottom: 0xC2508F,
        glow: 0xFFD27A,
        ground: 0x120A2E,
    },
    Palette {
        top: 0x062B3F,
        bottom: 0x1FA596,
        glow: 0xE8FFD1,
        ground: 0x04141F,
    },
    Palette {
        top: 0x2B0B1E,
        bottom: 0xE8603C,
        glow: 0xFFE3A3,
        ground: 0x1A0710,
    },
    Palette {
        top: 0x070B24,
        bottom: 0x3759C9,
        glow: 0x9FE8FF,
        ground: 0x050716,
    },
    Palette {
        top: 0x16062B,
        bottom: 0x7B3FE4,
        glow: 0xFF8AD8,
        ground: 0x0C0318,
    },
    Palette {
        top: 0x0C2018,
        bottom: 0x6E9E4F,
        glow: 0xFFF0B0,
        ground: 0x07130E,
    },
    Palette {
        top: 0x14213A,
        bottom: 0x8FA9C4,
        glow: 0xFFFFFF,
        ground: 0x0B1220,
    },
    Palette {
        top: 0x2A1206,
        bottom: 0xD99A2B,
        glow: 0xFFF3C4,
        ground: 0x170A03,
    },
];

fn rgb(c: u32) -> Rgb {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8].map(|v| f32::from(v) / 255.0)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// FNV-1a: stable across runs and platforms.
fn hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf29ce484222325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

/// How much to darken a picture at `(u, v)` so that text on it stays readable.
pub fn shade(shape: Shape, u: f32, v: f32) -> f32 {
    match shape {
        Shape::Card => smooth(0.55, 1.0, v) * 0.85,
        Shape::Hero => (1.0 - smooth(0.0, 0.68, u)) * 0.78 + smooth(0.6, 1.0, v) * 0.3,
    }
}

/// Pseudo-random value in `0..1` for an integer cell.
fn random(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
    ((h ^ (h >> 15)) & 0xffff) as f32 / 65535.0
}

/// Smooth one-dimensional noise with a few octaves, in `0..1`.
fn ridge(x: f32, seed: u32) -> f32 {
    let (mut sum, mut amplitude, mut frequency) = (0.0, 0.5, 1.0);
    for octave in 0..4 {
        let p = x * frequency;
        let (i, f) = (p.floor() as i32, p - p.floor());
        let (a, b) = (random(i, octave, seed), random(i + 1, octave, seed));
        sum += amplitude * (a + (b - a) * smooth(0.0, 1.0, f));
        amplitude *= 0.5;
        frequency *= 2.1;
    }
    sum / 0.9375
}

struct Scene {
    palette: &'static Palette,
    seed: u32,
    /// Horizontal position of the subject, in units of the image height.
    focus: f32,
    /// Size of one pixel in the same units, for antialiasing.
    px: f32,
}

impl Scene {
    fn sky(&self, y: f32) -> Rgb {
        mix(rgb(self.palette.top), rgb(self.palette.bottom), y * 1.25)
    }

    fn stars(&self, x: f32, y: f32, color: Rgb) -> Rgb {
        let (cx, cy) = ((x * 60.0).floor() as i32, (y * 60.0).floor() as i32);
        if random(cx, cy, self.seed ^ 7) < 0.965 {
            return color;
        }
        let d = (x * 60.0 - cx as f32 - 0.5).hypot(y * 60.0 - cy as f32 - 0.5);
        let light = (1.0 - smooth(0.05, 0.3, d)) * random(cx, cy, self.seed ^ 9);
        mix(color, [1.0; 3], light)
    }

    fn mountains(&self, x: f32, y: f32) -> Rgb {
        let glow = rgb(self.palette.glow);
        let mut color = self.sky(y);
        color = self.stars(x, y * 1.8, color);
        let d = (x - self.focus).hypot(y - 0.34);
        color = mix(color, glow, (1.0 - d / 0.5).max(0.0).powi(2) * 0.6);
        color = mix(color, glow, 1.0 - smooth(0.13 - self.px, 0.13 + self.px, d));
        for layer in 0..4 {
            let depth = layer as f32 / 3.0;
            let height = 0.50 + depth * 0.33
                - (ridge(x * (3.2 - depth) + layer as f32 * 17.0, self.seed) - 0.5) * 0.42;
            let mut land = mix(
                rgb(self.palette.bottom),
                rgb(self.palette.ground),
                0.35 + depth,
            );
            // Mist gathers at the foot of each ridge.
            land = mix(
                land,
                rgb(self.palette.bottom),
                (y - height) * 1.4 * (1.0 - depth),
            );
            color = mix(color, land, smooth(height - self.px, height + self.px, y));
        }
        color
    }

    fn synthwave(&self, x: f32, y: f32) -> Rgb {
        const HORIZON: f32 = 0.60;
        let glow = rgb(self.palette.glow);
        if y < HORIZON {
            let mut color = self.stars(x, y, self.sky(y * 1.2));
            let d = (x - self.focus).hypot(y - 0.42);
            color = mix(color, glow, (1.0 - d / 0.55).max(0.0).powi(2) * 0.55);
            // A sun cut by stripes that widen towards the horizon.
            let stripe = (y - 0.42) * 38.0;
            let cut = y > 0.43 && stripe.fract() < (y - 0.42) * 3.6;
            if !cut {
                let face = mix(glow, rgb(self.palette.bottom), (y - 0.22) * 2.2);
                color = mix(color, face, 1.0 - smooth(0.2 - self.px, 0.2 + self.px, d));
            }
            let city = HORIZON - ridge(x * 9.0, self.seed) * 0.12;
            return mix(
                color,
                rgb(self.palette.ground),
                smooth(city - self.px, city, y),
            );
        }
        let depth = 0.08 / (y - HORIZON + 0.012);
        let across = (x - self.focus) * depth * 5.0;
        let line = |v: f32, width: f32| 1.0 - smooth(0.0, width, (v - v.round()).abs());
        let grid = line(across, 0.03 + depth * 0.01).max(line(depth * 4.0, 0.04 + depth * 0.02));
        let floor = mix(rgb(self.palette.ground), rgb(self.palette.top), y - HORIZON);
        let lit = mix(floor, glow, grid * smooth(HORIZON, HORIZON + 0.12, y));
        mix(lit, glow, (1.0 - (y - HORIZON) * 16.0).max(0.0) * 0.7)
    }

    fn planet(&self, x: f32, y: f32) -> Rgb {
        let glow = rgb(self.palette.glow);
        let mut color = mix(rgb(self.palette.ground), rgb(self.palette.top), y);
        let haze = ridge(x * 2.5 + y * 2.0, self.seed) * ridge(y * 3.0 - x, self.seed ^ 3);
        color = mix(color, rgb(self.palette.bottom), haze * 0.9);
        color = self.stars(x, y, color);

        let (dx, dy) = (x - self.focus, y - 0.40);
        let radius = 0.25;
        let d = dx.hypot(dy);
        color = mix(
            color,
            glow,
            (1.0 - (d - radius) / 0.16).clamp(0.0, 1.0).powi(3) * 0.5,
        );
        // The ring is a tilted ellipse; its far half hides behind the planet.
        let (rx, ry) = (dx * 0.94 + dy * 0.34, -dx * 0.34 + dy * 0.94);
        let r = rx.hypot(ry * 3.6);
        let ring = smooth(0.34, 0.36, r)
            * (1.0 - smooth(0.45, 0.47, r))
            * (0.55 + 0.45 * (r * 140.0).sin().abs());
        if ry < 0.0 {
            color = mix(color, glow, ring * 0.75);
        }
        let disk = 1.0 - smooth(radius - self.px, radius + self.px, d);
        if disk > 0.0 {
            let z = (1.0 - (d / radius).powi(2)).max(0.0).sqrt();
            let light = (-dx / radius * 0.6 - dy / radius * 0.6 + z * 0.5).clamp(0.0, 1.0);
            let bands = ridge(ry * 22.0 + ridge(rx * 5.0, self.seed) * 2.0, self.seed ^ 5);
            let surface = mix(rgb(self.palette.bottom), glow, bands);
            color = mix(color, mix(rgb(self.palette.ground), surface, light), disk);
        }
        if ry >= 0.0 {
            color = mix(color, glow, ring * 0.75);
        }
        color
    }

    fn waves(&self, x: f32, y: f32) -> Rgb {
        let glow = rgb(self.palette.glow);
        let mut color = self.sky(y);
        let d = (x - self.focus).hypot(y - 0.28);
        color = mix(color, glow, (1.0 - d / 0.6).max(0.0).powi(2) * 0.7);
        for ring in [0.12, 0.19, 0.27] {
            let edge = 1.0 - smooth(0.0, self.px * 2.0, (d - ring).abs());
            color = mix(color, glow, edge * 0.5);
        }
        for layer in 0..6 {
            let t = layer as f32 / 5.0;
            let phase = random(layer, 0, self.seed) * 6.3;
            let height = 0.46
                + t * 0.44
                + (x * (5.0 - t * 2.0) + phase).sin() * 0.045
                + (x * 11.0 + phase * 2.0).sin() * 0.012;
            let water = mix(rgb(self.palette.bottom), rgb(self.palette.ground), t * 1.1);
            color = mix(color, water, smooth(height - self.px, height + self.px, y));
            let crest = 1.0 - smooth(0.0, 0.012, (y - height - 0.006).abs());
            color = mix(color, glow, crest * (0.45 - t * 0.3));
        }
        color
    }
}

fn paint(name: &str, shape: Shape) -> ColorImage {
    let [width, height] = shape.size();
    let h = hash(name);
    let scene = Scene {
        palette: &PALETTES[(h % PALETTES.len() as u64) as usize],
        seed: (h >> 32) as u32,
        focus: width as f32 / height as f32 * if shape == Shape::Hero { 0.74 } else { 0.5 },
        px: 1.0 / height as f32,
    };
    let style = (h >> 16) % 4;

    let mut pixels = Vec::with_capacity(width * height);
    for row in 0..height {
        for column in 0..width {
            let (x, y) = (column as f32 / height as f32, row as f32 / height as f32);
            let mut color = match style {
                0 => scene.mountains(x, y),
                1 => scene.synthwave(x, y),
                2 => scene.planet(x, y),
                _ => scene.waves(x, y),
            };
            let (u, v) = (column as f32 / width as f32, y);
            let shade = shade(shape, u, v);
            // Film grain hides banding in the gradients.
            let grain = (random(column as i32, row as i32, 1) - 0.5) * 0.035;
            color = mix(color, [0.02, 0.02, 0.05], shade).map(|c| (c + grain).clamp(0.0, 1.0));
            let [r, g, b] = color.map(|c| (c * 255.0).round() as u8);
            pixels.push(Color32::from_rgb(r, g, b));
        }
    }
    ColorImage::new([width, height], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_is_stable_and_distinct() {
        let a = paint("Alpha", Shape::Card);
        assert_eq!(a.pixels().len(), 360 * 540);
        assert_eq!(a.pixels(), paint("Alpha", Shape::Card).pixels());
        assert_ne!(a.pixels(), paint("Beta", Shape::Card).pixels());
    }
}
