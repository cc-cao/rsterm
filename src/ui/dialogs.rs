use crate::model::{AppSettings, FontWeightChoice, HostConfig, LogMode, ThemeId};
use crate::ui::theme::*;
use std::rc::Rc;
use windows_reactor::*;

#[derive(Clone, Debug)]
pub struct HostForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub password: String,
    pub save_password: bool,
    pub error: String,
}

impl Default for HostForm {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            host: String::new(),
            port: "22".into(),
            username: "root".into(),
            password: String::new(),
            save_password: true,
            error: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct QuickCommandForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub command: String,
    pub append_newline: bool,
    pub error: String,
}

impl Default for QuickCommandForm {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            command: String::new(),
            append_newline: true,
            error: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogStartForm {
    pub tab_id: String,
    pub path: String,
    pub mode: LogMode,
    pub error: String,
}

#[derive(Clone, Debug)]
pub struct HostKeyPrompt {
    #[allow(dead_code)]
    pub tab_id: String,
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub old_fingerprint: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PasswordPromptForm {
    pub host_id: String,
    pub label: String,
    pub password: String,
}

/// Renders a true frosted-glass **Acrylic** modal dialog overlay over the live window.
pub fn acrylic_modal(
    title: &str,
    width: f64,
    body: impl Into<View>,
    primary_text: Option<&str>,
    secondary_text: Option<&str>,
    close_text: &str,
    pal: &UiPalette,
    on_result: impl Fn(ContentDialogResult) + 'static,
) -> View {
    let cb = Rc::new(on_result);
    let scrim_color = if pal.is_dark {
        Color::argb(120, 0, 0, 0)
    } else {
        Color::argb(72, 20, 24, 32)
    };
    let card_tint = if pal.is_dark {
        Color::argb(0, 28, 31, 38)
    } else {
        Color::argb(64, 248, 250, 253)
    };
    let footer_tint = if pal.is_dark {
        Color::argb(38, 0, 0, 0)
    } else {
        Color::argb(32, 0, 0, 0)
    };

    let mut btn_row: Vec<View> = Vec::new();
    if let Some(p_text) = primary_text {
        let c = Rc::clone(&cb);
        btn_row.push(
            Button::new()
                .style(ButtonStyle::Accent)
                .min_width(92.0)
                .height(32.0)
                .content(p_text)
                .on_click(Callback::new(move |_| c(ContentDialogResult::Primary)))
                .into(),
        );
    }
    if let Some(s_text) = secondary_text {
        let c = Rc::clone(&cb);
        btn_row.push(
            Button::new()
                .style(ButtonStyle::Default)
                .min_width(92.0)
                .height(32.0)
                .content(s_text)
                .on_click(Callback::new(move |_| c(ContentDialogResult::Secondary)))
                .into(),
        );
    }
    {
        let c = Rc::clone(&cb);
        btn_row.push(
            Button::new()
                .style(ButtonStyle::Default)
                .min_width(84.0)
                .height(32.0)
                .content(close_text)
                .on_click(Callback::new(move |_| c(ContentDialogResult::None)))
                .into(),
        );
    }

    let header = Border::new()
        .grid_row(0)
        .padding(Thickness::new(22.0, 18.0, 22.0, 8.0))
        .content(
            TextBlock::new()
                .text(title)
                .font_size(18.0)
                .foreground(Brush::Solid(pal.text_primary)),
        );

    let content_wrap = Border::new()
        .grid_row(1)
        .padding(Thickness::new(22.0, 4.0, 22.0, 18.0))
        .content(body);

    let footer = Border::new()
        .grid_row(2)
        .background(Brush::Solid(footer_tint))
        .border_brush(Brush::Solid(pal.divider))
        .border_thickness(Thickness::new(0.0, 1.0, 0.0, 0.0))
        .padding(Thickness::new(22.0, 14.0, 22.0, 14.0))
        .content(
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .horizontal_alignment(HorizontalAlignment::Right)
                .spacing(8.0)
                .children(btn_row),
        );

    let card = Border::new()
        .width(width)
        .horizontal_alignment(HorizontalAlignment::Center)
        .vertical_alignment(VerticalAlignment::Center)
        .corner_radius(CornerRadius::uniform(12.0))
        .border_brush(Brush::Solid(pal.card_stroke))
        .border_thickness(Thickness::uniform(1.0))
        .content(
            Grid::new().children((
                SystemBackdropElement::new()
                    .system_backdrop(SystemBackdrop::Acrylic)
                    .corner_radius(CornerRadius::uniform(12.0)),
                Border::new()
                    .background(Brush::Solid(card_tint))
                    .corner_radius(CornerRadius::uniform(12.0))
                    .content(
                        Grid::new()
                            .rows([GridLength::Auto, GridLength::Auto, GridLength::Auto])
                            .children((header, content_wrap, footer)),
                    ),
            )),
        );

    let scrim_cb = Rc::clone(&cb);
    Grid::new()
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .vertical_alignment(VerticalAlignment::Stretch)
        .children((
            Border::new()
                .background(Brush::Solid(scrim_color))
                .on_pointer_pressed(Callback::new(move |_| scrim_cb(ContentDialogResult::None))),
            card,
        ))
        .into()
}

pub fn build_new_connection_modal<F>(
    hosts: &[HostConfig],
    pal: &UiPalette,
    on_local: Callback<()>,
    on_serial: Callback<()>,
    on_new_ssh: Callback<()>,
    on_connect_host: impl Fn(String) -> Callback<()> + 'static,
    on_edit_host: impl Fn(String) -> Callback<()> + 'static,
    on_delete_host: impl Fn(String) -> Callback<()> + 'static,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let top_actions = Grid::new()
        .columns([
            GridLength::STAR,
            GridLength::Pixel(10.0),
            GridLength::STAR,
            GridLength::Pixel(10.0),
            GridLength::STAR,
        ])
        .children((
            Button::new()
                .grid_column(0)
                .style(ButtonStyle::Default)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .height(44.0)
                .on_click(on_local)
                .content(
                    StackPanel::new()
                        .orientation(Orientation::Horizontal)
                        .spacing(8.0)
                        .children((
                            font_icon("\u{E756}", 14.0, ACCENT_GREEN),
                            TextBlock::new().text("Local PowerShell").font_size(13.0),
                        )),
                ),
            Button::new()
                .grid_column(2)
                .style(ButtonStyle::Default)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .height(44.0)
                .on_click(on_serial)
                .content(
                    StackPanel::new()
                        .orientation(Orientation::Horizontal)
                        .spacing(8.0)
                        .children((
                            font_icon("\u{E8C8}", 14.0, ACCENT_YELLOW),
                            TextBlock::new().text("Serial Port").font_size(13.0),
                        )),
                ),
            Button::new()
                .grid_column(4)
                .style(ButtonStyle::Accent)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .height(44.0)
                .on_click(on_new_ssh)
                .content(
                    StackPanel::new()
                        .orientation(Orientation::Horizontal)
                        .spacing(8.0)
                        .children((
                            accent_icon("\u{E710}", 13.0),
                            TextBlock::new().text("New SSH Host").font_size(13.0),
                        )),
                ),
        ));

    let mut host_rows: Vec<View> = Vec::new();
    if hosts.is_empty() {
        host_rows.push(
            TextBlock::new()
                .text("No saved SSH hosts yet. Click \"New SSH Host\" to add one.")
                .font_size(12.0)
                .foreground(Brush::Solid(pal.text_muted))
                .margin(Thickness::new(4.0, 8.0, 4.0, 4.0))
                .into(),
        );
    } else {
        for h in hosts {
            host_rows.push(
                Border::new()
                    .corner_radius(CornerRadius::uniform(7.0))
                    .background(Brush::Solid(pal.card_bg))
                    .border_brush(Brush::Solid(pal.card_stroke))
                    .border_thickness(Thickness::uniform(1.0))
                    .content(
                        Grid::new()
                            .columns([GridLength::STAR, GridLength::Auto])
                            .children((
                                Button::new()
                                    .grid_column(0)
                                    .style(ButtonStyle::Subtle)
                                    .horizontal_alignment(HorizontalAlignment::Stretch)
                                    .horizontal_content_alignment(HorizontalAlignment::Left)
                                    .padding(Thickness::new(12.0, 8.0, 6.0, 8.0))
                                    .on_click(on_connect_host(h.id.clone()))
                                    .content(
                                        StackPanel::new()
                                            .orientation(Orientation::Horizontal)
                                            .spacing(10.0)
                                            .children((
                                                font_icon("\u{E968}", 14.0, ACCENT_BLUE),
                                                StackPanel::new().spacing(1.0).children((
                                                    TextBlock::new()
                                                        .text(h.display_title())
                                                        .font_size(13.0)
                                                        .foreground(Brush::Solid(pal.text_primary)),
                                                    TextBlock::new()
                                                        .text(format!("{}@{}:{}", h.username, h.host, h.port))
                                                        .font_size(11.0)
                                                        .foreground(Brush::Solid(pal.text_muted)),
                                                )),
                                            )),
                                    ),
                                StackPanel::new()
                                    .grid_column(1)
                                    .orientation(Orientation::Horizontal)
                                    .vertical_alignment(VerticalAlignment::Center)
                                    .margin(Thickness::new(0.0, 0.0, 6.0, 0.0))
                                    .children((
                                        compact_icon_button("\u{E70F}", pal.icon_secondary, on_edit_host(h.id.clone())),
                                        compact_icon_button("\u{E74D}", pal.icon_secondary, on_delete_host(h.id.clone())),
                                    )),
                            )),
                    )
                    .into(),
            );
        }
    }

    let body = StackPanel::new().spacing(12.0).children((
        top_actions,
        TextBlock::new()
            .text("Saved Connections")
            .font_size(11.5)
            .foreground(Brush::Solid(pal.text_muted)),
        ScrollViewer::new()
            .max_height(360.0)
            .content(StackPanel::new().spacing(6.0).children(host_rows)),
    ));

    acrylic_modal("New Connection", 620.0, body, None, None, "Close", pal, on_closed)
}

pub fn build_host_modal<F>(
    form: &HostForm,
    pal: &UiPalette,
    on_name: Callback<Rc<str>>,
    on_host: Callback<Rc<str>>,
    on_port: Callback<Rc<str>>,
    on_user: Callback<Rc<str>>,
    on_password: Callback<Rc<str>>,
    on_save_pw: Callback<Option<bool>>,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let is_edit = form.editing_id.is_some();
    let title = if is_edit { "Edit SSH Host" } else { "New SSH Host" };
    let mut children: Vec<View> = vec![
        TextBlock::new().text("Display Name (optional)").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        TextBox::new().placeholder_text("e.g. Prod Server").text(&form.name).on_text_changed(on_name).into(),
        Grid::new()
            .columns([GridLength::Star(3.0), GridLength::Pixel(10.0), GridLength::Star(1.0)])
            .children((
                StackPanel::new().grid_column(0).spacing(4.0).children((
                    TextBlock::new().text("Host / IP").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    TextBox::new().placeholder_text("192.168.1.10").text(&form.host).on_text_changed(on_host),
                )),
                StackPanel::new().grid_column(2).spacing(4.0).children((
                    TextBlock::new().text("Port").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    TextBox::new().placeholder_text("22").text(&form.port).on_text_changed(on_port),
                )),
            ))
            .into(),
        TextBlock::new().text("Username").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        TextBox::new().placeholder_text("root").text(&form.username).on_text_changed(on_user).into(),
        TextBlock::new().text("Password").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        PasswordBox::new()
            .placeholder_text(if is_edit { "Leave blank to keep existing" } else { "Enter SSH password" })
            .password(&form.password)
            .on_password_changed(on_password)
            .into(),
        CheckBox::new()
            .content("Save password securely (Windows DPAPI)")
            .is_checked(form.save_password)
            .on_is_checked_changed(on_save_pw)
            .into(),
    ];
    if !form.error.is_empty() {
        children.push(
            TextBlock::new().text(&form.error).font_size(12.0).foreground(Brush::Solid(ACCENT_RED)).text_wrapping(TextWrapping::Wrap).into(),
        );
    }
    acrylic_modal(
        title,
        440.0,
        StackPanel::new().spacing(8.0).children(children),
        Some(if is_edit { "Save" } else { "Save & Connect" }),
        Some(if is_edit { "Save & Connect" } else { "Save Only" }),
        "Cancel",
        pal,
        on_closed,
    )
}

pub fn build_settings_modal<F>(
    settings: &AppSettings,
    fonts: &[String],
    pal: &UiPalette,
    on_font: Callback<Option<usize>>,
    on_size: Callback<f64>,
    on_weight: Callback<Option<usize>>,
    on_bold_text: Callback<Option<bool>>,
    on_theme: Callback<Option<usize>>,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let font_idx = fonts.iter().position(|f| f.eq_ignore_ascii_case(&settings.font_family)).unwrap_or(0);
    let font_items: Vec<Rc<str>> = fonts.iter().map(|f| Rc::from(f.as_str())).collect();
    let weight_items: Vec<Rc<str>> = FontWeightChoice::ALL.iter().map(|w| Rc::from(w.label())).collect();
    let theme_items: Vec<Rc<str>> = ThemeId::ALL.iter().map(|t| Rc::from(t.label())).collect();

    let body = StackPanel::new().spacing(12.0).children((
        StackPanel::new().spacing(4.0).children((
            TextBlock::new().text("Terminal Font Family").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
            ComboBox::new().horizontal_alignment(HorizontalAlignment::Stretch).items_source(font_items).selected_index(font_idx).on_selection_changed(on_font),
        )),
        StackPanel::new().spacing(4.0).children((
            Grid::new().columns([GridLength::STAR, GridLength::Auto]).children((
                TextBlock::new().text("Font Size").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).grid_column(0),
                TextBlock::new().text(format!("{:.0} px", settings.font_size)).font_size(12.0).foreground(Brush::Solid(ACCENT_BLUE)).grid_column(1),
            )),
            Slider::new().minimum(9.0).maximum(32.0).step_frequency(1.0).value(settings.font_size).on_value_changed(on_size),
        )),
        StackPanel::new().spacing(4.0).children((
            TextBlock::new().text("Font Weight").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
            ComboBox::new().horizontal_alignment(HorizontalAlignment::Stretch).items_source(weight_items).selected_index(settings.font_weight.index()).on_selection_changed(on_weight),
        )),
        CheckBox::new().content("Bold font for highlighted text").is_checked(settings.bold_text).on_is_checked_changed(on_bold_text),
        StackPanel::new().spacing(4.0).children((
            TextBlock::new().text("Color Theme").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
            ComboBox::new().horizontal_alignment(HorizontalAlignment::Stretch).items_source(theme_items).selected_index(settings.theme.index()).on_selection_changed(on_theme),
        )),
    ));

    acrylic_modal("Settings", 450.0, body, Some("Save"), None, "Close", pal, on_closed)
}

pub fn build_quick_cmd_modal<F>(
    form: &QuickCommandForm,
    pal: &UiPalette,
    on_name: Callback<Rc<str>>,
    on_cmd: Callback<Rc<str>>,
    on_newline: Callback<Option<bool>>,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let is_edit = form.editing_id.is_some();
    let mut children: Vec<View> = vec![
        TextBlock::new().text("Label").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        TextBox::new().placeholder_text("e.g. Check Nginx Status").text(&form.name).on_text_changed(on_name).into(),
        TextBlock::new().text("Command").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        TextBox::new().placeholder_text("systemctl status nginx").text(&form.command).accepts_return(true).height(78.0).text_wrapping(TextWrapping::Wrap).on_text_changed(on_cmd).into(),
        CheckBox::new().content("Append newline when clicking Run").is_checked(form.append_newline).on_is_checked_changed(on_newline).into(),
    ];
    if !form.error.is_empty() {
        children.push(TextBlock::new().text(&form.error).font_size(12.0).foreground(Brush::Solid(ACCENT_RED)).into());
    }
    acrylic_modal(
        if is_edit { "Edit Quick Command" } else { "New Quick Command" },
        430.0,
        StackPanel::new().spacing(8.0).children(children),
        Some("Save"),
        None,
        "Cancel",
        pal,
        on_closed,
    )
}

pub fn build_log_start_modal<F>(
    form: &LogStartForm,
    pal: &UiPalette,
    on_path: Callback<Rc<str>>,
    on_browse: Callback<()>,
    on_mode: Callback<Option<usize>>,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let mode_idx = match form.mode {
        LogMode::PlainText => 0,
        LogMode::RawBytes => 1,
    };
    let mut children: Vec<View> = vec![
        TextBlock::new().text("Target Log File").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        Grid::new()
            .columns([GridLength::STAR, GridLength::Pixel(8.0), GridLength::Auto])
            .children((
                TextBox::new().grid_column(0).placeholder_text(r"C:\path\to\session.log").text(&form.path).on_text_changed(on_path),
                Button::new().grid_column(2).style(ButtonStyle::Default).content("Browse...").on_click(on_browse),
            ))
            .into(),
        TextBlock::new().text("Output Format").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        ComboBox::new()
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .items_source([Rc::from("Plain Text (Strip ANSI)"), Rc::from("Raw Stream (With ANSI)")])
            .selected_index(mode_idx)
            .on_selection_changed(on_mode)
            .into(),
    ];
    if !form.error.is_empty() {
        children.push(TextBlock::new().text(&form.error).font_size(12.0).foreground(Brush::Solid(ACCENT_RED)).into());
    }
    acrylic_modal(
        "Start Terminal Output Log",
        470.0,
        StackPanel::new().spacing(8.0).children(children),
        Some("Confirm"),
        None,
        "Cancel",
        pal,
        on_closed,
    )
}

pub fn build_host_key_modal<F>(prompt: &HostKeyPrompt, pal: &UiPalette, on_closed: F) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let is_mismatch = prompt.old_fingerprint.is_some();
    let title = if is_mismatch { "WARNING: Host Key Changed!" } else { "Verify SSH Host Key" };
    let warning = if is_mismatch {
        "The server's host key has changed since you last connected. Only continue if you expect this change."
    } else {
        "This host is not in your known_hosts list. Do you trust this host key and want to save it?"
    };

    let mut children: Vec<View> = vec![
        TextBlock::new()
            .text(warning)
            .text_wrapping(TextWrapping::Wrap)
            .foreground(Brush::Solid(if is_mismatch { ACCENT_RED } else { pal.text_primary }))
            .into(),
        Border::new()
            .padding(Thickness::uniform(10.0))
            .corner_radius(CornerRadius::uniform(7.0))
            .background(Brush::Solid(pal.card_bg))
            .border_brush(Brush::Solid(pal.card_stroke))
            .border_thickness(Thickness::uniform(1.0))
            .content(
                StackPanel::new().spacing(4.0).children((
                    TextBlock::new().text(format!("Host: {}:{}", prompt.host, prompt.port)).font_size(12.0),
                    TextBlock::new().text(format!("Algorithm: {}", prompt.algorithm)).font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    TextBlock::new().text(format!("Fingerprint: {}", prompt.fingerprint)).font_size(12.0).text_wrapping(TextWrapping::Wrap).foreground(Brush::Solid(ACCENT_BLUE)),
                )),
            )
            .into(),
    ];
    if let Some(old_fp) = &prompt.old_fingerprint {
        children.push(
            TextBlock::new().text(format!("Previous: {old_fp}")).font_size(11.0).text_wrapping(TextWrapping::Wrap).foreground(Brush::Solid(ACCENT_YELLOW)).into(),
        );
    }
    acrylic_modal(
        title,
        480.0,
        StackPanel::new().spacing(10.0).children(children),
        Some("Trust & Save"),
        None,
        "Reject",
        pal,
        on_closed,
    )
}

pub fn build_password_prompt_modal<F>(
    form: &PasswordPromptForm,
    pal: &UiPalette,
    on_pw: Callback<Rc<str>>,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    acrylic_modal(
        "SSH Password Required",
        410.0,
        StackPanel::new().spacing(8.0).children((
            TextBlock::new().text(format!("Enter password for {}", form.label)).foreground(Brush::Solid(pal.text_secondary)),
            PasswordBox::new().placeholder_text("Password").password(&form.password).on_password_changed(on_pw),
        )),
        Some("Connect"),
        None,
        "Cancel",
        pal,
        on_closed,
    )
}

pub const SERIAL_BAUDS: [u32; 11] = [
    9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1000000, 1500000, 2000000,
];
pub const SERIAL_DATA_BITS: [u8; 4] = [5, 6, 7, 8];
pub const SERIAL_STOP_BITS: [u8; 2] = [1, 2];

#[derive(Clone, Debug)]
pub struct SerialForm {
    pub ports: Vec<String>,
    pub port_idx: usize,
    pub manual_port: String,
    pub baud_idx: usize,
    pub data_bits_idx: usize,
    pub parity: crate::terminal::serial::SerialParity,
    pub stop_bits_idx: usize,
    pub local_echo: bool,
    pub send_crlf: bool,
    pub error: String,
}

impl SerialForm {
    pub fn new(ports: Vec<String>) -> Self {
        let manual_port = ports.first().cloned().unwrap_or_else(|| "COM1".into());
        Self {
            ports,
            port_idx: 0,
            manual_port,
            baud_idx: 4,      // 115200
            data_bits_idx: 3, // 8
            parity: crate::terminal::serial::SerialParity::None,
            stop_bits_idx: 0, // 1
            local_echo: true,
            send_crlf: true,
            error: String::new(),
        }
    }

    pub fn selected_port(&self) -> String {
        if !self.manual_port.trim().is_empty() {
            self.manual_port.trim().to_string()
        } else {
            self.ports.get(self.port_idx).cloned().unwrap_or_default()
        }
    }
}

pub fn build_serial_modal<F>(
    form: &SerialForm,
    pal: &UiPalette,
    on_port_select: Callback<Option<usize>>,
    on_port_text: Callback<Rc<str>>,
    on_refresh: Callback<()>,
    on_baud: Callback<Option<usize>>,
    on_data_bits: Callback<Option<usize>>,
    on_parity: Callback<Option<usize>>,
    on_stop_bits: Callback<Option<usize>>,
    on_echo: Callback<Option<bool>>,
    on_crlf: Callback<Option<bool>>,
    on_closed: F,
) -> View
where
    F: Fn(ContentDialogResult) + 'static,
{
    let port_items: Vec<Rc<str>> = if form.ports.is_empty() {
        vec![Rc::from("(No ports detected)")]
    } else {
        form.ports.iter().map(|p| Rc::from(p.as_str())).collect()
    };
    let baud_items: Vec<Rc<str>> = SERIAL_BAUDS.iter().map(|b| Rc::from(b.to_string())).collect();
    let data_items: Vec<Rc<str>> = SERIAL_DATA_BITS.iter().map(|d| Rc::from(d.to_string())).collect();
    let parity_items: Vec<Rc<str>> = crate::terminal::serial::SerialParity::ALL
        .iter()
        .map(|p| Rc::from(p.label()))
        .collect();
    let stop_items: Vec<Rc<str>> = SERIAL_STOP_BITS.iter().map(|s| Rc::from(s.to_string())).collect();

    let mut children: Vec<View> = vec![
        TextBlock::new().text("Serial Port (Detected)").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        Grid::new()
            .columns([GridLength::STAR, GridLength::Pixel(8.0), GridLength::Auto])
            .children((
                ComboBox::new()
                    .grid_column(0)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .items_source(port_items)
                    .selected_index(form.port_idx)
                    .on_selection_changed(on_port_select),
                Button::new()
                    .grid_column(2)
                    .style(ButtonStyle::Default)
                    .height(32.0)
                    .content(font_icon("\u{E72C}", 12.0, pal.icon_primary))
                    .on_click(on_refresh),
            ))
            .into(),
        TextBlock::new().text("Port Name").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)).into(),
        TextBox::new()
            .placeholder_text("COM3")
            .text(&form.manual_port)
            .on_text_changed(on_port_text)
            .into(),
        Grid::new()
            .columns([GridLength::Star(2.0), GridLength::Pixel(10.0), GridLength::Star(1.0)])
            .children((
                StackPanel::new().grid_column(0).spacing(4.0).children((
                    TextBlock::new().text("Baud Rate").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    ComboBox::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .items_source(baud_items)
                        .selected_index(form.baud_idx)
                        .on_selection_changed(on_baud),
                )),
                StackPanel::new().grid_column(2).spacing(4.0).children((
                    TextBlock::new().text("Data Bits").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    ComboBox::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .items_source(data_items)
                        .selected_index(form.data_bits_idx)
                        .on_selection_changed(on_data_bits),
                )),
            ))
            .into(),
        Grid::new()
            .columns([GridLength::STAR, GridLength::Pixel(10.0), GridLength::STAR])
            .children((
                StackPanel::new().grid_column(0).spacing(4.0).children((
                    TextBlock::new().text("Parity").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    ComboBox::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .items_source(parity_items)
                        .selected_index(form.parity.index())
                        .on_selection_changed(on_parity),
                )),
                StackPanel::new().grid_column(2).spacing(4.0).children((
                    TextBlock::new().text("Stop Bits").font_size(12.0).foreground(Brush::Solid(pal.text_secondary)),
                    ComboBox::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .items_source(stop_items)
                        .selected_index(form.stop_bits_idx)
                        .on_selection_changed(on_stop_bits),
                )),
            ))
            .into(),
    ];

    children.push(
        Grid::new()
            .columns([GridLength::STAR, GridLength::Pixel(10.0), GridLength::STAR])
            .children((
                CheckBox::new()
                    .grid_column(0)
                    .content("Local Echo")
                    .is_checked(form.local_echo)
                    .on_is_checked_changed(on_echo),
                CheckBox::new()
                    .grid_column(2)
                    .content("Send CRLF (\\r\\n)")
                    .is_checked(form.send_crlf)
                    .on_is_checked_changed(on_crlf),
            ))
            .into(),
    );

    if !form.error.is_empty() {
        children.push(
            TextBlock::new()
                .text(&form.error)
                .font_size(12.0)
                .foreground(Brush::Solid(ACCENT_RED))
                .text_wrapping(TextWrapping::Wrap)
                .into(),
        );
    }

    acrylic_modal(
        "Serial Port Connection",
        460.0,
        StackPanel::new().spacing(10.0).children(children),
        Some("Connect"),
        None,
        "Cancel",
        pal,
        on_closed,
    )
}


