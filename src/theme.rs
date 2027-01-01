//! Colors, fonts and icons.

use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh,
    Painter, Pos2, Rect, Shadow, Shape, Stroke, StrokeKind, TextureHandle, epaint::RectShape, pos2,
    vec2,
};

pub const BG: Color32 = Color32::from_rgb(11, 12, 19);
pub const SIDEBAR: Color32 = Color32::from_rgb(15, 17, 26);
pub const SURFACE: Color32 = Color32::from_rgb(24, 27, 40);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(35, 39, 57);
pub const LINE: Color32 = Color32::from_rgb(35, 38, 55);
pub const TEXT: Color32 = Color32::from_rgb(237, 238, 247);
pub const MUTED: Color32 = Color32::from_rgb(138, 143, 170);
pub const DANGER: Color32 = Color32::from_rgb(255, 92, 122);

/// A color the user can choose for buttons, highlights and charts.
pub struct Accent {
    /// The stored name.
    pub name: &'static str,
    pub label: &'static str,
    pub color: Color32,
    /// A lighter shade, for hovering and for text.
    pub light: Color32,
}

const fn accent_of(name: &'static str, label: &'static str, color: u32, light: u32) -> Accent {
    const fn rgb(hex: u32) -> Color32 {
        Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }
    Accent {
        name,
        label,
        color: rgb(color),
        light: rgb(light),
    }
}

pub const ACCENTS: [Accent; 6] = [
    accent_of("violet", "Violet", 0x7A5AF8, 0x9277FF),
    accent_of("blue", "Blue", 0x2F6FED, 0x5C92FF),
    accent_of("teal", "Teal", 0x0C8577, 0x22AD9C),
    accent_of("green", "Green", 0x2C8540, 0x49AD60),
    accent_of("orange", "Orange", 0xC4500A, 0xEE7630),
    accent_of("pink", "Pink", 0xCF3273, 0xF05C98),
];

/// Index of the accent in use.
static CHOSEN: AtomicUsize = AtomicUsize::new(0);

pub fn accent() -> Color32 {
    ACCENTS[CHOSEN.load(Ordering::Relaxed)].color
}

pub fn accent_hover() -> Color32 {
    ACCENTS[CHOSEN.load(Ordering::Relaxed)].light
}

/// Switches to the accent called `name`, or the first one if unknown.
pub fn set_accent(ctx: &egui::Context, name: &str) {
    let found = ACCENTS.iter().position(|a| a.name == name);
    CHOSEN.store(found.unwrap_or(0), Ordering::Relaxed);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.selection.bg_fill = accent().gamma_multiply(0.55);
        v.selection.stroke = Stroke::new(1.0, accent_hover());
        v.widgets.active.bg_stroke = Stroke::new(1.0, accent());
        v.widgets.open.bg_stroke = Stroke::new(1.0, accent());
    });
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn apply(ctx: &egui::Context) {
    // Inter, SIL Open Font License: see assets/fonts/LICENSE.txt.
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let faces: [(&str, &[u8], FontFamily); 3] = [
        (
            "inter",
            include_bytes!("../assets/fonts/Inter-Regular.otf"),
            FontFamily::Proportional,
        ),
        (
            "inter-semibold",
            include_bytes!("../assets/fonts/Inter-SemiBold.otf"),
            FontFamily::Name("semibold".into()),
        ),
        (
            "inter-display",
            include_bytes!("../assets/fonts/InterDisplay-ExtraBold.otf"),
            FontFamily::Name("display".into()),
        ),
    ];
    for (name, bytes, family) in faces {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        let chain = fonts.families.entry(family).or_insert(fallback.clone());
        chain.insert(0, name.into());
    }
    fonts.font_data.insert(
        "lucide".into(),
        FontData::from_static(include_bytes!("../assets/icons/lucide.ttf")).into(),
    );
    fonts
        .families
        .insert(FontFamily::Name("icons".into()), vec!["lucide".into()]);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(10.0, 10.0);
        style.spacing.button_padding = vec2(14.0, 9.0);
        style.spacing.interact_size.y = 36.0;
        style.interaction.selectable_labels = false;
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = SIDEBAR;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = SURFACE;
        v.override_text_color = Some(TEXT);
        v.menu_corner_radius = CornerRadius::same(12);
        for (widget, fill, line) in [
            (&mut v.widgets.inactive, SURFACE, LINE),
            (&mut v.widgets.hovered, SURFACE_HOVER, SURFACE_HOVER),
            (&mut v.widgets.active, SURFACE_HOVER, LINE),
            (&mut v.widgets.open, SURFACE_HOVER, LINE),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, line);
            widget.corner_radius = CornerRadius::same(10);
        }
    });
}

/// Draws `texture` over `rect` with rounded corners, cropping rather than stretching.
/// `anchor_x` says which part to keep when cropping sideways (0 left, 1 right).
pub fn image(painter: &Painter, rect: Rect, texture: &TextureHandle, radius: u8, anchor_x: f32) {
    let size = texture.resolution_vec2();
    let (have, want) = (size.x / size.y, rect.width() / rect.height());
    let uv = if have > want {
        let width = want / have;
        Rect::from_min_size(pos2((1.0 - width) * anchor_x, 0.0), vec2(width, 1.0))
    } else {
        let height = have / want;
        Rect::from_min_size(pos2(0.0, (1.0 - height) * 0.5), vec2(1.0, height))
    };
    painter.add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), uv));
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(22)),
        StrokeKind::Inside,
    );
}

pub fn shadow(painter: &Painter, rect: Rect, radius: u8, color: Color32, blur: u8) {
    let shadow = Shadow {
        offset: [0, (blur / 3) as i8],
        blur,
        spread: 0,
        color,
    };
    painter.add(shadow.as_shape(rect, radius));
}

/// A soft round light fading to nothing at its edge.
pub fn glow(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    const STEPS: u32 = 48;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for i in 0..STEPS {
        let angle = i as f32 / STEPS as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(
            center + vec2(angle.cos(), angle.sin()) * radius,
            Color32::TRANSPARENT,
        );
    }
    for i in 0..STEPS {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % STEPS);
    }
    painter.add(mesh);
}

pub fn glyph(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Draws an icon from the icon font centered on `center`.
pub fn icon(painter: &Painter, symbol: char, center: Pos2, size: f32, color: Color32) {
    painter.text(
        center,
        Align2::CENTER_CENTER,
        symbol,
        glyph(size * 1.15),
        color,
    );
}

/// A solid play triangle, which the outline icon font lacks.
pub fn play_shape(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size / 16.0;
    let at = |x: f32, y: f32| center + vec2(x, y) * s;
    painter.add(Shape::convex_polygon(
        vec![at(-4.5, -7.0), at(7.0, 0.0), at(-4.5, 7.0)],
        color,
        Stroke::NONE,
    ));
}

/// A heart, outlined or solid: the favorite toggle needs both.
pub fn heart(painter: &Painter, center: Pos2, size: f32, filled: bool, color: Color32) {
    let s = size / 16.0;
    let points: Vec<Pos2> = (0..32)
        .map(|i| {
            let t = i as f32 / 32.0 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            center + vec2(x * 0.47, (-y - 2.0) * 0.47) * s
        })
        .collect();
    if filled {
        // The outline is concave, so fill it as a fan around the center.
        let mut mesh = Mesh::default();
        mesh.colored_vertex(center, color);
        for p in &points {
            mesh.colored_vertex(*p, color);
        }
        for i in 0..32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 32);
        }
        painter.add(mesh);
    }
    painter.add(Shape::closed_line(
        points,
        Stroke::new((1.6 * s).max(1.2), color),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let channel = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
        };
        let (a, b) = (light(a) + 0.05, light(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn accents_are_readable() {
        for accent in &ACCENTS {
            let name = accent.name;
            let text = contrast(accent.color, Color32::WHITE);
            assert!(text >= 4.5, "white on {name}: {text}");
            let bar = contrast(accent.color, SIDEBAR);
            assert!(bar >= 3.0, "{name} bars: {bar}");
            let label = contrast(accent.light, SIDEBAR);
            assert!(label >= 4.5, "light {name} text: {label}");
        }
    }
}
