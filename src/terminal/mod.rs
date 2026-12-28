pub mod keys;
pub mod pty;
pub mod renderer;
pub mod serial;
pub mod sftp;
pub mod ssh;

use crate::model::{HostConfig, LogMode};
use pty::LocalPty;
use serial::SerialSession;
use ssh::SshSessionHandle;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use vt100::Parser;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Disconnected,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPos {
    pub row: u16,
    pub col: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub start: CellPos,
    pub end: CellPos,
}

impl Selection {
    pub fn ordered(self) -> (CellPos, CellPos) {
        if (self.start.row, self.start.col) <= (self.end.row, self.end.col) {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        }
    }

    pub fn contains(&self, row: u16, col: u16) -> bool {
        let (s, e) = self.ordered();
        if row < s.row || row > e.row {
            return false;
        }
        if s.row == e.row {
            col >= s.col && col <= e.col
        } else if row == s.row {
            col >= s.col
        } else if row == e.row {
            col <= e.col
        } else {
            true
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

pub struct LogRecorder {
    pub path: String,
    pub mode: LogMode,
    file: File,
    ansi_stripper: AnsiStripper,
}

impl LogRecorder {
    pub fn open(path: &str, mode: LogMode) -> Result<Self, String> {
        if let Some(parent) = Path::new(path).parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("Failed to open log file '{path}': {e}"))?;
        Ok(Self {
            path: path.to_string(),
            mode,
            file,
            ansi_stripper: AnsiStripper::default(),
        })
    }

    pub fn write_bytes(&mut self, data: &[u8]) {
        match self.mode {
            LogMode::RawBytes => {
                let _ = self.file.write_all(data);
            }
            LogMode::PlainText => {
                let stripped = self.ansi_stripper.feed(data);
                if !stripped.is_empty() {
                    let _ = self.file.write_all(&stripped);
                }
            }
        }
        let _ = self.file.flush();
    }
}

#[derive(Default)]
struct AnsiStripper {
    state: StripState,
}

#[derive(Default)]
enum StripState {
    #[default]
    Normal,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

impl AnsiStripper {
    fn feed(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        for &b in input {
            match self.state {
                StripState::Normal => {
                    if b == 0x1B {
                        self.state = StripState::Esc;
                    } else if b != 0x07 && b != 0x00 {
                        out.push(b);
                    }
                }
                StripState::Esc => match b {
                    b'[' => self.state = StripState::Csi,
                    b']' => self.state = StripState::Osc,
                    b'(' | b')' | b'*' | b'+' => self.state = StripState::Csi,
                    _ => self.state = StripState::Normal,
                },
                StripState::Csi => {
                    if (0x40..=0x7E).contains(&b) {
                        self.state = StripState::Normal;
                    }
                }
                StripState::Osc => {
                    if b == 0x07 {
                        self.state = StripState::Normal;
                    } else if b == 0x1B {
                        self.state = StripState::OscEsc;
                    }
                }
                StripState::OscEsc => {
                    if b == b'\\' {
                        self.state = StripState::Normal;
                    } else {
                        self.state = StripState::Osc;
                    }
                }
            }
        }
        out
    }
}

pub enum Backend {
    Local(LocalPty),
    Ssh(Option<SshSessionHandle>),
    Serial(SerialSession),
}

pub struct TerminalTab {
    pub id: String,
    pub title: String,
    pub is_ssh: bool,
    pub is_serial: bool,
    pub serial_echo: bool,
    pub serial_crlf: bool,
    #[allow(dead_code)] pub host_config: Option<HostConfig>,
    pub state: ConnectionState,
    pub status_text: String,
    pub parser: Parser,
    pub backend: Backend,
    pub selection: Option<Selection>,
    pub selecting: bool,
    pub logger: Option<LogRecorder>,
    pub pending_surrogate: Option<u16>,
    pub cols: u16,
    pub rows: u16,
}

impl TerminalTab {
    pub fn new_local(
        id: String,
        title: String,
        pty: LocalPty,
        cols: u16,
        rows: u16,
        scrollback: usize,
    ) -> Self {
        Self {
            id,
            title,
            is_ssh: false,
            is_serial: false,
            serial_echo: false,
            serial_crlf: false,
            host_config: None,
            state: ConnectionState::Connected,
            status_text: String::new(),
            parser: Parser::new(core::num::NonZeroU16::new(rows.max(2)).unwrap(), core::num::NonZeroU16::new(cols.max(10)).unwrap(), scrollback),
            backend: Backend::Local(pty),
            selection: None,
            selecting: false,
            logger: None,
            pending_surrogate: None,
            cols: cols.max(10),
            rows: rows.max(2),
        }
    }

    pub fn new_ssh(
        id: String,
        host_config: HostConfig,
        cols: u16,
        rows: u16,
        scrollback: usize,
    ) -> Self {
        let title = host_config.display_title();
        Self {
            id,
            title,
            is_ssh: true,
            is_serial: false,
            serial_echo: false,
            serial_crlf: false,
            host_config: Some(host_config),
            state: ConnectionState::Connecting,
            status_text: "Connecting...".into(),
            parser: Parser::new(core::num::NonZeroU16::new(rows.max(2)).unwrap(), core::num::NonZeroU16::new(cols.max(10)).unwrap(), scrollback),
            backend: Backend::Ssh(None),
            selection: None,
            selecting: false,
            logger: None,
            pending_surrogate: None,
            cols: cols.max(10),
            rows: rows.max(2),
        }
    }

    pub fn new_serial(
        id: String,
        title: String,
        session: SerialSession,
        cols: u16,
        rows: u16,
        scrollback: usize,
        serial_echo: bool,
        serial_crlf: bool,
    ) -> Self {
        Self {
            id,
            title,
            is_ssh: false,
            is_serial: true,
            serial_echo,
            serial_crlf,
            host_config: None,
            state: ConnectionState::Connected,
            status_text: String::new(),
            parser: Parser::new(
                core::num::NonZeroU16::new(rows.max(2)).unwrap(),
                core::num::NonZeroU16::new(cols.max(10)).unwrap(),
                scrollback,
            ),
            backend: Backend::Serial(session),
            selection: None,
            selecting: false,
            logger: None,
            pending_surrogate: None,
            cols: cols.max(10),
            rows: rows.max(2),
        }
    }

    pub fn ssh_handle(&self) -> Option<SshSessionHandle> {
        match &self.backend {
            Backend::Ssh(h) => h.clone(),
            Backend::Local(_) | Backend::Serial(_) => None,
        }
    }

    /// Responds to standard VT/ConPTY terminal queries (DSR 6n cursor pos, 5n status, DA)
    /// so Windows ConPTY / PowerShell / remote TUI apps never block waiting for a reply.
    fn respond_to_queries(&self, bytes: &[u8]) {
        // Fast check: only scan if ESC appears in chunk
        if !bytes.contains(&0x1B) {
            return;
        }
        let s = bytes;
        let mut i = 0;
        while i + 1 < s.len() {
            if s[i] == 0x1B && s[i + 1] == b'[' {
                // Find final byte of CSI sequence
                let mut j = i + 2;
                while j < s.len() && !(0x40..=0x7E).contains(&s[j]) {
                    j += 1;
                }
                if j < s.len() {
                    let seq = &s[i + 2..=j];
                    if seq == b"6n" {
                        let (r, c) = self.parser.screen().cursor_position();
                        let reply = format!("\x1b[{};{}R", r + 1, c + 1);
                        self.send_bytes(reply.as_bytes());
                    } else if seq == b"5n" {
                        self.send_bytes(b"\x1b[0n");
                    } else if seq == b"c" || seq == b"0c" {
                        self.send_bytes(b"\x1b[?62;c");
                    }
                    i = j + 1;
                    continue;
                }
            }
            i += 1;
        }
    }

    pub fn feed_output(&mut self, bytes: &[u8]) {
        self.respond_to_queries(bytes);
        if let Some(logger) = &mut self.logger {
            logger.write_bytes(bytes);
        }
        self.parser.process(bytes);
    }

    pub fn send_bytes(&self, bytes: &[u8]) {
        match &self.backend {
            Backend::Local(pty) => pty.write(bytes),
            Backend::Ssh(Some(handle)) => handle.write(bytes.to_vec()),
            Backend::Ssh(None) => {},
            Backend::Serial(s) => s.write(bytes),
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(10);
        let rows = rows.max(2);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.parser.screen_mut().set_size(core::num::NonZeroU16::new(rows).unwrap(), core::num::NonZeroU16::new(cols).unwrap());
        match &self.backend {
            Backend::Local(pty) => pty.resize(cols, rows),
            Backend::Ssh(Some(handle)) => handle.resize(cols, rows),
            Backend::Ssh(None) => {},
            Backend::Serial(_) => {}
        }
    }

    pub fn scroll_by(&mut self, delta_lines: i32) {
        let screen = self.parser.screen_mut();
        let current = screen.scrollback() as i32;
        let max_scroll = screen.scrollback_len() as i32;
        let next = (current + delta_lines).clamp(0, max_scroll) as usize;
        screen.set_scrollback(next);
    }

    pub fn scroll_to_bottom(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        if sel.is_empty() {
            return None;
        }
        let (start, end) = sel.ordered();
        let screen = self.parser.screen();
        let mut out = String::new();
        for row in start.row..=end.row {
            let c_start = if row == start.row { start.col } else { 0 };
            let c_end = if row == end.row {
                end.col.min(self.cols.saturating_sub(1))
            } else {
                self.cols.saturating_sub(1)
            };
            let mut line = String::new();
            for col in c_start..=c_end {
                if let Some(cell) = screen.cell(row, col) {
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let txt = cell.contents();
                    if txt.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(txt);
                    }
                }
            }
            if row < end.row {
                out.push_str(line.trim_end());
                out.push('\n');
            } else {
                out.push_str(line.trim_end());
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }
}




