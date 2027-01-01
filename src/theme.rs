//! Colors, fonts and hand-painted icons.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter,
    Pos2, Rect, Shadow, Shape, Stroke, StrokeKind, TextureHandle, epaint::RectShape, pos2, vec2,
};

pub const BG: Color32 = Color32::from_rgb(11, 12, 19);
pub const SIDEBAR: Color32 = Color32::from_rgb(15, 17, 26);
pub const SURFACE: Color32 = Color32::from_rgb(24, 27, 40);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(35, 39, 57);
pub const LINE: Color32 = Color32::from_rgb(35, 38, 55);
pub const ACCENT: Color32 = Color32::from_rgb(122, 90, 248);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(146, 119, 255);
pub const TEXT: Color32 = Color32::from_rgb(237, 238, 247);
pub const MUTED: Color32 = Color32::from_rgb(138, 143, 170);
pub const DANGER: Color32 = Color32::from_rgb(255, 92, 122);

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
        v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
        v.selection.stroke = Stroke::new(1.0, ACCENT_HOVER);
        v.menu_corner_radius = CornerRadius::same(12);
        for (widget, fill, line) in [
            (&mut v.widgets.inactive, SURFACE, LINE),
            (&mut v.widgets.hovered, SURFACE_HOVER, SURFACE_HOVER),
            (&mut v.widgets.active, SURFACE_HOVER, ACCENT),
            (&mut v.widgets.open, SURFACE_HOVER, ACCENT),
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

#[derive(Clone, Copy)]
pub enum Icon {
    Grid,
    Heart,
    HeartFilled,
    Clock,
    Search,
    Play,
    Plus,
}

/// Draws `icon` centered, fitting a square of side `size`.
pub fn icon(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let s = size / 16.0;
    let at = |x: f32, y: f32| center + vec2(x, y) * s;
    let stroke = Stroke::new((1.6 * s).max(1.2), color);
    match icon {
        Icon::Grid => {
            for (x, y) in [(-7.0, -7.0), (1.0, -7.0), (-7.0, 1.0), (1.0, 1.0)] {
                let cell = Rect::from_min_max(at(x, y), at(x + 6.0, y + 6.0));
                painter.rect_stroke(cell, 2, stroke, StrokeKind::Inside);
            }
        }
        Icon::Heart | Icon::HeartFilled => {
            let points: Vec<Pos2> = (0..32)
                .map(|i| {
                    let t = i as f32 / 32.0 * std::f32::consts::TAU;
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos()
                        - 5.0 * (2.0 * t).cos()
                        - 2.0 * (3.0 * t).cos()
                        - (4.0 * t).cos();
                    at(x * 0.47, (-y - 2.0) * 0.47)
                })
                .collect();
            if matches!(icon, Icon::HeartFilled) {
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
            painter.add(Shape::closed_line(points, stroke));
        }
        Icon::Clock => {
            painter.circle_stroke(center, 7.0 * s, stroke);
            painter.line_segment([center, at(0.0, -4.0)], stroke);
            painter.line_segment([center, at(3.0, 1.5)], stroke);
        }
        Icon::Search => {
            painter.circle_stroke(at(-1.5, -1.5), 5.0 * s, stroke);
            painter.line_segment([at(2.5, 2.5), at(6.5, 6.5)], stroke);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![at(-4.5, -7.0), at(7.0, 0.0), at(-4.5, 7.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Plus => {
            painter.line_segment([at(-6.0, 0.0), at(6.0, 0.0)], stroke);
            painter.line_segment([at(0.0, -6.0), at(0.0, 6.0)], stroke);
        }
    }
}
