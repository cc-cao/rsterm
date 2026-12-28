use crate::model::{
    AppData, AppSettings, FontWeightChoice, HostConfig, LogMode, QuickCommand, ThemeId, UiThemeMode,
};
use crate::storage::{
    enumerate_font_families, load_app_data, protect_password, save_app_data, unprotect_password,
    upsert_known_host,
};
use crate::terminal::keys::{encode_character, encode_key_down};
use crate::terminal::pty::{LocalPty, PtyEvent};
use crate::terminal::renderer::TerminalRenderer;
use crate::terminal::serial::{SerialConfig, SerialEvent, SerialParity, SerialSession, list_serial_ports};
use crate::terminal::ssh::{SshEvent, connect_ssh};
use crate::terminal::{Backend, CellPos, ConnectionState, LogRecorder, Selection, TerminalTab};
use crate::ui::dialogs::{
    HostForm, HostKeyPrompt, LogStartForm, PasswordPromptForm, QuickCommandForm, SERIAL_BAUDS, SERIAL_DATA_BITS, SERIAL_STOP_BITS, SerialForm,
    build_host_modal, build_host_key_modal, build_log_start_modal, build_new_connection_modal,
    build_password_prompt_modal, build_quick_cmd_modal, build_serial_modal, build_settings_modal,
};
use crate::ui::sftp_window::{SftpWindow, SftpWindowInput};
use crate::ui::theme::*;
use crate::win32;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use uuid::Uuid;
use windows_reactor::*;

const TAB_TARGET_WIDTH: f64 = 152.0;
const QUICK_PANEL_WIDTH: f64 = 276.0;
const CURSOR_BLINK_MS: u128 = 530;

fn quick_cmd_preview(command: &str) -> String {
    command
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

enum BgEvent {
    Wheel(i16, i32, i32),
    PtyData { tab_id: String, bytes: Vec<u8> },
    PtyClosed { tab_id: String, reason: String },
    Ssh { tab_id: String, event: SshEvent },
}

enum ActiveDialog {
    NewConnection,
    Serial(SerialForm),
    Host(HostForm),
    Settings(AppSettings),
    QuickCmd(QuickCommandForm),
    LogStart(LogStartForm),
    HostKey(HostKeyPrompt),
    PasswordPrompt(PasswordPromptForm),
}

#[derive(Clone)]
pub struct AppRuntime(pub tokio::runtime::Handle);

impl PartialEq for AppRuntime {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

pub enum Msg {
    Noop,
    InitWindow,
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    WindowWheel(i16, i32, i32),

    SurfaceEvent(SwapChainPanelEvent),
    SwapChainBound,
    
    TermKeyDown(KeyEventInfo),
    TermChar(CharacterEventInfo),
    TermPointerDown(PointerEventInfo),
    TermPointerMove(PointerEventInfo),
    TermPointerUp,

    NewLocalTab,
    SelectTab(String),
    CloseTab(String),
    ConnectHost(String),
    OpenNewConnectionDialog,
    NewConnDialogClosed,
    ToggleUiTheme,
    SystemColorScheme(ColorScheme),
    OpenNewHostDialog,
    OpenSerialDialog,
    SerialPortSelect(Option<usize>),
    SerialPortText(Rc<str>),
    SerialRefreshPorts,
    SerialBaud(Option<usize>),
    SerialDataBits(Option<usize>),
    SerialParityChanged(Option<usize>),
    SerialStopBits(Option<usize>),
    SerialEcho(Option<bool>),
    SerialCrlf(Option<bool>),
    ToggleActiveSerialEcho,
    ToggleActiveSerialCrlf,
    SerialDialogClosed(ContentDialogResult),
    OpenEditHostDialog(String),
    DeleteHost(String),

    OpenSettingsDialog,
    ToggleQuickPanel,
    OpenSftpWindow,
    ToggleLog,

    OpenAddQuickCmd,
    OpenEditQuickCmd(String),
    DeleteQuickCmd(String),
    RunQuickCmd(String),
    PasteQuickCmd(String),

    PtyData { tab_id: String, bytes: Vec<u8> },
    PtyClosed { tab_id: String, reason: String },
    
    RenderTick,

    // Dialog field updates
    HostName(Rc<str>),
    HostAddr(Rc<str>),
    HostPort(Rc<str>),
    HostUser(Rc<str>),
    HostPassword(Rc<str>),
    HostSavePw(Option<bool>),
    HostDialogClosed(ContentDialogResult),

    SettingsFont(Option<usize>),
    SettingsSize(f64),
    SettingsWeight(Option<usize>),
    SettingsBoldText(Option<bool>),
    SettingsTheme(Option<usize>),
    SettingsDialogClosed(ContentDialogResult),

    QuickName(Rc<str>),
    QuickCmdText(Rc<str>),
    QuickNewline(Option<bool>),
    QuickDialogClosed(ContentDialogResult),

    LogPath(Rc<str>),
    LogBrowse,
    LogModeChanged(Option<usize>),
    LogDialogClosed(ContentDialogResult),

    HostKeyDialogClosed(ContentDialogResult),
    PasswordPromptChanged(Rc<str>),
    PasswordPromptClosed(ContentDialogResult),
}

pub struct MainWindow {
    data: AppData,
    fonts: Vec<String>,
    runtime: tokio::runtime::Handle,

    tabs: Vec<TerminalTab>,
    active_tab: Option<String>,
    local_counter: usize,
    quick_panel_open: bool,
    maximized: bool,
    system_is_dark: bool,
    wheel_accum: i32,
    pending_focus: bool,

    dialog: Option<ActiveDialog>,
    pending_host_key_tx: Rc<RefCell<Option<oneshot::Sender<bool>>>>,
    pending_ssh_events: Vec<HostKeyPrompt>,

    panel_ref: ElementRef<SwapChainPanel>,
    focus_ref: ElementRef<Button>,
    _surface_obs: ElementObservation,
    renderer: Option<TerminalRenderer>,
    swap_chain_bound: bool,
    dirty: bool,
    cursor_blink_epoch: Instant,
    cursor_visible: bool,
    _render_timer: Option<ComponentTimer>,

    #[allow(dead_code)] sidebar_w: f64,
    window_w: f64,
    toast: Option<String>,
    bg_tx: mpsc::Sender<BgEvent>,
    bg_rx: Mutex<mpsc::Receiver<BgEvent>>,
    }

impl Component for MainWindow {
    type Input = AppRuntime;
    type Message = Msg;

    fn create(runtime: &AppRuntime, context: &ComponentContext<Self>) -> Self {
        let data = load_app_data();
        let fonts = enumerate_font_families();
        let panel_ref = ElementRef::<SwapChainPanel>::new();
        let focus_ref = ElementRef::<Button>::new();

        let obs_sender = context.sender();
        let surface_obs = panel_ref.observe_surface_metrics(move |ev| {
            let _ = obs_sender.send(Msg::SurfaceEvent(ev));
        });

        let renderer = TerminalRenderer::new().ok();

        let (bg_tx, bg_rx) = mpsc::channel::<BgEvent>();
        let wheel_tx = bg_tx.clone();
        let _ = context.run_window(move |handle| {
            let raw = handle.as_raw();
            win32::make_window_borderless(raw, false);
            let tx = wheel_tx.clone();
            win32::register_wheel_callback(
                raw,
                Box::new(move |delta, x, y| {
                    let _ = tx.send(BgEvent::Wheel(delta, x, y));
                }),
            );
            Msg::InitWindow
        });

        // Start with a fresh local PowerShell tab ready to use
        let _ = context.sender().send(Msg::NewLocalTab);
        let timer = context.set_local_timeout(Duration::from_millis(32), || Msg::RenderTick);

        Self {
            data,
            fonts,
            runtime: runtime.0.clone(),
            tabs: Vec::new(),
            active_tab: None,
            local_counter: 0,
            quick_panel_open: true,
            maximized: false,
            system_is_dark: win32::detect_system_dark_mode(),
            wheel_accum: 0,
            pending_focus: false,
            dialog: None,
            pending_host_key_tx: Rc::new(RefCell::new(None)),
            pending_ssh_events: Vec::new(),
            panel_ref,
            focus_ref,
            _surface_obs: surface_obs,
            renderer,
            swap_chain_bound: false,
            dirty: true,
            cursor_blink_epoch: Instant::now(),
            cursor_visible: true,
            _render_timer: Some(timer),
            sidebar_w: 0.0,
            window_w: 1280.0,
            toast: None,
            bg_tx,
            bg_rx: Mutex::new(bg_rx),
            }
    }

    fn update(&mut self, msg: Msg, context: &ComponentContext<Self>) {
        match msg {
            Msg::Noop | Msg::InitWindow | Msg::SwapChainBound => {
                if matches!(msg, Msg::SwapChainBound) {
                    self.swap_chain_bound = true;
                    self.dirty = true;
                    self.render_now();
                }
            }
            Msg::WindowDrag => {
                let _ = context.run_window(|h| {
                    win32::start_drag(h.as_raw());
                    Msg::Noop
                });
            }
            Msg::WindowMinimize => {
                let _ = context.run_window(|h| {
                    win32::minimize_window(h.as_raw());
                    Msg::Noop
                });
            }
            Msg::WindowToggleMaximize => {
                let _ = context.run_window(|h| {
                    let _ = win32::toggle_maximize_window(h.as_raw());
                    Msg::Noop
                });
                self.maximized = !self.maximized;
            }
            Msg::WindowClose => {
                let _ = context.run_window(|h| {
                    win32::unregister_wheel_callback(h.as_raw());
                    Msg::Noop
                });
                let _ = context.close_window();
            }
            Msg::WindowWheel(delta, x, y) => {
                if self.dialog.is_some() {
                    return;
                }
                let header_h = self.header_height();
                if (y as f64) < header_h {
                    return;
                }
                let right_edge = if self.quick_panel_open {
                    self.window_w - QUICK_PANEL_WIDTH - 14.0
                } else {
                    self.window_w
                };
                if (x as f64) >= 0.0 && (x as f64) <= right_edge {
                    self.wheel_accum += delta as i32;
                    // Standard mouse wheel notch = 120 -> 3 lines; touchpad streams smaller deltas cleanly
                    let lines = (self.wheel_accum / 40).clamp(-12, 12);
                    if lines != 0 {
                        self.wheel_accum -= lines * 40;
                        if let Some(tab) = self.active_tab_mut() {
                            tab.scroll_by(lines);
                            self.dirty = true;
                        }
                    }
                }
            }
            Msg::SurfaceEvent(SwapChainPanelEvent::Metrics {
                width,
                height,
                scale_x,
                scale_y,
                ..
            }) => {
                self.window_w = width;
                let mut new_sc = None;
                let mut grid = None;
                if let Some(renderer) = &mut self.renderer {
                    renderer.ensure_fonts(&self.data.settings);
                    if let Ok(sc_opt) = renderer.ensure_surface(width, height, scale_x, scale_y) {
                        new_sc = sc_opt;
                    }
                    grid = Some(renderer.grid_size());
                }
                if let Some(sc) = new_sc {
                    let s = context.sender();
                    let _ = self.panel_ref.request_set_swap_chain(sc, move |_| {
                        let _ = s.send(Msg::SwapChainBound);
                    });
                }
                if let Some((cols, rows)) = grid {
                    for tab in &mut self.tabs {
                        tab.resize(cols, rows);
                    }
                }
                self.dirty = true;
                self.render_now();
            }
            Msg::SurfaceEvent(SwapChainPanelEvent::Rendering) => {}
            
            Msg::TermKeyDown(info) => self.handle_key_down(&info),
            Msg::TermChar(info) => self.handle_char(&info),
            Msg::TermPointerDown(info) => {
                if info.is_right_button_pressed {
                    if let Some(text) = win32::get_clipboard_text()
                        && let Some(tab) = self.active_tab()
                    {
                        tab.send_bytes(text.as_bytes());
                    }
                    return;
                }
                let Some(pos) = self.hit_test_active(info.x, info.y) else {
                    return;
                };
                if let Some(tab) = self.active_tab_mut() {
                    tab.selection = Some(Selection {
                        start: pos,
                        end: pos,
                    });
                    tab.selecting = true;
                    self.dirty = true;
                }
            }
            Msg::TermPointerMove(info) => {
                if !info.is_left_button_pressed {
                    return;
                }
                let Some(pos) = self.hit_test_active(info.x, info.y) else {
                    return;
                };
                if let Some(tab) = self.active_tab_mut()
                    && tab.selecting
                    && let Some(sel) = &mut tab.selection
                {
                    sel.end = pos;
                    self.dirty = true;
                }
            }
            Msg::TermPointerUp => {
                let _ = self.focus_ref.request_focus();
                if let Some(tab) = self.active_tab_mut() {
                    tab.selecting = false;
                }
            }
            Msg::OpenNewConnectionDialog => {
                self.dialog = Some(ActiveDialog::NewConnection);
            }
            Msg::NewConnDialogClosed => {
                if matches!(self.dialog, Some(ActiveDialog::NewConnection)) {
                    self.dialog = None;
                }
            }
            Msg::ToggleUiTheme => {
                let currently_dark = self.effective_dark();
                self.data.settings.ui_theme = if currently_dark {
                    UiThemeMode::Light
                } else {
                    UiThemeMode::Dark
                };
                let new_dark = self.effective_dark();
                let _ = context.run_window(move |h| {
                    win32::set_window_dark_mode(h.as_raw(), new_dark);
                    Msg::Noop
                });
                let _ = save_app_data(&self.data);
                self.dirty = true;
            }
            Msg::SystemColorScheme(scheme) => {
                let dark = scheme == ColorScheme::Dark;
                if self.system_is_dark != dark {
                    self.system_is_dark = dark;
                    if self.data.settings.ui_theme == UiThemeMode::System {
                        let _ = context.run_window(move |h| {
                            win32::set_window_dark_mode(h.as_raw(), dark);
                            Msg::Noop
                        });
                        self.dirty = true;
                    }
                }
            }
            Msg::NewLocalTab => {
                if matches!(self.dialog, Some(ActiveDialog::NewConnection)) {
                    self.dialog = None;
                }
                self.spawn_local_tab(context);
            }
            Msg::SelectTab(id) => {
                self.active_tab = Some(id);
                self.dirty = true;
                self.pending_focus = true;
            }
            Msg::CloseTab(id) => {
                if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                    let removed = self.tabs.remove(pos);
                    match removed.backend {
                        Backend::Ssh(Some(handle)) => handle.close(),
                        Backend::Serial(serial) => serial.close(),
                        _ => {}
                    }
                    if self.active_tab.as_deref() == Some(id.as_str()) {
                        self.active_tab = self
                            .tabs
                            .get(pos.saturating_sub(1))
                            .or_else(|| self.tabs.first())
                            .map(|t| t.id.clone());
                    }
                    self.dirty = true;
                }
            }
            Msg::ConnectHost(host_id) => {
                if matches!(self.dialog, Some(ActiveDialog::NewConnection)) {
                    self.dialog = None;
                }
                let Some(host) = self.data.hosts.iter().find(|h| h.id == host_id).cloned() else {
                    return;
                };
                if let Some(enc) = &host.encrypted_password
                    && !enc.is_empty()
                    && let Ok(pw) = unprotect_password(enc)
                {
                    self.spawn_ssh_tab(host, pw, context);
                } else {
                    self.dialog = Some(ActiveDialog::PasswordPrompt(PasswordPromptForm {
                        host_id: host.id.clone(),
                        label: format!("{}@{}:{}", host.username, host.host, host.port),
                        password: String::new(),
                    }));
                }
            }
            Msg::OpenSerialDialog => {
                self.dialog = Some(ActiveDialog::Serial(SerialForm::new(list_serial_ports())));
            }
            Msg::OpenNewHostDialog => {
                if matches!(self.dialog, Some(ActiveDialog::NewConnection)) {
                    self.dialog = None;
                }
                self.dialog = Some(ActiveDialog::Host(HostForm::default()));
            }
            Msg::OpenEditHostDialog(host_id) => {
                if let Some(h) = self.data.hosts.iter().find(|h| h.id == host_id) {
                    self.dialog = Some(ActiveDialog::Host(HostForm {
                        editing_id: Some(h.id.clone()),
                        name: h.name.clone(),
                        host: h.host.clone(),
                        port: h.port.to_string(),
                        username: h.username.clone(),
                        password: String::new(),
                        save_password: h.save_password,
                        error: String::new(),
                    }));
                }
            }
            Msg::DeleteHost(host_id) => {
                self.data.hosts.retain(|h| h.id != host_id);
                let _ = save_app_data(&self.data);
            }
            Msg::OpenSettingsDialog => {
                self.dialog = Some(ActiveDialog::Settings(self.data.settings.clone()));
            }
            Msg::ToggleActiveSerialEcho => {
                if let Some(tab) = self.active_tab_mut() && tab.is_serial {
                    tab.serial_echo = !tab.serial_echo;
                    let s = if tab.serial_echo { "ON" } else { "OFF" };
                    tab.feed_output(format!("\r\n\x1b[36m[Local Echo: {s}]\x1b[0m\r\n").as_bytes());
                    self.dirty = true;
                }
                self.pending_focus = true;
            }
            Msg::ToggleActiveSerialCrlf => {
                if let Some(tab) = self.active_tab_mut() && tab.is_serial {
                    tab.serial_crlf = !tab.serial_crlf;
                    let s = if tab.serial_crlf { "CRLF (\\r\\n)" } else { "CR (\\r)" };
                    tab.feed_output(format!("\r\n\x1b[36m[Line Ending: {s}]\x1b[0m\r\n").as_bytes());
                    self.dirty = true;
                }
                self.pending_focus = true;
            }
            Msg::ToggleQuickPanel => {
                self.quick_panel_open = !self.quick_panel_open;
                if !self.quick_panel_open {
                    self.pending_focus = true;
                }
                self.dirty = true;
            }
            Msg::OpenSftpWindow => {
                let Some(tab) = self.active_tab() else { return };
                if let Some(ssh) = tab.ssh_handle() {
                    let input = SftpWindowInput {
                        title: tab.title.clone(),
                        ssh,
                        runtime: self.runtime.clone(),
                    };
                    let policy = WindowPolicy::new()
                        .title(format!("SFTP - {}", tab.title))
                        .client_size(980.0, 620.0)
                        .minimum_client_size(720.0, 420.0);
                    let _ = context.open_window_with_policy::<SftpWindow>(input, policy);
                } else {
                    self.toast = Some("SSH session is not connected yet.".into());
                }
            }
            Msg::ToggleLog => {
                let Some(active_id) = self.active_tab.clone() else { return };
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == active_id) else { return };
                if let Some(logger) = tab.logger.take() {
                    self.toast = Some(format!("Stopped logging to {}", logger.path));
                } else {
                    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
                    let safe_title: String = tab
                        .title
                        .chars()
                        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                        .collect();
                    let default_path = dirs::document_dir()
                        .unwrap_or_else(|| std::path::PathBuf::from("."))
                        .join(format!("rsterm_{safe_title}_{stamp}.log"))
                        .to_string_lossy()
                        .to_string();
                    self.dialog = Some(ActiveDialog::LogStart(LogStartForm {
                        tab_id: active_id,
                        path: default_path,
                        mode: LogMode::PlainText,
                        error: String::new(),
                    }));
                }
            }
            Msg::OpenAddQuickCmd => {
                self.dialog = Some(ActiveDialog::QuickCmd(QuickCommandForm::default()));
            }
            Msg::OpenEditQuickCmd(id) => {
                if let Some(q) = self.data.quick_commands.iter().find(|q| q.id == id) {
                    self.dialog = Some(ActiveDialog::QuickCmd(QuickCommandForm {
                        editing_id: Some(q.id.clone()),
                        name: q.name.clone(),
                        command: q.command.clone(),
                        append_newline: q.append_newline,
                        error: String::new(),
                    }));
                }
            }
            Msg::DeleteQuickCmd(id) => {
                self.data.quick_commands.retain(|q| q.id != id);
                let _ = save_app_data(&self.data);
            }
            Msg::RunQuickCmd(id) => {
                if let Some((mut text, append_nl)) = self.data.quick_commands.iter().find(|q| q.id == id).map(|q| (q.command.clone(), q.append_newline)) {
                    if let Some(tab) = self.active_tab_mut() {
                        if append_nl && !text.ends_with('\n') && !text.ends_with('\r') {
                            if tab.is_serial && tab.serial_crlf {
                                text.push_str("\r\n");
                            } else {
                                text.push('\r');
                            }
                        }
                        tab.send_bytes(text.as_bytes());
                        if tab.is_serial && tab.serial_echo {
                            tab.feed_output(text.as_bytes());
                            self.dirty = true;
                        }
                    }
                }
                let _ = self.focus_ref.request_focus();
            }
            Msg::PasteQuickCmd(id) => {
                if let Some(q) = self.data.quick_commands.iter().find(|q| q.id == id)
                    && let Some(tab) = self.active_tab()
                {
                    tab.send_bytes(q.command.as_bytes());
                }
                let _ = self.focus_ref.request_focus();
            }
            Msg::PtyData { tab_id, bytes } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.feed_output(&bytes);
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
            Msg::PtyClosed { tab_id, reason } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.state = ConnectionState::Disconnected;
                    tab.status_text = reason.clone();
                    tab.feed_output(format!("\r\n\x1b[33m[{reason}]\x1b[0m\r\n").as_bytes());
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
            
            Msg::RenderTick => {
                let events: Vec<BgEvent> = self
                    .bg_rx
                    .lock()
                    .ok()
                    .map(|rx| rx.try_iter().collect())
                    .unwrap_or_default();
                for ev in events {
                    match ev {
                        BgEvent::Wheel(delta, x, y) => self.update(Msg::WindowWheel(delta, x, y), context),
                        BgEvent::PtyData { tab_id, bytes } => self.update(Msg::PtyData { tab_id, bytes }, context),
                        BgEvent::PtyClosed { tab_id, reason } => self.update(Msg::PtyClosed { tab_id, reason }, context),
                        BgEvent::Ssh { tab_id, event } => self.handle_ssh_event(tab_id, event),
                    }
                }
                // Smooth zero-deadlock window drag update
                
                if self.pending_focus && self.dialog.is_none() {
                    self.pending_focus = false;
                    let _ = self.focus_ref.request_focus();
                }
                let blink_visible = (self.cursor_blink_epoch.elapsed().as_millis() / CURSOR_BLINK_MS) % 2 == 0;
                if blink_visible != self.cursor_visible {
                    self.cursor_visible = blink_visible;
                    if self.active_tab().is_some_and(|t| {
                        let screen = t.parser.screen();
                        screen.scrollback() == 0 && !screen.hide_cursor()
                    }) {
                        self.dirty = true;
                    }
                }
                if self.dirty {
                    self.render_now();
                }
                self._render_timer = Some(context.set_local_timeout(Duration::from_millis(33), || Msg::RenderTick));
            }
            _ => self.handle_dialog_msg(msg, context),
        }
    }
    fn view(&self, _input: &AppRuntime, context: &mut ViewContext<Self>) -> View {
        context.on_color_scheme(context.callback(Msg::SystemColorScheme));
        let is_dark = self.effective_dark();
        let pal = UiPalette::for_dark(is_dark);
        context.window_title("rsterm");
        context.window_visuals(
            {
            // Leave WinUI backdrop as None so DWM DWMSBT_TRANSIENTWINDOW (Acrylic) set in win32::make_window_borderless renders cleanly.
            let mut v = WindowVisuals::new()
                .theme(match self.data.settings.ui_theme {
                    UiThemeMode::System => WindowTheme::System,
                    UiThemeMode::Light => WindowTheme::Light,
                    UiThemeMode::Dark => WindowTheme::Dark,
                });
            if std::path::Path::new("assets/rsterm.ico").exists() {
                v = v.icon("assets/rsterm.ico");
            }
            v
        },
        );

        let header_h = self.header_height();
        let terminal_area = self.build_terminal_area(context, header_h);
        let top_bar = self.build_top_tab_bar(context, &pal);

        // Use WinUI's DesktopAcrylic backdrop layer so the main window gets the same dark/light tinted frosted Acrylic look as the floating panel & dialogs.
        let mut layers: Vec<View> = vec![
            SystemBackdropElement::new()
                .system_backdrop(SystemBackdrop::Acrylic)
                .into(),
            terminal_area.into(),
            top_bar.into(),
        ];
        layers.push(self.build_floating_quick_panel(context, header_h, &pal).into());
        layers.push(self.build_top_right_controls(context, &pal).into());

        if let Some(modal) = self.build_active_modal(context, &pal) {
            layers.push(modal);
        }
        Grid::new().children(layers).into()
    }
}

impl MainWindow {
    fn effective_dark(&self) -> bool {
        match self.data.settings.ui_theme {
            UiThemeMode::System => self.system_is_dark,
            UiThemeMode::Light => false,
            UiThemeMode::Dark => true,
        }
    }

    /// Computes how many columns fit in the wrapping top tab bar row.
    fn tabs_per_row(&self) -> usize {
        let right_reserve = match self.active_tab() { Some(t) if t.is_ssh => 356.0, Some(t) if t.is_serial => 418.0, _ => 320.0 };
        let avail = (self.window_w - 16.0 - right_reserve).max(TAB_TARGET_WIDTH);
        (avail / TAB_TARGET_WIDTH).floor().max(1.0) as usize
    }

    fn header_height(&self) -> f64 {
        let per_row = self.tabs_per_row();
        let rows = if self.tabs.is_empty() {
            1
        } else {
            self.tabs.len().div_ceil(per_row)
        };
        rows as f64 * TOP_BAR_HEIGHT
    }

    fn active_tab(&self) -> Option<&TerminalTab> {
        let id = self.active_tab.as_deref()?;
        self.tabs.iter().find(|t| t.id == id)
    }

    fn active_tab_mut(&mut self) -> Option<&mut TerminalTab> {
        let id = self.active_tab.as_deref()?.to_string();
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn current_grid(&self) -> (u16, u16) {
        self.renderer
            .as_ref()
            .map(|r| r.grid_size())
            .unwrap_or((100, 30))
    }

    fn hit_test_active(&self, x: f64, y: f64) -> Option<CellPos> {
        let renderer = self.renderer.as_ref()?;
        let tab = self.active_tab()?;
        let (row, col) = renderer.hit_test_cell(x, y, tab.cols, tab.rows);
        Some(CellPos { row, col })
    }

    fn reset_cursor_blink(&mut self) {
        self.cursor_blink_epoch = Instant::now();
        self.cursor_visible = true;
    }

    fn render_now(&mut self) {
        if !self.swap_chain_bound {
            return;
        }
        let pad_y = self.header_height() as f32 + 6.0;
        let is_dark = self.effective_dark();
        let active_id = self.active_tab.as_deref();
        let tab = active_id.and_then(|id| self.tabs.iter().find(|t| t.id == id));
        if let Some(renderer) = &mut self.renderer {
            renderer.padding_y = pad_y;
            renderer.render(tab, &self.data.settings, is_dark, self.cursor_visible);
        }
        self.dirty = false;
    }

    fn spawn_local_tab(&mut self, _context: &ComponentContext<Self>) {
        self.local_counter += 1;
        let id = Uuid::new_v4().to_string();
        let title = format!("PowerShell {}", self.local_counter);
        let (cols, rows) = self.current_grid();
        let tx = self.bg_tx.clone();
        let tid = id.clone();
        match LocalPty::spawn_powershell(cols, rows, move |ev| match ev {
            PtyEvent::Data(bytes) => {
                let _ = tx.send(BgEvent::PtyData { tab_id: tid.clone(), bytes });
            }
            PtyEvent::Closed(reason) => {
                let _ = tx.send(BgEvent::PtyClosed { tab_id: tid.clone(), reason });
            }
        }) {
            Ok(pty) => {
                self.tabs.push(TerminalTab::new_local(
                    id.clone(),
                    title,
                    pty,
                    cols,
                    rows,
                    self.data.settings.scrollback_lines,
                ));
                self.active_tab = Some(id);
                self.dirty = true;
                let _ = self.focus_ref.request_focus();
            }
            Err(e) => self.toast = Some(e),
        }
    }

    fn spawn_serial_tab(&mut self, cfg: SerialConfig) -> Result<(), String> {
        let id = Uuid::new_v4().to_string();
        let title = format!("{} @ {}", cfg.port, cfg.baud_rate);
        let (cols, rows) = self.current_grid();
        let tx = self.bg_tx.clone();
        let tid = id.clone();
        let session = SerialSession::open(&cfg, move |ev| match ev {
            SerialEvent::Data(bytes) => {
                let _ = tx.send(BgEvent::PtyData { tab_id: tid.clone(), bytes });
            }
            SerialEvent::Error(err) => {
                let _ = tx.send(BgEvent::PtyData {
                    tab_id: tid.clone(),
                    bytes: format!("\r\n\x1b[31m[{err}]\x1b[0m\r\n").into_bytes(),
                });
            }
            SerialEvent::Closed(reason) => {
                let _ = tx.send(BgEvent::PtyClosed { tab_id: tid.clone(), reason });
            }
        })?;
        let mut tab = TerminalTab::new_serial(
            id.clone(),
            title,
            session,
            cols,
            rows,
            self.data.settings.scrollback_lines,
            cfg.local_echo,
            cfg.send_crlf,
        );
        let p_ch = match cfg.parity {
            SerialParity::None => 'N',
            SerialParity::Even => 'E',
            SerialParity::Odd => 'O',
        };
        let e_txt = if cfg.local_echo { "ON" } else { "OFF" };
        let nl_txt = if cfg.send_crlf { "CRLF" } else { "CR" };
        let banner = format!(
            "\x1b[32m[Serial connected: {} @ {} {}{}{} | DTR/RTS=ON | Echo={e_txt} | EOL={nl_txt}]\x1b[0m\r\n",
            cfg.port, cfg.baud_rate, cfg.data_bits, p_ch, cfg.stop_bits
        );
        tab.feed_output(banner.as_bytes());
        self.tabs.push(tab);
        self.active_tab = Some(id);
        self.dirty = true;
        self.pending_focus = true;
        Ok(())
    }

    fn spawn_ssh_tab(&mut self, host: HostConfig, password: String, _context: &ComponentContext<Self>) {
        let id = Uuid::new_v4().to_string();
        let (cols, rows) = self.current_grid();
        self.tabs.push(TerminalTab::new_ssh(
            id.clone(),
            host.clone(),
            cols,
            rows,
            self.data.settings.scrollback_lines,
        ));
        self.active_tab = Some(id.clone());
        self.dirty = true;
        let _ = self.focus_ref.request_focus();

        let tx = self.bg_tx.clone(); let known_hosts = self.data.known_hosts.clone();
        connect_ssh(
            &self.runtime,
            host.host,
            host.port,
            host.username,
            password,
            known_hosts,
            cols,
            rows,
            move |event| {
                let _ = tx.send(BgEvent::Ssh { tab_id: id.clone(), event });
            },
        );
    }

    fn handle_ssh_event(&mut self, tab_id: String, event: SshEvent) {
        match event {
            SshEvent::Data(bytes) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.feed_output(&bytes);
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
            SshEvent::Status(text) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.status_text = text.clone();
                    tab.feed_output(format!("\x1b[36m{text}\x1b[0m\r\n").as_bytes());
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
            SshEvent::Connected { handle } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.state = ConnectionState::Connected;
                    tab.status_text = "Connected".into();
                    handle.resize(tab.cols, tab.rows);
                    tab.backend = Backend::Ssh(Some(handle));
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
            SshEvent::VerifyHostKey {
                host,
                port,
                algorithm,
                fingerprint,
                old_fingerprint,
                respond,
            } => {
                let prompt = HostKeyPrompt { tab_id, host, port, algorithm, fingerprint, old_fingerprint };
                if self.dialog.is_none() {
                    *self.pending_host_key_tx.borrow_mut() = Some(respond);
                    self.dialog = Some(ActiveDialog::HostKey(prompt));
                } else {
                    let _ = respond.send(false);
                    self.pending_ssh_events.push(prompt);
                }
            }
            SshEvent::Error(err) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.state = ConnectionState::Error;
                    tab.status_text = err.clone();
                    tab.feed_output(format!("\r\n\x1b[31m[Error] {err}\x1b[0m\r\n").as_bytes());
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
            SshEvent::Closed(reason) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.state = ConnectionState::Disconnected;
                    tab.status_text = reason.clone();
                    tab.backend = Backend::Ssh(None);
                    tab.feed_output(format!("\r\n\x1b[33m[{reason}]\x1b[0m\r\n").as_bytes());
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        self.dirty = true;
                    }
                }
            }
        }
    }

    fn handle_key_down(&mut self, info: &KeyEventInfo) {
        let ctrl_s = info.modifiers.contains(InputModifiers::CONTROL);
        let shift_s = info.modifiers.contains(InputModifiers::SHIFT);
        if shift_s && !ctrl_s && info.key.0 == 0x21 {
            if let Some(tab) = self.active_tab_mut() {
                let step = (tab.rows as i32).saturating_sub(2).max(1);
                tab.scroll_by(step);
                self.dirty = true;
            }
            return;
        }
        if shift_s && !ctrl_s && info.key.0 == 0x22 {
            if let Some(tab) = self.active_tab_mut() {
                let step = (tab.rows as i32).saturating_sub(2).max(1);
                tab.scroll_by(-step);
                self.dirty = true;
            }
            return;
        }
        let ctrl = info.modifiers.contains(InputModifiers::CONTROL);
        let shift = info.modifiers.contains(InputModifiers::SHIFT);
        let vk = info.key.0;

        if ctrl && vk == 0x56 {
            if let Some(text) = win32::get_clipboard_text()
                && let Some(tab) = self.active_tab_mut()
            {
                tab.scroll_to_bottom();
                tab.send_bytes(text.as_bytes());
                self.reset_cursor_blink();
                self.dirty = true;
            }
            return;
        }
        if ctrl && vk == 0x43
            && let Some(tab) = self.active_tab_mut()
            && (shift || tab.selection.is_some_and(|s| !s.is_empty()))
            && let Some(text) = tab.selected_text()
        {
            let _ = win32::set_clipboard_text(&text);
            tab.selection = None;
            self.dirty = true;
            return;
        }

        let app_cursor = self.active_tab().is_some_and(|t| t.parser.screen().application_cursor());
        if let Some(bytes) = encode_key_down(info, app_cursor)
            && let Some(tab) = self.active_tab_mut()
        {
            tab.scroll_to_bottom();
            tab.selection = None;
            if tab.is_serial && bytes == b"\r" {
                let tx_bytes: &[u8] = if tab.serial_crlf { b"\r\n" } else { b"\r" };
                tab.send_bytes(tx_bytes);
                if tab.serial_echo {
                    tab.feed_output(b"\r\n");
                }
            } else if tab.is_serial && bytes == b"\x7f" {
                tab.send_bytes(&bytes);
                if tab.serial_echo {
                    tab.feed_output(b"\x08 \x08");
                }
            } else {
                tab.send_bytes(&bytes);
            }
            self.reset_cursor_blink();
            self.dirty = true;
        }
    }

    fn handle_char(&mut self, info: &CharacterEventInfo) {
        let Some(tab) = self.active_tab_mut() else { return };
        if let Some(bytes) = encode_character(info, &mut tab.pending_surrogate) {
            tab.scroll_to_bottom();
            tab.selection = None;
            tab.send_bytes(&bytes);
            if tab.is_serial && tab.serial_echo {
                tab.feed_output(&bytes);
            }
            self.reset_cursor_blink();
            self.dirty = true;
        }
    }
    fn handle_dialog_msg(&mut self, msg: Msg, context: &ComponentContext<Self>) {
        match msg {
            Msg::HostName(v) => if let Some(ActiveDialog::Host(f)) = &mut self.dialog { f.name = v.to_string(); },
            Msg::HostAddr(v) => if let Some(ActiveDialog::Host(f)) = &mut self.dialog { f.host = v.to_string(); },
            Msg::HostPort(v) => if let Some(ActiveDialog::Host(f)) = &mut self.dialog { f.port = v.to_string(); },
            Msg::HostUser(v) => if let Some(ActiveDialog::Host(f)) = &mut self.dialog { f.username = v.to_string(); },
            Msg::HostPassword(v) => if let Some(ActiveDialog::Host(f)) = &mut self.dialog { f.password = v.to_string(); },
            Msg::HostSavePw(v) => if let Some(ActiveDialog::Host(f)) = &mut self.dialog { f.save_password = v.unwrap_or(false); },
            Msg::HostDialogClosed(res) => {
                let Some(ActiveDialog::Host(mut form)) = self.dialog.take() else { return };
                if res == ContentDialogResult::None { return; }
                let addr = form.host.trim().to_string();
                let user = form.username.trim().to_string();
                let port: u16 = form.port.trim().parse().unwrap_or(0);
                if addr.is_empty() || user.is_empty() || port == 0 {
                    form.error = "Please enter valid host, port (1-65535), and username.".into();
                    self.dialog = Some(ActiveDialog::Host(form));
                    return;
                }
                let encrypted = if form.save_password && !form.password.is_empty() {
                    protect_password(&form.password).ok()
                } else {
                    None
                };
                let is_edit = form.editing_id.is_some();
                let connect_now = (!is_edit && res == ContentDialogResult::Primary)
                    || (is_edit && res == ContentDialogResult::Secondary);

                let saved_host = if let Some(edit_id) = form.editing_id {
                    if let Some(existing) = self.data.hosts.iter_mut().find(|h| h.id == edit_id) {
                        existing.name = if form.name.trim().is_empty() {
                            format!("{user}@{addr}")
                        } else {
                            form.name.trim().to_string()
                        };
                        existing.host = addr;
                        existing.port = port;
                        existing.username = user;
                        existing.save_password = form.save_password;
                        if !form.save_password {
                            existing.encrypted_password = None;
                        } else if encrypted.is_some() {
                            existing.encrypted_password = encrypted;
                        }
                        existing.clone()
                    } else {
                        return;
                    }
                } else {
                    let h = HostConfig::new(form.name.trim().to_string(), addr, port, user, encrypted, form.save_password);
                    self.data.hosts.push(h.clone());
                    h
                };
                let _ = save_app_data(&self.data);

                if connect_now {
                    let pw = if !form.password.is_empty() {
                        form.password
                    } else if let Some(enc) = &saved_host.encrypted_password {
                        unprotect_password(enc).unwrap_or_default()
                    } else {
                        String::new()
                    };
                    self.spawn_ssh_tab(saved_host, pw, context);
                }
            }
            Msg::SettingsFont(idx) => {
                if let (Some(ActiveDialog::Settings(s)), Some(i)) = (&mut self.dialog, idx)
                    && let Some(f) = self.fonts.get(i)
                {
                    s.font_family = f.clone();
                }
            }
            Msg::SettingsSize(v) => if let Some(ActiveDialog::Settings(s)) = &mut self.dialog { s.font_size = v.round(); },
            Msg::SettingsWeight(idx) => if let (Some(ActiveDialog::Settings(s)), Some(i)) = (&mut self.dialog, idx) { s.font_weight = FontWeightChoice::from_index(i); },
            Msg::SettingsBoldText(v) => if let Some(ActiveDialog::Settings(s)) = &mut self.dialog { s.bold_text = v.unwrap_or(false); },
            Msg::SettingsTheme(idx) => if let (Some(ActiveDialog::Settings(s)), Some(i)) = (&mut self.dialog, idx) { s.theme = ThemeId::from_index(i); },
            Msg::SettingsDialogClosed(res) => {
                let Some(ActiveDialog::Settings(new_settings)) = self.dialog.take() else { return };
                if res == ContentDialogResult::Primary {
                    self.data.settings = new_settings;
                    let _ = save_app_data(&self.data);
                    if let Some(renderer) = &mut self.renderer {
                        renderer.ensure_fonts(&self.data.settings);
                        let (cols, rows) = renderer.grid_size();
                        for tab in &mut self.tabs {
                            tab.resize(cols, rows);
                        }
                    }
                    self.dirty = true;
                }
            }
            Msg::QuickName(v) => if let Some(ActiveDialog::QuickCmd(f)) = &mut self.dialog { f.name = v.to_string(); },
            Msg::QuickCmdText(v) => if let Some(ActiveDialog::QuickCmd(f)) = &mut self.dialog { f.command = v.to_string(); },
            Msg::QuickNewline(v) => if let Some(ActiveDialog::QuickCmd(f)) = &mut self.dialog { f.append_newline = v.unwrap_or(false); },
            Msg::QuickDialogClosed(res) => {
                let Some(ActiveDialog::QuickCmd(mut form)) = self.dialog.take() else { return };
                if res != ContentDialogResult::Primary { return; }
                if form.command.trim().is_empty() {
                    form.error = "Command cannot be empty.".into();
                    self.dialog = Some(ActiveDialog::QuickCmd(form));
                    return;
                }
                let label = if form.name.trim().is_empty() {
                    form.command.lines().next().unwrap_or("Command").to_string()
                } else {
                    form.name.trim().to_string()
                };
                if let Some(edit_id) = form.editing_id {
                    if let Some(q) = self.data.quick_commands.iter_mut().find(|q| q.id == edit_id) {
                        q.name = label;
                        q.command = form.command;
                        q.append_newline = form.append_newline;
                    }
                } else {
                    self.data.quick_commands.push(QuickCommand::new(label, form.command, form.append_newline));
                }
                let _ = save_app_data(&self.data);
            }
            Msg::LogPath(v) => if let Some(ActiveDialog::LogStart(f)) = &mut self.dialog { f.path = v.to_string(); },
            Msg::LogBrowse => {
                if let Some(ActiveDialog::LogStart(f)) = &mut self.dialog {
                    let default_name = std::path::Path::new(&f.path)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "session.log".into());
                    if let Some(picked) = win32::pick_save_file(&default_name) {
                        f.path = picked.to_string_lossy().to_string();
                    }
                }
            }
            Msg::LogModeChanged(idx) => {
                if let (Some(ActiveDialog::LogStart(f)), Some(i)) = (&mut self.dialog, idx) {
                    f.mode = if i == 1 { LogMode::RawBytes } else { LogMode::PlainText };
                }
            }
            Msg::LogDialogClosed(res) => {
                let Some(ActiveDialog::LogStart(mut form)) = self.dialog.take() else { return };
                if res != ContentDialogResult::Primary { return; }
                if form.path.trim().is_empty() {
                    form.error = "Please enter a target file path.".into();
                    self.dialog = Some(ActiveDialog::LogStart(form));
                    return;
                }
                match LogRecorder::open(form.path.trim(), form.mode) {
                    Ok(rec) => {
                        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == form.tab_id) {
                            tab.logger = Some(rec);
                        }
                    }
                    Err(e) => {
                        form.error = e;
                        self.dialog = Some(ActiveDialog::LogStart(form));
                    }
                }
            }
            Msg::HostKeyDialogClosed(res) => {
                let Some(ActiveDialog::HostKey(prompt)) = self.dialog.take() else { return };
                let accepted = res == ContentDialogResult::Primary;
                if accepted {
                    upsert_known_host(
                        &mut self.data.known_hosts,
                        prompt.host,
                        prompt.port,
                        prompt.algorithm,
                        prompt.fingerprint,
                    );
                    let _ = save_app_data(&self.data);
                }
                if let Some(tx) = self.pending_host_key_tx.borrow_mut().take() {
                    let _ = tx.send(accepted);
                }
            }
            Msg::PasswordPromptChanged(v) => if let Some(ActiveDialog::PasswordPrompt(f)) = &mut self.dialog { f.password = v.to_string(); },
            Msg::SerialPortSelect(idx) => {
                if let (Some(ActiveDialog::Serial(f)), Some(i)) = (&mut self.dialog, idx)
                    && let Some(p) = f.ports.get(i)
                {
                    f.port_idx = i;
                    f.manual_port = p.clone();
                }
            }
            Msg::SerialPortText(v) => if let Some(ActiveDialog::Serial(f)) = &mut self.dialog { f.manual_port = v.to_string(); },
            Msg::SerialRefreshPorts => {
                if let Some(ActiveDialog::Serial(f)) = &mut self.dialog {
                    let ports = list_serial_ports();
                    if !ports.is_empty() && f.manual_port.trim().is_empty() {
                        f.manual_port = ports[0].clone();
                    }
                    f.ports = ports;
                    f.port_idx = 0;
                }
            }
            Msg::SerialBaud(idx) => if let (Some(ActiveDialog::Serial(f)), Some(i)) = (&mut self.dialog, idx) { f.baud_idx = i; },
            Msg::SerialDataBits(idx) => if let (Some(ActiveDialog::Serial(f)), Some(i)) = (&mut self.dialog, idx) { f.data_bits_idx = i; },
            Msg::SerialParityChanged(idx) => if let (Some(ActiveDialog::Serial(f)), Some(i)) = (&mut self.dialog, idx) { f.parity = SerialParity::from_index(i); },
            Msg::SerialStopBits(idx) => if let (Some(ActiveDialog::Serial(f)), Some(i)) = (&mut self.dialog, idx) { f.stop_bits_idx = i; },
            Msg::SerialEcho(v) => if let Some(ActiveDialog::Serial(f)) = &mut self.dialog { f.local_echo = v.unwrap_or(false); },
            Msg::SerialCrlf(v) => if let Some(ActiveDialog::Serial(f)) = &mut self.dialog { f.send_crlf = v.unwrap_or(false); },
            Msg::SerialDialogClosed(res) => {
                let Some(ActiveDialog::Serial(mut form)) = self.dialog.take() else { return };
                if res != ContentDialogResult::Primary { return; }
                let port = form.selected_port();
                if port.is_empty() {
                    form.error = "Please select or enter a serial port (e.g. COM3).".into();
                    self.dialog = Some(ActiveDialog::Serial(form));
                    return;
                }
                let cfg = SerialConfig {
                    port: port.clone(),
                    baud_rate: SERIAL_BAUDS.get(form.baud_idx).copied().unwrap_or(115200),
                    data_bits: SERIAL_DATA_BITS.get(form.data_bits_idx).copied().unwrap_or(8),
                    parity: form.parity,
                    stop_bits: SERIAL_STOP_BITS.get(form.stop_bits_idx).copied().unwrap_or(1),
                    local_echo: form.local_echo,
                    send_crlf: form.send_crlf,
                };
                if let Err(e) = self.spawn_serial_tab(cfg) {
                    form.error = e;
                    self.dialog = Some(ActiveDialog::Serial(form));
                }
            }
            Msg::PasswordPromptClosed(res) => {
                let Some(ActiveDialog::PasswordPrompt(form)) = self.dialog.take() else { return };
                if res != ContentDialogResult::Primary { return; }
                if let Some(host) = self.data.hosts.iter().find(|h| h.id == form.host_id).cloned() {
                    self.spawn_ssh_tab(host, form.password, context);
                }
            }
            _ => {}
        }
    }
    /// Full-width top bar: fixed `+` button (left) + equal-width wrapping tabs + draggable space.
    fn build_top_tab_bar(&self, context: &mut ViewContext<Self>, pal: &UiPalette) -> Border {
        let sender = context.sender();
        let per_row = self.tabs_per_row();
        let right_reserve = match self.active_tab() { Some(t) if t.is_ssh => 356.0, Some(t) if t.is_serial => 418.0, _ => 320.0 };

        

        // Equal-width wrapping tab rows (automatically expands downward!)
        let mut tab_rows: Vec<View> = Vec::new();
        if self.tabs.is_empty() {
            tab_rows.push(
                Border::new()
                    .height(TOP_BAR_HEIGHT)
                    .background(Brush::Solid(TRANSPARENT))
                    .on_pointer_pressed(context.callback(|_| Msg::WindowDrag))
                    .on_double_tapped(click_cb(&sender, || Msg::WindowToggleMaximize))
                    .into(),
            );
        } else {
            for chunk in self.tabs.chunks(per_row) {
                let mut cols: Vec<GridLength> = Vec::with_capacity(per_row);
                for _ in 0..per_row {
                    cols.push(GridLength::STAR);
                }
                let mut cells: Vec<View> = Vec::new();
                for (i, tab) in chunk.iter().enumerate() {
                    let is_active = self.active_tab.as_deref() == Some(tab.id.as_str());
                    let dot_color = match tab.state {
                        ConnectionState::Connected => ACCENT_GREEN,
                        ConnectionState::Connecting => ACCENT_YELLOW,
                        ConnectionState::Error => ACCENT_RED,
                        ConnectionState::Disconnected => pal.text_muted,
                    };
                    let icon_glyph = if tab.is_ssh { "\u{E968}" } else if tab.is_serial { "\u{E8C8}" } else { "\u{E756}" };
                    let sel_id = tab.id.clone();
                    let close_id = tab.id.clone();

                    let mut right_items: Vec<View> = Vec::new();
                    if tab.logger.is_some() {
                        right_items.push(
                            Border::new()
                                .width(6.0)
                                .height(6.0)
                                .corner_radius(CornerRadius::uniform(3.0))
                                .background(Brush::Solid(ACCENT_RED))
                                .vertical_alignment(VerticalAlignment::Center)
                                .margin(Thickness::new(0.0, 0.0, 2.0, 0.0))
                                .into(),
                        );
                    }
                    right_items.push(
                        Button::new()
                            .style(ButtonStyle::Subtle)
                            .width(22.0)
                            .height(22.0)
                            .padding(Thickness::uniform(0.0))
                            .content(font_icon("\u{E8BB}", 8.0, pal.icon_muted))
                            .on_click(click_cb(&sender, move || Msg::CloseTab(close_id.clone())))
                            .into(),
                    );

                    let mut card_layers: Vec<View> = Vec::new();
                    if is_active {
                        // Subtle Fluent bottom accent indicator on active horizontal tab
                        card_layers.push(
                            Border::new()
                                .height(2.5)
                                .margin(Thickness::new(14.0, 0.0, 14.0, 0.0))
                                .corner_radius(CornerRadius::uniform(1.25))
                                .background(Brush::Theme(ThemeBrush::Accent))
                                .vertical_alignment(VerticalAlignment::Bottom)
                                .into(),
                        );
                    }
                    card_layers.push(
                        Grid::new()
                            .columns([GridLength::STAR, GridLength::Auto])
                            .children((
                                Button::new()
                                    .grid_column(0)
                                    .style(ButtonStyle::Subtle)
                                    .horizontal_alignment(HorizontalAlignment::Stretch)
                                    .horizontal_content_alignment(HorizontalAlignment::Left)
                                    .height(30.0)
                                    .padding(Thickness::new(8.0, 0.0, 2.0, 0.0))
                                    .on_click(click_cb(&sender, move || Msg::SelectTab(sel_id.clone())))
                                    .content(
                                        StackPanel::new()
                                            .orientation(Orientation::Horizontal)
                                            .spacing(6.0)
                                            .children((
                                                Border::new()
                                                    .width(6.0)
                                                    .height(6.0)
                                                    .corner_radius(CornerRadius::uniform(3.0))
                                                    .background(Brush::Solid(dot_color))
                                                    .vertical_alignment(VerticalAlignment::Center),
                                                font_icon(
                                                    icon_glyph,
                                                    11.5,
                                                    if is_active { pal.icon_primary } else { pal.icon_secondary },
                                                ),
                                                TextBlock::new()
                                                    .text(&tab.title)
                                                    .font_size(12.0)
                                                    .foreground(Brush::Solid(if is_active {
                                                        pal.text_primary
                                                    } else {
                                                        pal.text_secondary
                                                    })),
                                            )),
                                    ),
                                StackPanel::new()
                                    .grid_column(1)
                                    .orientation(Orientation::Horizontal)
                                    .vertical_alignment(VerticalAlignment::Center)
                                    .margin(Thickness::new(0.0, 0.0, 3.0, 0.0))
                                    .children(right_items),
                            ))
                            .into(),
                    );

                    cells.push(
                        Border::new()
                            .grid_column(i as i32)
                            .margin(Thickness::new(2.0, 4.0, 2.0, 4.0))
                            .corner_radius(CornerRadius::uniform(6.0))
                            .border_brush(Brush::Solid(if is_active { pal.card_stroke } else { pal.divider }))
                            .border_thickness(Thickness::uniform(1.0))
                            .content(
                                Border::new().corner_radius(CornerRadius::uniform(6.0)).background(Brush::Solid(if is_active { pal.tab_active_bg } else { pal.tab_inactive_bg })).content(Grid::new().children(card_layers))
                            )
                            .into(),
                    );
                }
                // Fill remaining unused slots in the row with a draggable area
                if chunk.len() < per_row {
                    for empty_col in chunk.len()..per_row {
                        cells.push(
                            Border::new()
                                .grid_column(empty_col as i32)
                                .background(Brush::Solid(TRANSPARENT))
                                .on_pointer_pressed(context.callback(|_| Msg::WindowDrag))
                                .on_double_tapped(click_cb(&sender, || Msg::WindowToggleMaximize))
                                .into(),
                        );
                    }
                }
                tab_rows.push(
                    Grid::new()
                        .height(TOP_BAR_HEIGHT)
                        .columns(cols)
                        .children(cells)
                        .into(),
                );
            }
        }

        // Right drag spacer on row 0 reserving space under the top-right controls
        let bar_grid = Grid::new().columns([GridLength::STAR, GridLength::Pixel(right_reserve)]).children((StackPanel::new().grid_column(0).children(tab_rows), Border::new().grid_column(1)
                    .background(Brush::Solid(TRANSPARENT))
                    .on_pointer_pressed(context.callback(|_| Msg::WindowDrag))
                    .on_double_tapped(click_cb(&sender, || Msg::WindowToggleMaximize)),
            ));

        Border::new()
            .vertical_alignment(VerticalAlignment::Top)
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .margin(Thickness::new(6.0, 0.0, 0.0, 0.0))
            .background(Brush::Solid(TRANSPARENT))
            .content(bar_grid)
    }

    fn build_terminal_area(&self, context: &mut ViewContext<Self>, _header_h: f64) -> Grid {
        let sender = context.sender();

        let swap_panel = SwapChainPanel::new()
            .element_ref(&self.panel_ref)
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .vertical_alignment(VerticalAlignment::Stretch);

        let key_sink = Button::new()
            .element_ref(&self.focus_ref)
            .width(2.0)
            .height(2.0)
            .opacity(0.01)
            .padding(Thickness::uniform(0.0))
            .horizontal_alignment(HorizontalAlignment::Left)
            .vertical_alignment(VerticalAlignment::Top);

        let term_host = Border::new()
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .vertical_alignment(VerticalAlignment::Stretch)
            .background(Brush::Solid(TRANSPARENT))
            .on_preview_key_down(RoutedCallback::new({
                let s = sender.clone();
                move |ev: KeyEventInfo| {
                    let vk = ev.key.0;
                    let ctrl = ev.modifiers.contains(InputModifiers::CONTROL);
                    let alt = ev.modifiers.contains(InputModifiers::ALT);
                    let is_special = matches!(
                        vk,
                        0x08 | 0x09 | 0x0D | 0x1B | 0x20 | 0x21..=0x28 | 0x2D | 0x2E | 0x70..=0x7B
                    ) || (ctrl && !alt) || (alt && !ctrl && (0x20..=0x7E).contains(&vk));
                    if is_special {
                        let _ = s.send(Msg::TermKeyDown(ev));
                        true
                    } else {
                        false
                    }
                }
            }))
            .on_character_received(RoutedCallback::new({
                let s = sender.clone();
                move |ev: CharacterEventInfo| {
                    let _ = s.send(Msg::TermChar(ev));
                    true
                }
            }))
            .on_pointer_pressed(context.callback(Msg::TermPointerDown))
            .on_pointer_moved(context.callback(Msg::TermPointerMove))
            .on_pointer_released(context.callback(|_| Msg::TermPointerUp))
            .content(Grid::new().children((key_sink, swap_panel)));

        Grid::new().children([term_host.into()])
    }

    /// Floating Quick Commands panel BELOW the wrapping tab bar — NO header row, NO dividers, `+ Add` at very top!
    fn build_floating_quick_panel(
        &self,
        context: &mut ViewContext<Self>,
        header_h: f64,
        pal: &UiPalette,
    ) -> Border {
        let sender = context.sender();
        let offset_x = if self.quick_panel_open {
            0.0
        } else {
            QUICK_PANEL_WIDTH + 24.0
        };

        let add_top = Button::new()
            .grid_row(0)
            .style(ButtonStyle::Default)
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .height(30.0)
            .margin(Thickness::new(8.0, 8.0, 8.0, 4.0))
            .on_click(click_cb(&sender, || Msg::OpenAddQuickCmd))
            .content(
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(6.0)
                    .children((
                        font_icon("\u{E710}", 11.0, pal.icon_primary),
                        TextBlock::new()
                            .text("Add")
                            .font_size(12.0)
                            .foreground(Brush::Solid(pal.text_primary)),
                    )),
            );

        let cards: Vec<View> = self.data.quick_commands.iter().map(|q| {
            let edit_id = q.id.clone();
            let del_id = q.id.clone();
            let paste_id = q.id.clone();
            let run_id = q.id.clone();
            let preview = quick_cmd_preview(&q.command);
            Border::new()
                .margin(Thickness::new(8.0, 2.0, 8.0, 2.0))
                .corner_radius(CornerRadius::uniform(7.0))
                .background(Brush::Solid(pal.card_bg))
                .border_brush(Brush::Solid(pal.card_stroke))
                .border_thickness(Thickness::uniform(1.0))
                .padding(Thickness::new(9.0, 6.0, 6.0, 6.0))
                .content(
                    StackPanel::new().spacing(3.0).children((
                        Grid::new()
                            .columns([GridLength::STAR, GridLength::Auto])
                            .children((
                                TextBlock::new()
                                    .grid_column(0)
                                    .text(&q.name)
                                    .font_size(12.0)
                                    .foreground(Brush::Solid(pal.text_primary))
                                    .margin(Thickness::new(0.0, 0.0, 6.0, 0.0))
                                    .text_wrapping(TextWrapping::NoWrap)
                                    .text_trimming(TextTrimming::CharacterEllipsis)
                                    .max_lines(1)
                                    .vertical_alignment(VerticalAlignment::Center),
                                StackPanel::new()
                                    .grid_column(1)
                                    .orientation(Orientation::Horizontal)
                                    .spacing(2.0)
                                    .vertical_alignment(VerticalAlignment::Center)
                                    .children((
                                        compact_icon_button("\u{E70F}", pal.icon_muted, click_cb(&sender, move || Msg::OpenEditQuickCmd(edit_id.clone()))),
                                        compact_icon_button("\u{E74D}", pal.icon_muted, click_cb(&sender, move || Msg::DeleteQuickCmd(del_id.clone()))),
                                        compact_icon_button("\u{E77F}", pal.icon_secondary, click_cb(&sender, move || Msg::PasteQuickCmd(paste_id.clone()))),
                                        compact_accent_icon_button("\u{E768}", click_cb(&sender, move || Msg::RunQuickCmd(run_id.clone()))),
                                    )),
                            )),
                        TextBlock::new()
                            .text(&preview)
                            .font_size(11.0)
                            .foreground(Brush::Solid(pal.text_muted))
                            .text_wrapping(TextWrapping::NoWrap)
                            .text_trimming(TextTrimming::CharacterEllipsis)
                            .max_lines(1),
                    )),
                )
                .into()
        }).collect();

        Border::new()
            .width(QUICK_PANEL_WIDTH)
            .horizontal_alignment(HorizontalAlignment::Right)
            .vertical_alignment(VerticalAlignment::Stretch)
            .margin(Thickness::new(0.0, header_h + 8.0, 10.0, 10.0))
            .translation_transition(Duration::from_millis(240))
            .translation(offset_x, 0.0)
            .is_hit_test_visible(self.quick_panel_open)
            .corner_radius(CornerRadius::uniform(10.0))
            .border_brush(Brush::Solid(pal.card_stroke))
            .border_thickness(Thickness::uniform(1.0))
            .content(
                Grid::new().children((
                    SystemBackdropElement::new()
                        .system_backdrop(SystemBackdrop::Acrylic)
                        .corner_radius(CornerRadius::uniform(10.0)),
                    Border::new()
                        .background(Brush::Solid(pal.panel_bg))
                        .corner_radius(CornerRadius::uniform(10.0))
                        .content(
                            Grid::new()
                                .rows([GridLength::Auto, GridLength::STAR])
                                .children((
                                    add_top,
                                    ScrollViewer::new()
                                        .grid_row(1)
                                        .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
                                        .margin(Thickness::new(0.0, 2.0, 0.0, 6.0))
                                        .content(StackPanel::new().spacing(2.0).children(cards)),
                                )),
                        ),
                )),
            )
    }

    /// Unified top-right icon toolbar: SFTP · Log · DockRight · Sun/Moon · Settings | — □ ×
    fn build_top_right_controls(&self, context: &mut ViewContext<Self>, pal: &UiPalette) -> StackPanel {
        let sender = context.sender();
        let active = self.active_tab();
        let is_ssh = active.is_some_and(|t| t.is_ssh);
        let is_logging = active.is_some_and(|t| t.logger.is_some());
        let max_glyph = if self.maximized { "\u{E923}" } else { "\u{E922}" };
        let theme_glyph = if pal.is_dark { "\u{E706}" } else { "\u{E708}" }; // Sun in Dark -> switch Light; Moon in Light -> switch Dark

        let mut items: Vec<View> = vec![
            topbar_icon_button(
                "\u{E710}",
                pal.icon_primary,
                None,
                click_cb(&sender, || Msg::OpenNewConnectionDialog),
            )
            .into(),
        ];
        let is_serial = active.is_some_and(|t| t.is_serial);
        let serial_echo = active.is_some_and(|t| t.serial_echo);
        let serial_crlf = active.is_some_and(|t| t.serial_crlf);
        if is_serial {
            items.push(
                Button::new()
                    .style(ButtonStyle::Subtle)
                    .height(28.0)
                    .padding(Thickness::new(7.0, 0.0, 7.0, 0.0))
                    .background(Brush::Solid(if serial_echo { pal.tab_active_bg } else { TRANSPARENT }))
                    .content(TextBlock::new().text("Echo").font_size(11.0).foreground(Brush::Solid(if serial_echo { ACCENT_BLUE } else { pal.text_muted })))
                    .on_click(click_cb(&sender, || Msg::ToggleActiveSerialEcho))
                    .into(),
            );
            items.push(
                Button::new()
                    .style(ButtonStyle::Subtle)
                    .height(28.0)
                    .padding(Thickness::new(7.0, 0.0, 7.0, 0.0))
                    .background(Brush::Solid(if serial_crlf { pal.tab_active_bg } else { TRANSPARENT }))
                    .content(TextBlock::new().text(if serial_crlf { "CRLF" } else { "CR" }).font_size(11.0).foreground(Brush::Solid(if serial_crlf { ACCENT_BLUE } else { pal.text_muted })))
                    .on_click(click_cb(&sender, || Msg::ToggleActiveSerialCrlf))
                    .into(),
            );
        }
        if is_ssh {
            items.push(
                topbar_icon_button(
                    "\u{E8B7}",
                    ACCENT_BLUE,
                    None,
                    click_cb(&sender, || Msg::OpenSftpWindow),
                )
                .into(),
            );
        }
        items.push(
            topbar_icon_button(
                if is_logging { "\u{E71A}" } else { "\u{E7C8}" },
                if is_logging { ACCENT_RED } else { pal.icon_primary },
                if is_logging { Some(ACCENT_RED_BG) } else { None },
                click_cb(&sender, || Msg::ToggleLog),
            )
            .into(),
        );
        items.push(
            topbar_icon_button(
                "\u{E90D}",
                if self.quick_panel_open { ACCENT_BLUE } else { pal.icon_primary },
                if self.quick_panel_open { Some(pal.tab_active_bg) } else { None },
                click_cb(&sender, || Msg::ToggleQuickPanel),
            )
            .into(),
        );
        // Sun / Moon Light-Dark toggle immediately to the left of Settings
        items.push(
            topbar_icon_button(
                theme_glyph,
                pal.icon_primary,
                None,
                click_cb(&sender, || Msg::ToggleUiTheme),
            )
            .into(),
        );
        items.push(
            topbar_icon_button(
                "\u{E713}",
                pal.icon_primary,
                None,
                click_cb(&sender, || Msg::OpenSettingsDialog),
            )
            .into(),
        );
        items.push(
            Border::new()
                .width(1.0)
                .height(16.0)
                .margin(Thickness::new(4.0, 0.0, 4.0, 0.0))
                .background(Brush::Solid(pal.divider))
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
        );
        items.push(caption_button("\u{E921}", pal.icon_primary, click_cb(&sender, || Msg::WindowMinimize)).into());
        items.push(caption_button(max_glyph, pal.icon_primary, click_cb(&sender, || Msg::WindowToggleMaximize)).into());
        items.push(caption_button("\u{E8BB}", pal.icon_primary, click_cb(&sender, || Msg::WindowClose)).into());

        StackPanel::new()
            .orientation(Orientation::Horizontal)
            .horizontal_alignment(HorizontalAlignment::Right)
            .vertical_alignment(VerticalAlignment::Top)
            .height(TOP_BAR_HEIGHT)
            .spacing(1.0)
            .children(items)
    }

    fn build_active_modal(&self, context: &mut ViewContext<Self>, pal: &UiPalette) -> Option<View> {
        let dlg = self.dialog.as_ref()?;
        let sender = context.sender();
        let modal = match dlg {
            ActiveDialog::NewConnection => build_new_connection_modal(
                &self.data.hosts,
                pal,
                click_cb(&sender, || Msg::NewLocalTab),
                click_cb(&sender, || Msg::OpenSerialDialog),
                click_cb(&sender, || Msg::OpenNewHostDialog),
                { let s = sender.clone(); move |id| click_cb(&s, move || Msg::ConnectHost(id.clone())) },
                { let s = sender.clone(); move |id| click_cb(&s, move || Msg::OpenEditHostDialog(id.clone())) },
                { let s = sender.clone(); move |id| click_cb(&s, move || Msg::DeleteHost(id.clone())) },
                { let s = sender.clone(); move |_r| { let _ = s.send(Msg::NewConnDialogClosed); } },
            ),
            ActiveDialog::Serial(form) => build_serial_modal(
                form,
                pal,
                context.callback(Msg::SerialPortSelect),
                context.callback(Msg::SerialPortText),
                click_cb(&sender, || Msg::SerialRefreshPorts),
                context.callback(Msg::SerialBaud),
                context.callback(Msg::SerialDataBits),
                context.callback(Msg::SerialParityChanged),
                context.callback(Msg::SerialStopBits),
                context.callback(Msg::SerialEcho),
                context.callback(Msg::SerialCrlf),
                { let s = sender.clone(); move |r| { let _ = s.send(Msg::SerialDialogClosed(r)); } },
            ),
            ActiveDialog::Host(form) => build_host_modal(
                form,
                pal,
                context.callback(Msg::HostName),
                context.callback(Msg::HostAddr),
                context.callback(Msg::HostPort),
                context.callback(Msg::HostUser),
                context.callback(Msg::HostPassword),
                context.callback(Msg::HostSavePw),
                { let s = sender.clone(); move |r| { let _ = s.send(Msg::HostDialogClosed(r)); } },
            ),
            ActiveDialog::Settings(settings) => build_settings_modal(
                settings,
                &self.fonts,
                pal,
                context.callback(Msg::SettingsFont),
                context.callback(Msg::SettingsSize),
                context.callback(Msg::SettingsWeight),
                context.callback(Msg::SettingsBoldText),
                context.callback(Msg::SettingsTheme),
                { let s = sender.clone(); move |r| { let _ = s.send(Msg::SettingsDialogClosed(r)); } },
            ),
            ActiveDialog::QuickCmd(form) => build_quick_cmd_modal(
                form,
                pal,
                context.callback(Msg::QuickName),
                context.callback(Msg::QuickCmdText),
                context.callback(Msg::QuickNewline),
                { let s = sender.clone(); move |r| { let _ = s.send(Msg::QuickDialogClosed(r)); } },
            ),
            ActiveDialog::LogStart(form) => build_log_start_modal(
                form,
                pal,
                context.callback(Msg::LogPath),
                click_cb(&sender, || Msg::LogBrowse),
                context.callback(Msg::LogModeChanged),
                { let s = sender.clone(); move |r| { let _ = s.send(Msg::LogDialogClosed(r)); } },
            ),
            ActiveDialog::HostKey(prompt) => build_host_key_modal(prompt, pal, {
                let s = sender.clone();
                move |r| { let _ = s.send(Msg::HostKeyDialogClosed(r)); }
            }),
            ActiveDialog::PasswordPrompt(form) => build_password_prompt_modal(
                form,
                pal,
                context.callback(Msg::PasswordPromptChanged),
                { let s = sender; move |r| { let _ = s.send(Msg::PasswordPromptClosed(r)); } },
            ),
        };
        Some(modal)
    }
}

#[allow(dead_code)]
fn _keep_unused(_: HashMap<String, String>) {}















