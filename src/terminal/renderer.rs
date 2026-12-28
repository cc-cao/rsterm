use crate::model::{AppSettings, TerminalPalette};
use crate::terminal::TerminalTab;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_TEXT_METRICS, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_MATRIX_3X2_F, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    IDXGISwapChain2,
};
use windows::core::{HSTRING, Interface, IUnknown};
use windows::Win32::Foundation::HMODULE;
use windows_numerics::Vector2;

pub const PADDING_X: f32 = 12.0;
pub const PADDING_Y: f32 = 46.0; // Leave room for floating top controls bar

#[derive(Clone, Copy, Debug)]
pub struct CellMetrics {
    pub cell_w: f32,
    pub cell_h: f32,
}

impl Default for CellMetrics {
    fn default() -> Self {
        Self {
            cell_w: 8.4,
            cell_h: 18.0,
        }
    }
}

pub struct TerminalRenderer {
    d3d_device: ID3D11Device,
    dxgi_factory: IDXGIFactory2,
    d2d_context: ID2D1DeviceContext,
    dwrite_factory: IDWriteFactory,
    swap_chain: Option<IDXGISwapChain1>,
    brush: ID2D1SolidColorBrush,

    format_regular: Option<IDWriteTextFormat>,
    format_bold: Option<IDWriteTextFormat>,
    format_italic: Option<IDWriteTextFormat>,
    format_bold_italic: Option<IDWriteTextFormat>,
    cached_font_key: (String, u32, u32), // (family, size*10, weight)

    pub metrics: CellMetrics,
    pub dip_width: f32,
    pub dip_height: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub padding_y: f32,
    pixel_w: u32,
    pixel_h: u32,
}

impl TerminalRenderer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let mut d3d_device = None;
            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            );
            if hr.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP, HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )
                .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            }
            let d3d_device = d3d_device.ok_or("D3D11CreateDevice returned null")?;
            let dxgi_device: IDXGIDevice = d3d_device
                .cast()
                .map_err(|e| format!("Cast IDXGIDevice failed: {e}"))?;
            let adapter = dxgi_device
                .GetAdapter()
                .map_err(|e| format!("GetAdapter failed: {e}"))?;
            let dxgi_factory: IDXGIFactory2 = adapter
                .GetParent()
                .map_err(|e| format!("GetParent IDXGIFactory2 failed: {e}"))?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let d2d_device = d2d_factory
                .CreateDevice(&dxgi_device)
                .map_err(|e| format!("CreateDevice D2D failed: {e}"))?;
            let d2d_context = d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("CreateDeviceContext failed: {e}"))?;
            // Grayscale antialiasing looks best on transparent premultiplied Acrylic surfaces
            d2d_context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let dwrite_factory: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                    .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let brush = d2d_context
                .CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )
                .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))?;

            Ok(Self {
                d3d_device,
                dxgi_factory,
                d2d_context,
                dwrite_factory,
                swap_chain: None,
                brush,
                format_regular: None,
                format_bold: None,
                format_italic: None,
                format_bold_italic: None,
                cached_font_key: (String::new(), 0, 0),
                metrics: CellMetrics::default(),
                dip_width: 800.0,
                dip_height: 500.0,
                scale_x: 1.0,
                scale_y: 1.0,
                padding_y: PADDING_Y,
                pixel_w: 0,
                pixel_h: 0,
            })
        }
    }

    /// Ensures the swap chain exists and matches the panel size & DPI scale.
    /// Returns `Some(IUnknown)` if a NEW swap chain was created and must be bound to the SwapChainPanel.
    pub fn ensure_surface(
        &mut self,
        dip_width: f64,
        dip_height: f64,
        scale_x: f32,
        scale_y: f32,
    ) -> Result<Option<IUnknown>, String> {
        let sx = scale_x.max(0.5);
        let sy = scale_y.max(0.5);
        self.dip_width = dip_width.max(1.0) as f32;
        self.dip_height = dip_height.max(1.0) as f32;
        self.scale_x = sx;
        self.scale_y = sy;

        let pw = (self.dip_width * sx).round().max(1.0) as u32;
        let ph = (self.dip_height * sy).round().max(1.0) as u32;

        if self.swap_chain.is_none() {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: pw,
                Height: ph,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            unsafe {
                let sc = self
                    .dxgi_factory
                    .CreateSwapChainForComposition(&self.d3d_device, &desc, None)
                    .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?;
                if let Ok(sc2) = sc.cast::<IDXGISwapChain2>() {
                    let matrix = DXGI_MATRIX_3X2_F {
                    _11: 1.0 / sx,
                    _12: 0.0,
                    _21: 0.0,
                    _22: 1.0 / sy,
                    _31: 0.0,
                    _32: 0.0,
                };
                    let _ = sc2.SetMatrixTransform(&matrix);
                }
                self.pixel_w = pw;
                self.pixel_h = ph;
                let unk: IUnknown = sc
                    .cast()
                    .map_err(|e| format!("Cast swapchain IUnknown failed: {e}"))?;
                self.swap_chain = Some(sc);
                self.bind_target()?;
                return Ok(Some(unk));
            }
        }

        if pw != self.pixel_w || ph != self.pixel_h {
            unsafe {
                self.d2d_context.SetTarget(None);
                if let Some(sc) = &self.swap_chain {
                    sc.ResizeBuffers(2, pw, ph, DXGI_FORMAT_B8G8R8A8_UNORM, windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0))
                        .map_err(|e| format!("ResizeBuffers failed: {e}"))?;
                    if let Ok(sc2) = sc.cast::<IDXGISwapChain2>() {
                        let matrix = DXGI_MATRIX_3X2_F {
                    _11: 1.0 / sx,
                    _12: 0.0,
                    _21: 0.0,
                    _22: 1.0 / sy,
                    _31: 0.0,
                    _32: 0.0,
                };
                        let _ = sc2.SetMatrixTransform(&matrix);
                    }
                }
                self.pixel_w = pw;
                self.pixel_h = ph;
                self.bind_target()?;
            }
        }
        Ok(None)
    }

    fn bind_target(&self) -> Result<(), String> {
        let Some(sc) = &self.swap_chain else {
            return Ok(());
        };
        unsafe {
            let surface: IDXGISurface = sc
                .GetBuffer(0)
                .map_err(|e| format!("GetBuffer(0) failed: {e}"))?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * self.scale_x,
                dpiY: 96.0 * self.scale_y,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bitmap = self
                .d2d_context
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))
                .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))?;
            self.d2d_context.SetTarget(&bitmap);
            self.d2d_context
                .SetDpi(96.0 * self.scale_x, 96.0 * self.scale_y);
        }
        Ok(())
    }

    pub fn ensure_fonts(&mut self, settings: &AppSettings) {
        let size_key = (settings.font_size * 10.0).round() as u32;
        let weight_val = settings.font_weight.dwrite_value();
        let key = (settings.font_family.clone(), size_key, weight_val);
        if self.cached_font_key == key && self.format_regular.is_some() {
            return;
        }
        let size = settings.font_size.clamp(8.0, 48.0) as f32;
        let family = HSTRING::from(settings.font_family.as_str());
        let locale = windows::core::w!("en-us");
        let bold_val = weight_val.max(700).min(950);

        unsafe {
            let make = |w: u32, italic: bool| -> Option<IDWriteTextFormat> {
                let style = if italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                };
                self.dwrite_factory
                    .CreateTextFormat(
                        &family,
                        None,
                        DWRITE_FONT_WEIGHT(w as i32),
                        style,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        locale,
                    )
                    .ok()
            };
            self.format_regular = make(weight_val, false);
            self.format_bold = make(bold_val, false);
            self.format_italic = make(weight_val, true);
            self.format_bold_italic = make(bold_val, true);

            if let Some(fmt) = &self.format_regular {
                let sample = "M".encode_utf16().collect::<Vec<u16>>();
                if let Ok(layout) = self
                    .dwrite_factory
                    .CreateTextLayout(&sample, fmt, 200.0, 200.0)
                {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    if layout.GetMetrics(&mut m).is_ok() {
                        self.metrics = CellMetrics {
                            cell_w: m.widthIncludingTrailingWhitespace.max(4.0),
                            cell_h: (m.height * 1.18).ceil().max(8.0),
                        };
                    }
                }
            }
        }
        self.cached_font_key = key;
    }

    pub fn grid_size(&self) -> (u16, u16) {
        let usable_w = (self.dip_width - PADDING_X * 2.0).max(self.metrics.cell_w * 10.0);
        let usable_h = (self.dip_height - self.padding_y - 10.0).max(self.metrics.cell_h * 2.0);
        let cols = (usable_w / self.metrics.cell_w).floor().clamp(10.0, 400.0) as u16;
        let rows = (usable_h / self.metrics.cell_h).floor().clamp(2.0, 200.0) as u16;
        (cols, rows)
    }

    pub fn hit_test_cell(&self, x: f64, y: f64, cols: u16, rows: u16) -> (u16, u16) {
        let col = ((x as f32 - PADDING_X) / self.metrics.cell_w)
            .floor()
            .clamp(0.0, cols.saturating_sub(1) as f32) as u16;
        let row = ((y as f32 - self.padding_y) / self.metrics.cell_h)
            .floor()
            .clamp(0.0, rows.saturating_sub(1) as f32) as u16;
        (row, col)
    }

    pub fn render(&mut self, tab: Option<&TerminalTab>, settings: &AppSettings, is_dark: bool, cursor_visible: bool) {
        self.ensure_fonts(settings);
        let Some(sc) = self.swap_chain.clone() else {
            return;
        };
        let palette = if !is_dark && settings.theme == crate::model::ThemeId::OneDark {
            TerminalPalette {
                bg: 0xFAFAFA,
                fg: 0x383A42,
                cursor: 0x526FFF,
                selection: 0xE5E5E6,
                ansi: [
                    0x383A42, 0xE45649, 0x50A14F, 0xC18401, 0x4078F2, 0xA626A4, 0x0184BC, 0xA0A1A7,
                    0x4F525E, 0xE45649, 0x50A14F, 0xC18401, 0x4078F2, 0xA626A4, 0x0184BC, 0x202124,
                ],
            }
        } else {
            settings.theme.palette()
        };
        let bg_alpha = 0.15_f32;
        let bg_color = rgb_to_d2d(palette.bg, bg_alpha);
        let cell_w = self.metrics.cell_w;
        let cell_h = self.metrics.cell_h;

        unsafe {
            self.d2d_context.BeginDraw();
            self.d2d_context.Clear(Some(&bg_color));

            if let Some(tab) = tab {
                let screen = tab.parser.screen();
                let (srows, scols) = screen.size();
                let rows = srows.get();
                let cols = scols.get();
                let sel = tab.selection;

                // Pass 1: cell backgrounds and selection highlight
                for row in 0..rows {
                    let y = self.padding_y + row as f32 * cell_h;
                    if y > self.dip_height {
                        break;
                    }
                    let mut col = 0u16;
                    while col < cols {
                        let Some(cell) = screen.cell(row, col) else {
                            col += 1;
                            continue;
                        };
                        let span = if cell.is_wide() { 2 } else { 1 };
                        let selected = sel.is_some_and(|s| !s.is_empty() && s.contains(row, col));
                        let bg_opt = if selected {
                            Some(rgb_to_d2d(palette.selection, 0.92))
                        } else if cell.inverse() {
                            Some(resolve_color(cell.fgcolor(), palette.fg, &palette, false))
                        } else if !matches!(cell.bgcolor(), vt100::Color::Default) {
                            Some(resolve_color(cell.bgcolor(), palette.bg, &palette, false))
                        } else {
                            None
                        };

                        if let Some(c) = bg_opt {
                            let x = PADDING_X + col as f32 * cell_w;
                            let rect = D2D_RECT_F {
                                left: x,
                                top: y,
                                right: x + span as f32 * cell_w + 0.5,
                                bottom: y + cell_h + 0.5,
                            };
                            self.brush.SetColor(&c);
                            self.d2d_context.FillRectangle(&rect, &self.brush);
                        }
                        col += span;
                    }
                }

                // Pass 2: text glyphs & underlines
                for row in 0..rows {
                    let y = self.padding_y + row as f32 * cell_h;
                    if y > self.dip_height {
                        break;
                    }
                    let mut col = 0u16;
                    while col < cols {
                        let Some(cell) = screen.cell(row, col) else {
                            col += 1;
                            continue;
                        };
                        if cell.is_wide_continuation() {
                            col += 1;
                            continue;
                        }
                        let txt = cell.contents();
                        if txt.is_empty() || txt == " " {
                            if cell.underline() {
                                let fg = resolve_fg(cell, &palette);
                                let x = PADDING_X + col as f32 * cell_w;
                                self.brush.SetColor(&fg);
                                self.d2d_context.DrawLine(
                                    Vector2 { x: x, y: y + cell_h - 2.0 },
                                    Vector2 { x: x + cell_w, y: y + cell_h - 2.0 },
                                    &self.brush,
                                    1.0,
                                    None,
                                );
                            }
                            col += 1;
                            continue;
                        }

                        let fg = resolve_fg(cell, &palette);
                        let bold = settings.bold_text && cell.bold();
                        let italic = cell.italic();
                        let underline = cell.underline();
                        let is_wide = cell.is_wide();
                        let fmt = match (bold, italic) {
                            (true, true) => self.format_bold_italic.as_ref(),
                            (true, false) => self.format_bold.as_ref(),
                            (false, true) => self.format_italic.as_ref(),
                            (false, false) => self.format_regular.as_ref(),
                        }
                        .or(self.format_regular.as_ref());

                        // Batch contiguous narrow ASCII cells with identical attributes for speed
                        if !is_wide && txt.is_ascii() {
                            let start_col = col;
                            let mut run = String::from(txt);
                            col += 1;
                            while col < cols {
                                let Some(next) = screen.cell(row, col) else {
                                    break;
                                };
                                if next.is_wide() || next.is_wide_continuation() {
                                    break;
                                }
                                let ntxt = next.contents();
                                if ntxt.is_empty() || !ntxt.is_ascii() {
                                    break;
                                }
                                if next.bold() != cell.bold()
                                    || next.italic() != italic
                                    || next.underline() != underline
                                    || next.inverse() != cell.inverse()
                                    || next.dim() != cell.dim()
                                    || next.fgcolor() != cell.fgcolor()
                                {
                                    break;
                                }
                                run.push_str(ntxt);
                                col += 1;
                            }
                            let x = PADDING_X + start_col as f32 * cell_w;
                            let run_w = (col - start_col) as f32 * cell_w;
                            if let Some(fmt) = fmt {
                                let utf16: Vec<u16> = run.encode_utf16().collect();
                                let rect = D2D_RECT_F {
                                    left: x,
                                    top: y,
                                    right: x + run_w + 4.0,
                                    bottom: y + cell_h + 2.0,
                                };
                                self.brush.SetColor(&fg);
                                self.d2d_context.DrawText(
                                    &utf16,
                                    fmt,
                                    &rect,
                                    &self.brush,
                                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            if underline {
                                self.brush.SetColor(&fg);
                                self.d2d_context.DrawLine(
                                    Vector2 { x: x, y: y + cell_h - 2.0 },
                                    Vector2 { x: x + run_w, y: y + cell_h - 2.0 },
                                    &self.brush,
                                    1.0,
                                    None,
                                );
                            }
                        } else {
                            let span = if is_wide { 2 } else { 1 };
                            let x = PADDING_X + col as f32 * cell_w;
                            if let Some(fmt) = fmt {
                                let utf16: Vec<u16> = txt.encode_utf16().collect();
                                let rect = D2D_RECT_F {
                                    left: x,
                                    top: y,
                                    right: x + (span as f32 * cell_w) + 6.0,
                                    bottom: y + cell_h + 2.0,
                                };
                                self.brush.SetColor(&fg);
                                self.d2d_context.DrawText(
                                    &utf16,
                                    fmt,
                                    &rect,
                                    &self.brush,
                                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            if underline {
                                self.brush.SetColor(&fg);
                                self.d2d_context.DrawLine(
                                    Vector2 { x: x, y: y + cell_h - 2.0 },
                                    Vector2 { x: x + span as f32 * cell_w, y: y + cell_h - 2.0 },
                                    &self.brush,
                                    1.0,
                                    None,
                                );
                            }
                            col += span;
                        }
                    }
                }

                // Pass 3: cursor (only when viewing live screen)
                if cursor_visible && screen.scrollback() == 0 && !screen.hide_cursor() {
                    let (cr, cc) = screen.cursor_position();
                    if cr < rows && cc < cols {
                        let x = PADDING_X + cc as f32 * cell_w;
                        let y = self.padding_y + cr as f32 * cell_h;
                        let cursor_col = rgb_to_d2d(palette.cursor, 0.85);
                        self.brush.SetColor(&cursor_col);
                        let rect = D2D_RECT_F {
                            left: x,
                            top: y + 1.0,
                            right: x + 2.5,
                            bottom: y + cell_h - 2.0,
                        };
                        self.d2d_context.FillRectangle(&rect, &self.brush);
                    }
                }

                // Pass 4: subtle scrollback thumb when scrolled up
                let sb_len = screen.scrollback_len();
                let sb_off = screen.scrollback();
                if sb_len > 0 && sb_off > 0 {
                    let track_h = (self.dip_height - self.padding_y - 12.0).max(20.0);
                    let total = (sb_len + rows as usize) as f32;
                    let thumb_h = ((rows as f32 / total) * track_h).clamp(24.0, track_h);
                    let ratio = 1.0 - (sb_off as f32 / sb_len as f32).clamp(0.0, 1.0);
                    let thumb_y = self.padding_y + ratio * (track_h - thumb_h);
                    let rect = D2D_RECT_F {
                        left: self.dip_width - 6.0,
                        top: thumb_y,
                        right: self.dip_width - 2.0,
                        bottom: thumb_y + thumb_h,
                    };
                    self.brush.SetColor(&D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.35,
                    });
                    self.d2d_context.FillRectangle(&rect, &self.brush);
                }
            }

            let _ = self.d2d_context.EndDraw(None, None);
            // (diag removed)
            let _ = sc.Present(0, DXGI_PRESENT(0));
            // (diag removed)
        }
    }
}

fn resolve_fg(cell: &vt100::Cell, palette: &TerminalPalette) -> D2D1_COLOR_F {
    let mut color = if cell.inverse() {
        resolve_color(cell.bgcolor(), palette.bg, palette, false)
    } else {
        resolve_color(cell.fgcolor(), palette.fg, palette, cell.bold())
    };
    if cell.dim() {
        color.a = 0.65;
    }
    color
}

fn resolve_color(
    color: vt100::Color,
    default_hex: u32,
    palette: &TerminalPalette,
    bright_hint: bool,
) -> D2D1_COLOR_F {
    match color {
        vt100::Color::Default => rgb_to_d2d(default_hex, 1.0),
        vt100::Color::Idx(idx) => {
            let effective = if bright_hint && idx < 8 { idx + 8 } else { idx };
            rgb_to_d2d(ansi_256_to_rgb(effective, palette), 1.0)
        }
        vt100::Color::Rgb(r, g, b) => D2D1_COLOR_F {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        },
    }
}

fn ansi_256_to_rgb(idx: u8, palette: &TerminalPalette) -> u32 {
    if (idx as usize) < 16 {
        return palette.ansi[idx as usize];
    }
    if idx < 232 {
        let i = idx - 16;
        let r = i / 36;
        let g = (i % 36) / 6;
        let b = i % 6;
        let map = |v: u8| if v == 0 { 0u32 } else { 55 + v as u32 * 40 };
        (map(r) << 16) | (map(g) << 8) | map(b)
    } else {
        let gray = (8 + (idx - 232) as u32 * 10).min(255);
        (gray << 16) | (gray << 8) | gray
    }
}

fn rgb_to_d2d(hex: u32, alpha: f32) -> D2D1_COLOR_F {
    // Premultiplied alpha for Direct2D composition swap chains
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0 * alpha;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0 * alpha;
    let b = (hex & 0xFF) as f32 / 255.0 * alpha;
    D2D1_COLOR_F { r, g, b, a: alpha }
}








