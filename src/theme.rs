//! Colors, fonts and hand-painted building blocks.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh,
    Painter, Pos2, Rect, Shape, Stroke, pos2, vec2,
};

pub const BG: Color32 = Color32::from_rgb(13, 15, 23);
pub const SIDEBAR: Color32 = Color32::from_rgb(18, 20, 31);
pub const SURFACE: Color32 = Color32::from_rgb(27, 30, 45);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(38, 42, 62);
pub const ACCENT: Color32 = Color32::from_rgb(124, 92, 255);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(145, 118, 255);
pub const TEXT: Color32 = Color32::from_rgb(236, 237, 245);
pub const MUTED: Color32 = Color32::from_rgb(139, 144, 170);
pub const DANGER: Color32 = Color32::from_rgb(255, 99, 122);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn apply(ctx: &egui::Context) {
    // Use Segoe UI on Windows; elsewhere keep egui's built-in font.
    let mut fonts = FontDefinitions::default();
    let mut bold_chain = fonts.families[&FontFamily::Proportional].clone();
    for (name, file, is_bold) in [
        ("segoe", "C:/Windows/Fonts/segoeui.ttf", false),
        ("segoe-bold", "C:/Windows/Fonts/segoeuib.ttf", true),
    ] {
        let Ok(bytes) = std::fs::read(file) else {
            continue;
        };
        fonts
            .font_data
            .insert(name.into(), FontData::from_owned(bytes).into());
        if is_bold {
            bold_chain.insert(0, name.into());
        } else if let Some(chain) = fonts.families.get_mut(&FontFamily::Proportional) {
            chain.insert(0, name.into());
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_chain);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(10.0, 10.0);
        style.spacing.button_padding = vec2(14.0, 8.0);
        style.interaction.selectable_labels = false;
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = SIDEBAR;
        v.extreme_bg_color = SURFACE;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        v.selection.stroke = Stroke::new(1.0, ACCENT_HOVER);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        for (widget, fill) in [
            (&mut v.widgets.inactive, SURFACE),
            (&mut v.widgets.hovered, SURFACE_HOVER),
            (&mut v.widgets.active, SURFACE_HOVER),
            (&mut v.widgets.open, SURFACE_HOVER),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::NONE;
            widget.corner_radius = CornerRadius::same(8);
        }
    });
}

/// Two colors per game, stable across runs, used to draw its cover.
pub fn cover_colors(name: &str) -> (Color32, Color32) {
    const PALETTE: [(u32, u32); 8] = [
        (0x7C5CFF, 0x1B1650),
        (0xFF6B6B, 0x3D1030),
        (0x1FD1B2, 0x0A2E45),
        (0xFFA63D, 0x4A1D12),
        (0x3DA5FF, 0x101C4D),
        (0xE955C8, 0x2A0F4A),
        (0x8BD450, 0x0F3328),
        (0x8FA3BF, 0x1C2233),
    ];
    // FNV-1a
    let hash = name.bytes().fold(0xcbf29ce484222325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    let (a, b) = PALETTE[(hash % PALETTE.len() as u64) as usize];
    let rgb = |c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    (rgb(a), rgb(b))
}

/// A rectangle with one color per corner: top-left, top-right, bottom-right, bottom-left.
pub fn gradient(painter: &Painter, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = Mesh::default();
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for (pos, color) in corners.into_iter().zip(colors) {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// Procedural cover art: gradient, a few soft shapes and the game's initials.
pub fn cover(painter: &Painter, rect: Rect, name: &str, initials_size: f32) {
    let (light, dark) = cover_colors(name);
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let mid = light.lerp_to_gamma(dark, 0.55);
    gradient(&painter, rect, [light, mid, dark, mid]);

    let w = rect.width();
    let soft = Color32::from_white_alpha(14);
    let orb = pos2(rect.right() - w * 0.15, rect.top() + rect.height() * 0.2);
    painter.circle_filled(orb, w * 0.34, soft);
    painter.circle_filled(orb, w * 0.2, soft);
    painter.circle_stroke(
        pos2(rect.left() + w * 0.1, rect.bottom()),
        w * 0.45,
        Stroke::new(2.0, soft),
    );

    let initials: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials,
        bold(initials_size),
        Color32::from_white_alpha(220),
    );
}

pub fn play_triangle(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    painter.add(Shape::convex_polygon(
        vec![
            center + vec2(-size * 0.35, -size * 0.5),
            center + vec2(size * 0.55, 0.0),
            center + vec2(-size * 0.35, size * 0.5),
        ],
        color,
        Stroke::NONE,
    ));
}

pub fn heart(painter: &Painter, center: Pos2, size: f32, filled: bool, color: Color32) {
    let points: Vec<Pos2> = (0..32)
        .map(|i| {
            let t = i as f32 / 32.0 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            center + vec2(x, -y - 2.0) * (size / 32.0)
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
    painter.add(Shape::closed_line(points, Stroke::new(1.5, color)));
}
