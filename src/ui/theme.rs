use windows_reactor::*;

// Kept for dialogs / SFTP secondary window
pub const SIDEBAR_BG: Color = Color::argb(212, 20, 22, 28);
pub const PANEL_BG: Color = Color::argb(214, 24, 27, 34);
pub const TAB_ACTIVE_BG: Color = Color::argb(42, 255, 255, 255);
#[allow(dead_code)] pub const CARD_BG: Color = Color::argb(24, 255, 255, 255);
pub const CARD_STROKE: Color = Color::argb(32, 255, 255, 255);

pub const TEXT_PRIMARY: Color = Color::argb(255, 243, 246, 251);
pub const TEXT_SECONDARY: Color = Color::argb(215, 194, 201, 212);
pub const TEXT_MUTED: Color = Color::argb(160, 145, 152, 165);

pub const ACCENT_BLUE: Color = Color::argb(255, 97, 175, 239);
pub const ACCENT_GREEN: Color = Color::argb(255, 152, 195, 121);
pub const ACCENT_YELLOW: Color = Color::argb(255, 229, 192, 123);
pub const ACCENT_RED: Color = Color::argb(255, 224, 108, 117);
pub const ACCENT_RED_BG: Color = Color::argb(95, 224, 108, 117);
pub const TRANSPARENT: Color = Color::argb(0, 0, 0, 0);

pub const TOP_BAR_HEIGHT: f64 = 38.0;

#[derive(Clone, Copy, Debug)]
pub struct UiPalette {
    pub is_dark: bool,
    #[allow(dead_code)] pub tab_bar_bg: Color,
    pub panel_bg: Color,
    pub tab_active_bg: Color,
    pub tab_inactive_bg: Color,
    pub card_bg: Color,
    pub card_stroke: Color,
    pub divider: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub icon_primary: Color,
    pub icon_secondary: Color,
    pub icon_muted: Color,
}

impl UiPalette {
    pub fn for_dark(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                // Darker, richer Acrylic frosted glass (less washed out)
                tab_bar_bg: Color::argb(212, 20, 22, 28),
                panel_bg: Color::argb(0, 24, 27, 34),
                tab_active_bg: Color::argb(42, 255, 255, 255),
                tab_inactive_bg: Color::argb(14, 255, 255, 255),
                card_bg: Color::argb(24, 255, 255, 255),
                card_stroke: Color::argb(34, 255, 255, 255),
                divider: Color::argb(28, 255, 255, 255),
                text_primary: Color::argb(255, 243, 246, 251),
                text_secondary: Color::argb(215, 194, 201, 212),
                text_muted: Color::argb(165, 145, 152, 165),
                icon_primary: Color::argb(255, 243, 246, 251),
                icon_secondary: Color::argb(215, 194, 201, 212),
                icon_muted: Color::argb(165, 145, 152, 165),
            }
        } else {
            Self {
                is_dark: false,
                tab_bar_bg: Color::argb(222, 240, 243, 249),
                panel_bg: Color::argb(64, 246, 248, 252),
                tab_active_bg: Color::argb(220, 255, 255, 255),
                tab_inactive_bg: Color::argb(80, 255, 255, 255),
                card_bg: Color::argb(150, 255, 255, 255),
                card_stroke: Color::argb(28, 0, 0, 0),
                divider: Color::argb(24, 0, 0, 0),
                text_primary: Color::argb(255, 24, 28, 36),
                text_secondary: Color::argb(215, 62, 69, 82),
                text_muted: Color::argb(175, 106, 114, 128),
                icon_primary: Color::argb(255, 24, 28, 36),
                icon_secondary: Color::argb(215, 62, 69, 82),
                icon_muted: Color::argb(175, 106, 114, 128),
            }
        }
    }
}

pub fn font_icon(glyph: &str, size: f64, color: Color) -> FontIcon {
    FontIcon::new()
        .glyph(glyph)
        .font_size(size)
        .foreground(Brush::Solid(color))
}

pub fn accent_icon(glyph: &str, size: f64) -> FontIcon {
    FontIcon::new().glyph(glyph).font_size(size)
}

pub fn toolbar_icon_button(glyph: &str, _tooltip: &str, on_click: Callback<()>) -> Button {
    Button::new()
        .style(ButtonStyle::Subtle)
        .width(28.0)
        .height(28.0)
        .padding(Thickness::uniform(0.0))
        .content(font_icon(glyph, 12.0, TEXT_SECONDARY))
        .on_click(on_click)
}

pub fn caption_button(glyph: &str, color: Color, on_click: Callback<()>) -> Button {
    Button::new()
        .style(ButtonStyle::Subtle)
        .width(42.0)
        .height(TOP_BAR_HEIGHT)
        .padding(Thickness::uniform(0.0))
        .content(font_icon(glyph, 10.0, color))
        .on_click(on_click)
}

pub fn compact_icon_button(glyph: &str, color: Color, on_click: Callback<()>) -> Button {
    Button::new()
        .style(ButtonStyle::Subtle)
        .width(24.0)
        .height(24.0)
        .padding(Thickness::uniform(0.0))
        .content(font_icon(glyph, 11.0, color))
        .on_click(on_click)
}

pub fn compact_accent_icon_button(glyph: &str, on_click: Callback<()>) -> Button {
    Button::new()
        .style(ButtonStyle::Accent)
        .width(24.0)
        .height(24.0)
        .padding(Thickness::uniform(0.0))
        .content(accent_icon(glyph, 10.5))
        .on_click(on_click)
}

pub fn topbar_icon_button(
    glyph: &str,
    color: Color,
    active_bg: Option<Color>,
    on_click: Callback<()>,
) -> Button {
    let btn = Button::new()
        .style(ButtonStyle::Subtle)
        .width(34.0)
        .height(30.0)
        .padding(Thickness::uniform(0.0))
        .content(font_icon(glyph, 13.0, color))
        .on_click(on_click);
    if let Some(bg) = active_bg {
        btn.background(Brush::Solid(bg))
    } else {
        btn
    }
}

pub fn click_cb<M: 'static>(
    sender: &LocalSender<M>,
    make: impl Fn() -> M + 'static,
) -> Callback<()> {
    let s = sender.clone();
    Callback::new(move |_| {
        let _ = s.send(make());
    })
}



