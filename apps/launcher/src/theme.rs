//! The window's look: colours, fonts and egui styling.
//!
//! Dark, square corners, 1 px hairlines instead of shadows. Archivo (wide) for names, Inter for
//! text, upper-case Geist Mono for labels and buttons.

use std::sync::Arc;

use eframe::egui::epaint::text::{FontTweak, VariationCoords};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    TextStyle,
};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const BG: Color32 = hex(0x0d0e11);
pub const SURFACE: Color32 = hex(0x14161b);
pub const TOP_BAR: Color32 = hex(0x111216);
pub const SUNKEN: Color32 = hex(0x161920);
pub const CONTROL: Color32 = hex(0x1b1f27);
pub const POPOVER: Color32 = hex(0x151820);
pub const INK: Color32 = hex(0xf2f3f5);
pub const BODY: Color32 = hex(0xdadce1);
pub const MUTED: Color32 = hex(0xa0a3ac);
pub const DIM: Color32 = hex(0x8b8f99);
pub const LINE: Color32 = hex(0x2b3039);
pub const LINE_EDGE: Color32 = hex(0x292e37);
pub const LINE_STRONG: Color32 = hex(0x404957);
pub const BORDER_POPOVER: Color32 = hex(0x363e4d);
pub const CARD_HOVER: Color32 = hex(0x3a4252);
pub const ACCENT: Color32 = hex(0x5468ff);
pub const ACCENT_INK: Color32 = hex(0x8ea2ff);
pub const WARN: Color32 = hex(0xffbe4f);
pub const BAD: Color32 = hex(0xf58f99);
pub const WHITE: Color32 = Color32::WHITE;
pub const WHITE_HOVER: Color32 = hex(0xdadde3);
pub const ON_WHITE: Color32 = hex(0x0b0b0c);

/// Colours given to apps whose catalog entry names none, in order.
pub const APP_COLORS: [Color32; 6] = [
    hex(0x8ea2ff),
    hex(0x3fd6b8),
    hex(0xf58f99),
    hex(0xc8a6ff),
    hex(0x7fd4ff),
    hex(0xffc98a),
];

/// `#rrggbb`, or `None`.
pub fn parse_color(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6)
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
        .map(hex)
}

/// Inter 600.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}
/// Archivo 700, 118 % wide: app names.
pub fn wide() -> FontFamily {
    FontFamily::Name("wide".into())
}
/// Archivo 800, 125 % wide: the wordmark and icon letters.
pub fn wide_heavy() -> FontFamily {
    FontFamily::Name("wide-heavy".into())
}
/// Geist Mono 700: buttons.
pub fn mono_bold() -> FontFamily {
    FontFamily::Name("mono-bold".into())
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = POPOVER;
    visuals.extreme_bg_color = TOP_BAR;
    visuals.faint_bg_color = SURFACE;
    visuals.window_stroke = Stroke::new(1.0, BORDER_POPOVER);
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
    visuals.hyperlink_color = ACCENT_INK;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, INK);
    let w = &mut visuals.widgets;
    for (state, fill, stroke, text) in [
        (&mut w.noninteractive, BG, LINE_EDGE, BODY),
        (&mut w.inactive, TOP_BAR, LINE, INK),
        (&mut w.hovered, CONTROL, LINE_STRONG, INK),
        (&mut w.active, CONTROL, ACCENT_INK, INK),
        (&mut w.open, CONTROL, LINE_STRONG, INK),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = CornerRadius::ZERO;
        state.expansion = 0.0;
    }
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(22.0, wide())),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(14.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.interact_size.y = 36.0;
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.menu_margin = egui::Margin::same(4);
    });
}

/// A face: its name, the font file, its variation axes and the family it serves.
type Face<'a> = (
    &'static str,
    &'static [u8],
    &'a [([u8; 4], f32)],
    FontFamily,
);

fn fonts() -> FontDefinitions {
    const ARCHIVO: &[u8] = include_bytes!("../../../assets/fonts/Archivo-Variable.ttf");
    const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Variable.ttf");
    const GEIST: &[u8] = include_bytes!("../../../assets/fonts/GeistMono-Variable.ttf");
    let mut fonts = FontDefinitions::default();
    // egui's own faces stay behind ours, for symbols and emoji our fonts lack.
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let faces: [Face<'_>; 6] = [
        (
            "Inter",
            INTER,
            &[(*b"wght", 400.0)],
            FontFamily::Proportional,
        ),
        ("Inter-SemiBold", INTER, &[(*b"wght", 600.0)], semibold()),
        (
            "Archivo-Wide",
            ARCHIVO,
            &[(*b"wght", 700.0), (*b"wdth", 118.0)],
            wide(),
        ),
        (
            "Archivo-Heavy",
            ARCHIVO,
            &[(*b"wght", 800.0), (*b"wdth", 125.0)],
            wide_heavy(),
        ),
        (
            "GeistMono",
            GEIST,
            &[(*b"wght", 560.0)],
            FontFamily::Monospace,
        ),
        ("GeistMono-Bold", GEIST, &[(*b"wght", 700.0)], mono_bold()),
    ];
    for (name, bytes, coords, family) in faces {
        let tweak = FontTweak {
            coords: VariationCoords::new(coords.iter().copied()),
            ..Default::default()
        };
        fonts.font_data.insert(
            name.to_owned(),
            Arc::new(FontData::from_static(bytes).tweak(tweak)),
        );
        let mut stack = vec![name.to_owned()];
        stack.extend(fallback.iter().cloned());
        fonts.families.insert(family, stack);
    }
    fonts
}
