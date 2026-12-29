//! Apariencia: hielo claro, el azul del logo y la letra del sistema.

use blueless_core::tr;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Margin, Sense, Stroke, StrokeKind,
    TextStyle, vec2,
};

pub const BACKGROUND: Color32 = Color32::from_rgb(0xF4, 0xF7, 0xFB);
pub const SURFACE: Color32 = Color32::WHITE;
pub const LINE: Color32 = Color32::from_rgb(0xDD, 0xE4, 0xEE);
pub const TEXT: Color32 = Color32::from_rgb(0x14, 0x1C, 0x2B);
pub const SOFT: Color32 = Color32::from_rgb(0x52, 0x5E, 0x73);
pub const BLUE: Color32 = Color32::from_rgb(0x05, 0x52, 0xFF);
pub const PALE: Color32 = Color32::from_rgb(0xE8, 0xEF, 0xFF);
// Tonos oscuros: se leen sobre blanco.
pub const GREEN: Color32 = Color32::from_rgb(0x11, 0x7A, 0x48);
pub const TEAL: Color32 = Color32::from_rgb(0x0B, 0x6E, 0x8F);
pub const AMBER: Color32 = Color32::from_rgb(0x95, 0x5B, 0x00);
pub const RED: Color32 = Color32::from_rgb(0xC0, 0x2B, 0x2B);

/// Segoe UI si está; si no, la letra de egui, que además queda de reserva.
fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mut fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, file, family) in [
        ("segoe", "segoeui.ttf", FontFamily::Proportional),
        ("semi", "seguisb.ttf", semi_family()),
    ] {
        let mut chain = fallback.clone();
        if let Ok(data) = std::fs::read(format!(r"{windows}\Fonts\{file}")) {
            let data = Arc::new(egui::FontData::from_owned(data));
            fonts.font_data.insert(name.into(), data);
            chain.insert(0, name.into());
        }
        // La seminegrita sin archivo cae en la normal.
        fallback = chain.clone();
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);
}

fn semi_family() -> FontFamily {
    FontFamily::Name("semi".into())
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size, semi_family())
}

pub fn apply(ctx: &egui::Context) {
    fonts(ctx);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, semi(24.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(15.0)),
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(16.0, 8.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.icon_width = 18.0;
        let v = &mut style.visuals;
        v.panel_fill = BACKGROUND;
        v.window_fill = SURFACE;
        v.extreme_bg_color = SURFACE;
        v.faint_bg_color = SURFACE;
        v.override_text_color = None;
        v.selection.bg_fill = PALE;
        v.selection.stroke = Stroke::new(1.0, BLUE);
        let w = &mut v.widgets;
        for (state, fill, line) in [
            (&mut w.noninteractive, BACKGROUND, LINE),
            (&mut w.inactive, SURFACE, LINE),
            (&mut w.hovered, PALE, BLUE),
            (&mut w.active, PALE, BLUE),
            (&mut w.open, PALE, LINE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.0, TEXT);
            state.corner_radius = CornerRadius::same(8);
            state.expansion = 0.0;
        }
    });
}

/// Caja blanca con borde fino.
pub fn panel() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
}

/// El único botón azul de cada pantalla.
pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text)
            .font(semi(15.0))
            .color(Color32::WHITE),
    )
    .fill(BLUE)
    .min_size(vec2(160.0, 40.0))
}

/// Tarjeta grande de disco o unidad; responde también al teclado.
pub fn drive(ui: &mut egui::Ui, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if ui.is_rect_visible(rect) {
        let lit = response.hovered() || response.has_focus();
        let painter = ui.painter();
        painter.rect(
            rect,
            12,
            if lit { PALE } else { SURFACE },
            Stroke::new(1.0, if lit { BLUE } else { LINE }),
            StrokeKind::Inside,
        );
        // Un disco dibujado: caja, ranura y luz.
        let icon =
            egui::Rect::from_center_size(rect.left_center() + vec2(36.0, 0.0), vec2(32.0, 24.0));
        let pen = Stroke::new(1.5, SOFT);
        painter.rect_stroke(icon, 4, pen, StrokeKind::Inside);
        painter.hline(icon.x_range(), icon.bottom() - 9.0, pen);
        painter.circle_filled(icon.right_bottom() - vec2(6.0, 4.5), 2.0, BLUE);
        // «Unidad C: Sistema (NTFS, 475 GB)» → título y detalle.
        let (title, detail) = match label.rsplit_once(" (") {
            Some((title, detail)) => (title, detail.trim_end_matches(')')),
            None => (label, tr!("Imagen de disco", "Disk image")),
        };
        let left = rect.left() + 72.0;
        let clip = painter.with_clip_rect(rect.shrink(8.0));
        clip.text(
            egui::pos2(left, rect.top() + 22.0),
            Align2::LEFT_CENTER,
            title,
            semi(16.0),
            TEXT,
        );
        clip.text(
            egui::pos2(left, rect.top() + 44.0),
            Align2::LEFT_CENTER,
            detail,
            FontId::proportional(13.0),
            SOFT,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
