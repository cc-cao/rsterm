use crate::model::SftpFileEntry;
use crate::terminal::sftp::{
    download_file, format_size, join_remote, list_local, list_remote, open_sftp, parent_remote,
    upload_file,
};
use crate::terminal::ssh::SshSessionHandle;
use crate::ui::dialogs::acrylic_modal;
use crate::ui::theme::*;
use crate::win32;
use russh_sftp::client::SftpSession;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use windows_reactor::*;

#[derive(Clone)]
pub struct SftpWindowInput {
    pub title: String,
    pub ssh: SshSessionHandle,
    pub runtime: tokio::runtime::Handle,
}

impl PartialEq for SftpWindowInput {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.ssh.host == other.ssh.host
            && self.ssh.port == other.ssh.port
            && self.ssh.username == other.ssh.username
    }
}

#[derive(Clone, Debug)]
enum SftpDialog {
    NewFolder { is_remote: bool, name: String },
    Rename { is_remote: bool, old_path: String, old_name: String, new_name: String },
    ConfirmDelete { is_remote: bool, path: String, name: String, is_dir: bool },
}

#[derive(Clone)]
pub enum SftpMsg {
    InitBorderless,
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    SftpReady(Result<Arc<SftpSession>, String>),
    LocalLoaded(Result<(String, Vec<SftpFileEntry>), String>),
    RemoteLoaded(Result<(String, Vec<SftpFileEntry>), String>),
    LocalPathInput(String),
    RemotePathInput(String),
    LocalGo,
    RemoteGo,
    LocalUp,
    RemoteUp,
    LocalRefresh,
    RemoteRefresh,
    LocalSelect(usize),
    LocalOpenDir(usize),
    RemoteSelect(usize),
    RemoteOpenDir(usize),
    UploadSelected,
    DownloadSelected,
    OpenNewFolder(bool),
    OpenRename(bool),
    OpenDelete(bool),
    DialogTextChanged(String),
    DialogClosed(ContentDialogResult),
    PollProgress,
    TransferProgress { label: String, percent: f64 },
    TransferFinished(Result<String, String>),
    OpFinished { is_remote: bool, result: Result<String, String> },
}

pub struct SftpWindow {
    sftp: Option<Arc<SftpSession>>,
    local_dir: String,
    local_path_input: String,
    local_entries: Vec<SftpFileEntry>,
    local_selected: Option<usize>,

    remote_dir: String,
    remote_path_input: String,
    remote_entries: Vec<SftpFileEntry>,
    remote_selected: Option<usize>,

    status: String,
    progress: Option<f64>,
    busy: bool,
    maximized: bool,
    dialog: Option<SftpDialog>,
    runtime: tokio::runtime::Handle,
    progress_tx: mpsc::Sender<SftpMsg>,
    progress_rx: Mutex<mpsc::Receiver<SftpMsg>>,
    _poll_timer: Option<ComponentTimer>,
    }

impl Component for SftpWindow {
    type Input = SftpWindowInput;
    type Message = SftpMsg;

    fn create(input: &SftpWindowInput, context: &ComponentContext<Self>) -> Self {
        let _ = context.run_window(|handle| {
            win32::make_window_borderless(handle.as_raw(), false);
            SftpMsg::InitBorderless
        });

        let home = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from(r"C:\"))
            .to_string_lossy()
            .to_string();

        let runtime = input.runtime.clone();
        let client = Arc::clone(&input.ssh.client);
        let (progress_tx, progress_rx) = mpsc::channel();
        let _poll_timer = Some(context.set_local_timeout(Duration::from_millis(80), || SftpMsg::PollProgress));
        let rt_clone = runtime.clone();
        let _ = context.spawn_background(move |_| {
            let res = rt_clone.block_on(open_sftp(client));
            match res {
                Ok(session) => SftpMsg::SftpReady(Ok(Arc::new(session))),
                Err(e) => SftpMsg::SftpReady(Err(e)),
            }
        });

        let _ = progress_tx.send(SftpMsg::LocalLoaded(list_local(Path::new(&home))));

        Self {
            sftp: None,
            local_dir: home.clone(),
            local_path_input: home,
            local_entries: Vec::new(),
            local_selected: None,
            remote_dir: ".".into(),
            remote_path_input: ".".into(),
            remote_entries: Vec::new(),
            remote_selected: None,
            status: "Connecting SFTP subsystem...".into(),
            progress: None,
            busy: false,
            maximized: false,
            dialog: None,
            runtime,
            progress_tx,
            progress_rx: Mutex::new(progress_rx),
            _poll_timer,
            }
    }

    fn update(&mut self, msg: SftpMsg, context: &ComponentContext<Self>) {
        match msg {
            SftpMsg::InitBorderless => {}
            SftpMsg::PollProgress => {
                
                let msgs: Vec<SftpMsg> = self
                    .progress_rx
                    .lock()
                    .ok()
                    .map(|rx| rx.try_iter().collect())
                    .unwrap_or_default();
                for m in msgs {
                    self.update(m, context);
                }
                self._poll_timer = Some(context.set_local_timeout(Duration::from_millis(80), || SftpMsg::PollProgress));
            }
            SftpMsg::WindowDrag => {
                let _ = context.run_window(|h| {
                    win32::start_drag(h.as_raw());
                    SftpMsg::InitBorderless
                });
            }
            SftpMsg::WindowMinimize => {
                let _ = context.run_window(|h| {
                    win32::minimize_window(h.as_raw());
                    SftpMsg::InitBorderless
                });
            }
            SftpMsg::WindowToggleMaximize => {
                let _ = context.run_window(|h| {
                    let _ = win32::toggle_maximize_window(h.as_raw());
                    SftpMsg::InitBorderless
                });
                self.maximized = !self.maximized;
            }
            SftpMsg::WindowClose => {
                let _ = context.close_window();
            }
            SftpMsg::SftpReady(Ok(session)) => {
                self.sftp = Some(Arc::clone(&session));
                self.status = "SFTP connected.".into();
                self.refresh_remote(context, ".".into());
            }
            SftpMsg::SftpReady(Err(e)) => self.status = format!("SFTP error: {e}"),
            SftpMsg::LocalLoaded(Ok((dir, entries))) => {
                self.local_dir = dir.clone();
                self.local_path_input = dir;
                self.local_entries = entries;
                self.local_selected = None;
            }
            SftpMsg::LocalLoaded(Err(e)) => self.status = e,
            SftpMsg::RemoteLoaded(Ok((dir, entries))) => {
                self.remote_dir = dir.clone();
                self.remote_path_input = dir;
                self.remote_entries = entries;
                self.remote_selected = None;
            }
            SftpMsg::RemoteLoaded(Err(e)) => self.status = e,
            SftpMsg::LocalPathInput(v) => self.local_path_input = v.to_string(),
            SftpMsg::RemotePathInput(v) => self.remote_path_input = v.to_string(),
            SftpMsg::LocalGo => {
                let p = self.local_path_input.clone();
                self.refresh_local(&p);
            }
            SftpMsg::RemoteGo => {
                let p = self.remote_path_input.clone();
                self.refresh_remote(context, p);
            }
            SftpMsg::LocalUp => {
                if let Some(parent) = Path::new(&self.local_dir).parent() {
                    let p = parent.to_string_lossy().to_string();
                    self.refresh_local(&p);
                }
            }
            SftpMsg::RemoteUp => {
                let p = parent_remote(&self.remote_dir);
                self.refresh_remote(context, p);
            }
            SftpMsg::LocalRefresh => {
                let p = self.local_dir.clone();
                self.refresh_local(&p);
            }
            SftpMsg::RemoteRefresh => {
                let p = self.remote_dir.clone();
                self.refresh_remote(context, p);
            }
            SftpMsg::LocalSelect(idx) => self.local_selected = Some(idx),
            SftpMsg::LocalOpenDir(idx) => {
                if let Some(entry) = self.local_entries.get(idx)
                    && entry.is_dir
                {
                    let p = entry.path.clone();
                    self.refresh_local(&p);
                }
            }
            SftpMsg::RemoteSelect(idx) => self.remote_selected = Some(idx),
            SftpMsg::RemoteOpenDir(idx) => {
                if let Some(entry) = self.remote_entries.get(idx)
                    && entry.is_dir
                {
                    let p = entry.path.clone();
                    self.refresh_remote(context, p);
                }
            }
            SftpMsg::UploadSelected => self.start_upload(context),
            SftpMsg::DownloadSelected => self.start_download(context),
            SftpMsg::TransferProgress { label, percent } => {
                self.status = label;
                self.progress = Some(percent);
            }
            SftpMsg::TransferFinished(res) => {
                self.busy = false;
                self.progress = None;
                match res {
                    Ok(msg) => {
                        self.status = msg;
                        let ld = self.local_dir.clone();
                        self.refresh_local(&ld);
                        let rd = self.remote_dir.clone();
                        self.refresh_remote(context, rd);
                    }
                    Err(e) => self.status = e,
                }
            }
            SftpMsg::OpenNewFolder(is_remote) => {
                self.dialog = Some(SftpDialog::NewFolder {
                    is_remote,
                    name: String::new(),
                });
            }
            SftpMsg::OpenRename(is_remote) => {
                let entry = if is_remote {
                    self.remote_selected.and_then(|i| self.remote_entries.get(i))
                } else {
                    self.local_selected.and_then(|i| self.local_entries.get(i))
                };
                if let Some(entry) = entry {
                    self.dialog = Some(SftpDialog::Rename {
                        is_remote,
                        old_path: entry.path.clone(),
                        old_name: entry.name.clone(),
                        new_name: entry.name.clone(),
                    });
                }
            }
            SftpMsg::OpenDelete(is_remote) => {
                let entry = if is_remote {
                    self.remote_selected.and_then(|i| self.remote_entries.get(i))
                } else {
                    self.local_selected.and_then(|i| self.local_entries.get(i))
                };
                if let Some(entry) = entry {
                    self.dialog = Some(SftpDialog::ConfirmDelete {
                        is_remote,
                        path: entry.path.clone(),
                        name: entry.name.clone(),
                        is_dir: entry.is_dir,
                    });
                }
            }
            SftpMsg::DialogTextChanged(v) => match &mut self.dialog {
                Some(SftpDialog::NewFolder { name, .. }) => *name = v.to_string(),
                Some(SftpDialog::Rename { new_name, .. }) => *new_name = v.to_string(),
                _ => {}
            },
            SftpMsg::DialogClosed(result) => self.handle_dialog_closed(result, context),
            SftpMsg::OpFinished { is_remote, result } => match result {
                Ok(msg) => {
                    self.status = msg;
                    if is_remote {
                        let rd = self.remote_dir.clone();
                        self.refresh_remote(context, rd);
                    } else {
                        let ld = self.local_dir.clone();
                        self.refresh_local(&ld);
                    }
                }
                Err(e) => self.status = e,
            },
        }
    }
    fn view(&self, input: &SftpWindowInput, context: &mut ViewContext<Self>) -> View {
        context.window_title(format!("SFTP - {}", input.title));
        context.window_visuals(
            {
            let mut v = WindowVisuals::new()
                .backdrop(SystemBackdrop::Acrylic)
                .theme(WindowTheme::Dark);
            if std::path::Path::new("assets/rsterm.ico").exists() {
                v = v.icon("assets/rsterm.ico");
            }
            v
        },
        );

        let top_bar = Grid::new()
            .grid_row(0)
            .height(TOP_BAR_HEIGHT)
            .background(Brush::Solid(SIDEBAR_BG))
            .columns([GridLength::STAR, GridLength::Auto])
            .children((
                Border::new().grid_column(0).background(Brush::Solid(TRANSPARENT)).on_pointer_pressed(context.callback(|_| SftpMsg::WindowDrag)).on_double_tapped(context.message(SftpMsg::WindowToggleMaximize)).content(StackPanel::new()
                        .orientation(Orientation::Horizontal)
                        .spacing(8.0)
                        .vertical_alignment(VerticalAlignment::Center)
                        .margin(Thickness::new(14.0, 0.0, 0.0, 0.0))
                        .children((
                            font_icon("\u{E8B7}", 13.0, ACCENT_BLUE),
                            TextBlock::new()
                                .text(format!("SFTP — {}", input.title))
                                .font_size(12.5)
                                .foreground(Brush::Solid(TEXT_PRIMARY)),
                        ))
                        ),
                StackPanel::new()
                    .grid_column(1)
                    .orientation(Orientation::Horizontal)
                    .children((
                        caption_button("\u{E921}", TEXT_PRIMARY, context.message(SftpMsg::WindowMinimize)),
                        caption_button(if self.maximized { "\u{E923}" } else { "\u{E922}" }, TEXT_PRIMARY,
                            context.message(SftpMsg::WindowToggleMaximize),
                        ),
                        caption_button("\u{E8BB}", TEXT_PRIMARY, context.message(SftpMsg::WindowClose)),
                    )),
            ));

        let local_pane = self.build_pane(
            false,
            "Local",
            &self.local_path_input,
            &self.local_entries,
            self.local_selected,
            context,
        );
        let remote_pane = self.build_pane(
            true,
            "Remote",
            &self.remote_path_input,
            &self.remote_entries,
            self.remote_selected,
            context,
        );

        let transfer_col = StackPanel::new()
            .grid_column(1)
            .spacing(10.0)
            .vertical_alignment(VerticalAlignment::Center)
            .horizontal_alignment(HorizontalAlignment::Center)
            .margin(Thickness::new(8.0, 0.0, 8.0, 0.0))
            .children((
                Button::new().style(ButtonStyle::Accent).width(42.0).height(34.0).padding(Thickness::uniform(0.0)).content(accent_icon("\u{E72A}", 14.0))
                    .on_click(context.message(SftpMsg::UploadSelected)),
                Button::new().style(ButtonStyle::Default).width(42.0).height(34.0).padding(Thickness::uniform(0.0)).content(font_icon("\u{E72B}", 14.0, TEXT_PRIMARY))
                    .on_click(context.message(SftpMsg::DownloadSelected)),
            ));

        let main_area = Grid::new()
            .grid_row(1)
            .margin(Thickness::uniform(10.0))
            .columns([GridLength::STAR, GridLength::Auto, GridLength::STAR])
            .children((local_pane.grid_column(0), transfer_col, remote_pane.grid_column(2)));

        let mut status_children: Vec<View> = vec![
            TextBlock::new()
                .text(&self.status)
                .font_size(12.0)
                .foreground(Brush::Solid(TEXT_SECONDARY))
                .vertical_alignment(VerticalAlignment::Center)
                .grid_column(0)
                .into(),
        ];
        if let Some(pct) = self.progress {
            status_children.push(
                ProgressBar::new()
                    .grid_column(1)
                    .width(220.0)
                    .minimum(0.0)
                    .maximum(100.0)
                    .value(pct)
                    .vertical_alignment(VerticalAlignment::Center)
                    .into(),
            );
        }

        let status_bar = Border::new()
            .grid_row(2)
            .height(34.0)
            .background(Brush::Solid(SIDEBAR_BG))
            .border_brush(Brush::Solid(CARD_STROKE))
            .border_thickness(Thickness::new(0.0, 1.0, 0.0, 0.0))
            .padding(Thickness::new(14.0, 0.0, 14.0, 0.0))
            .content(
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto])
                    .children(status_children),
            );

        let root = Grid::new().children((Grid::new()
                .rows([GridLength::Pixel(TOP_BAR_HEIGHT), GridLength::STAR, GridLength::Pixel(34.0)])
                .children((top_bar, main_area, status_bar)),
        ));

        let pal = UiPalette::for_dark(true);
        if let Some(dlg) = &self.dialog {
            let sender = context.sender();
            let modal = match dlg {
                SftpDialog::NewFolder { is_remote, name } => acrylic_modal(
                    if *is_remote { "New Remote Folder" } else { "New Local Folder" },
                    380.0,
                    TextBox::new()
                        .placeholder_text("Folder name")
                        .text(name)
                        .on_text_changed(context.callback(|v: Rc<str>| SftpMsg::DialogTextChanged(v.to_string()))),
                    Some("Create"),
                    None,
                    "Cancel",
                    &pal,
                    move |r| { let _ = sender.send(SftpMsg::DialogClosed(r)); },
                ),
                SftpDialog::Rename { old_name, new_name, .. } => acrylic_modal(
                    &format!("Rename '{old_name}'"),
                    380.0,
                    TextBox::new()
                        .text(new_name)
                        .on_text_changed(context.callback(|v: Rc<str>| SftpMsg::DialogTextChanged(v.to_string()))),
                    Some("Rename"),
                    None,
                    "Cancel",
                    &pal,
                    move |r| { let _ = sender.send(SftpMsg::DialogClosed(r)); },
                ),
                SftpDialog::ConfirmDelete { name, is_remote, .. } => acrylic_modal(
                    "Confirm Delete",
                    380.0,
                    TextBlock::new()
                        .text(format!("Delete {} '{}'?", if *is_remote { "remote" } else { "local" }, name))
                        .text_wrapping(TextWrapping::Wrap),
                    Some("Delete"),
                    None,
                    "Cancel",
                    &pal,
                    move |r| { let _ = sender.send(SftpMsg::DialogClosed(r)); },
                ),
            };
            Grid::new().children((root, modal)).into()
        } else {
            root.into()
        }
    }
}

impl SftpWindow {
    fn start_upload(&mut self, context: &ComponentContext<Self>) {
        if self.busy {
            return;
        }
        let Some(sftp) = self.sftp.clone() else {
            self.status = "SFTP not ready.".into();
            return;
        };
        let Some(entry) = self.local_selected.and_then(|i| self.local_entries.get(i)).cloned() else {
            self.status = "Select a local file to upload.".into();
            return;
        };
        if entry.is_dir {
            self.status = "Select a file (directory upload not yet supported).".into();
            return;
        }
        let remote_path = join_remote(&self.remote_dir, &entry.name);
        let local_path = PathBuf::from(&entry.path);
        let name = entry.name;
        self.busy = true;
        self.progress = Some(0.0);
        self.status = format!("Uploading {name}...");
        let tx = self.progress_tx.clone();
        let rt = self.runtime.clone();
        let _ = context.spawn_background(move |_| {
            let res = rt.block_on(upload_file(&sftp, &local_path, &remote_path, |sent, total| {
                let pct = if total > 0 { (sent as f64 / total as f64) * 100.0 } else { 100.0 };
                let _ = tx.send(SftpMsg::TransferProgress {
                    label: format!("Uploading {name}: {pct:.0}%"),
                    percent: pct,
                });
            }));
            SftpMsg::TransferFinished(res.map(|_| format!("Uploaded {name}")))
        });
    }

    fn start_download(&mut self, context: &ComponentContext<Self>) {
        if self.busy {
            return;
        }
        let Some(sftp) = self.sftp.clone() else {
            self.status = "SFTP not ready.".into();
            return;
        };
        let Some(entry) = self.remote_selected.and_then(|i| self.remote_entries.get(i)).cloned() else {
            self.status = "Select a remote file to download.".into();
            return;
        };
        if entry.is_dir {
            self.status = "Select a file (directory download not yet supported).".into();
            return;
        }
        let local_path = PathBuf::from(&self.local_dir).join(&entry.name);
        let remote_path = entry.path;
        let name = entry.name;
        self.busy = true;
        self.progress = Some(0.0);
        self.status = format!("Downloading {name}...");
        let tx = self.progress_tx.clone();
        let rt = self.runtime.clone();
        let _ = context.spawn_background(move |_| {
            let res = rt.block_on(download_file(&sftp, &remote_path, &local_path, |got, total| {
                let pct = if total > 0 { (got as f64 / total as f64) * 100.0 } else { 100.0 };
                let _ = tx.send(SftpMsg::TransferProgress {
                    label: format!("Downloading {name}: {pct:.0}%"),
                    percent: pct,
                });
            }));
            SftpMsg::TransferFinished(res.map(|_| format!("Downloaded {name}")))
        });
    }

    fn handle_dialog_closed(&mut self, result: ContentDialogResult, context: &ComponentContext<Self>) {
        let Some(dlg) = self.dialog.take() else { return };
        if result != ContentDialogResult::Primary {
            return;
        }
        match dlg {
            SftpDialog::NewFolder { is_remote, name } => {
                let name = name.trim().to_string();
                if name.is_empty() { return; }
                if is_remote {
                    let Some(sftp) = self.sftp.clone() else { return };
                    let target = join_remote(&self.remote_dir, &name);
                    let rt = self.runtime.clone();
                    let _ = context.spawn_background(move |_| {
                        let res = rt.block_on(sftp.create_dir(&target))
                            .map(|_| format!("Created folder {name}"))
                            .map_err(|e| format!("Mkdir failed: {e}"));
                        SftpMsg::OpFinished { is_remote: true, result: res }
                    });
                } else {
                    match std::fs::create_dir_all(PathBuf::from(&self.local_dir).join(&name)) {
                        Ok(_) => {
                            self.status = format!("Created folder {name}");
                            let ld = self.local_dir.clone();
                            self.refresh_local(&ld);
                        }
                        Err(e) => self.status = format!("Mkdir failed: {e}"),
                    }
                }
            }
            SftpDialog::Rename { is_remote, old_path, new_name, .. } => {
                let new_name = new_name.trim().to_string();
                if new_name.is_empty() { return; }
                if is_remote {
                    let Some(sftp) = self.sftp.clone() else { return };
                    let new_path = join_remote(&self.remote_dir, &new_name);
                    let rt = self.runtime.clone();
                    let _ = context.spawn_background(move |_| {
                        let res = rt.block_on(sftp.rename(&old_path, &new_path))
                            .map(|_| format!("Renamed to {new_name}"))
                            .map_err(|e| format!("Rename failed: {e}"));
                        SftpMsg::OpFinished { is_remote: true, result: res }
                    });
                } else {
                    match std::fs::rename(&old_path, PathBuf::from(&self.local_dir).join(&new_name)) {
                        Ok(_) => {
                            self.status = format!("Renamed to {new_name}");
                            let ld = self.local_dir.clone();
                            self.refresh_local(&ld);
                        }
                        Err(e) => self.status = format!("Rename failed: {e}"),
                    }
                }
            }
            SftpDialog::ConfirmDelete { is_remote, path, name, is_dir } => {
                if is_remote {
                    let Some(sftp) = self.sftp.clone() else { return };
                    let rt = self.runtime.clone();
                    let _ = context.spawn_background(move |_| {
                        let res = rt.block_on(async {
                            if is_dir { sftp.remove_dir(&path).await } else { sftp.remove_file(&path).await }
                        })
                        .map(|_| format!("Deleted {name}"))
                        .map_err(|e| format!("Delete failed: {e}"));
                        SftpMsg::OpFinished { is_remote: true, result: res }
                    });
                } else {
                    let res = if is_dir { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
                    match res {
                        Ok(_) => {
                            self.status = format!("Deleted {name}");
                            let ld = self.local_dir.clone();
                            self.refresh_local(&ld);
                        }
                        Err(e) => self.status = format!("Delete failed: {e}"),
                    }
                }
            }
        }
    }

    fn refresh_local(&mut self, path: &str) {
        match list_local(Path::new(path)) {
            Ok((dir, entries)) => {
                self.local_dir = dir.clone();
                self.local_path_input = dir;
                self.local_entries = entries;
                self.local_selected = None;
            }
            Err(e) => self.status = e,
        }
    }

    fn refresh_remote(&mut self, context: &ComponentContext<Self>, path: String) {
        let Some(sftp) = self.sftp.clone() else { return };
        let rt = self.runtime.clone();
        let _ = context.spawn_background(move |_| {
            SftpMsg::RemoteLoaded(rt.block_on(list_remote(&sftp, &path)))
        });
    }

    fn build_pane(
        &self,
        is_remote: bool,
        title: &str,
        path_text: &str,
        entries: &[SftpFileEntry],
        selected: Option<usize>,
        context: &mut ViewContext<Self>,
    ) -> Border {
        let on_path = if is_remote {
            context.callback(|v: Rc<str>| SftpMsg::RemotePathInput(v.to_string()))
        } else {
            context.callback(|v: Rc<str>| SftpMsg::LocalPathInput(v.to_string()))
        };
        let header = Grid::new()
            .grid_row(0)
            .columns([GridLength::STAR, GridLength::Auto])
            .margin(Thickness::new(10.0, 8.0, 10.0, 6.0))
            .children((
                TextBlock::new()
                    .grid_column(0)
                    .text(title)
                    .font_size(13.0)
                    .foreground(Brush::Solid(TEXT_PRIMARY))
                    .vertical_alignment(VerticalAlignment::Center),
                StackPanel::new()
                    .grid_column(1)
                    .orientation(Orientation::Horizontal)
                    .spacing(2.0)
                    .children((
                        toolbar_icon_button("\u{E74A}", "Up", context.message(if is_remote { SftpMsg::RemoteUp } else { SftpMsg::LocalUp })),
                        toolbar_icon_button("\u{E72C}", "Refresh", context.message(if is_remote { SftpMsg::RemoteRefresh } else { SftpMsg::LocalRefresh })),
                        toolbar_icon_button("\u{E8F4}", "New Folder", context.message(SftpMsg::OpenNewFolder(is_remote))),
                        toolbar_icon_button("\u{E8AC}", "Rename", context.message(SftpMsg::OpenRename(is_remote))),
                        toolbar_icon_button("\u{E74D}", "Delete", context.message(SftpMsg::OpenDelete(is_remote))),
                    )),
            ));

        let path_bar = Grid::new()
            .grid_row(1)
            .columns([GridLength::STAR, GridLength::Pixel(6.0), GridLength::Auto])
            .margin(Thickness::new(10.0, 0.0, 10.0, 8.0))
            .children((
                TextBox::new().grid_column(0).text(path_text).on_text_changed(on_path),
                Button::new().style(ButtonStyle::Default).grid_column(2).content("Go").on_click(context.message(if is_remote { SftpMsg::RemoteGo } else { SftpMsg::LocalGo })),
            ));

        let rows: Vec<View> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let bg = if selected == Some(i) { TAB_ACTIVE_BG } else { TRANSPARENT };
                let icon = if e.is_dir { "\u{E8B7}" } else { "\u{E8A5}" };
                let icon_col = if e.is_dir { ACCENT_YELLOW } else { TEXT_SECONDARY };
                let dbl = context.message(if is_remote { SftpMsg::RemoteOpenDir(i) } else { SftpMsg::LocalOpenDir(i) }); Border::new().corner_radius(CornerRadius::uniform(4.0)).on_double_tapped(dbl).content(Button::new().style(ButtonStyle::Subtle)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .horizontal_content_alignment(HorizontalAlignment::Stretch)
                    .padding(Thickness::new(8.0, 4.0, 8.0, 4.0))
                    .background(Brush::Solid(bg))
                    .on_click(context.message(if is_remote { SftpMsg::RemoteSelect(i) } else { SftpMsg::LocalSelect(i) }))
                    
                    .content(
                        Grid::new()
                            .columns([GridLength::Pixel(22.0), GridLength::STAR, GridLength::Pixel(74.0), GridLength::Pixel(110.0)])
                            .children((
                                font_icon(icon, 13.0, icon_col).grid_column(0),
                                TextBlock::new().grid_column(1).text(&e.name).font_size(12.5).foreground(Brush::Solid(TEXT_PRIMARY)),
                                TextBlock::new().grid_column(2).text(format_size(e.size, e.is_dir)).font_size(11.5).foreground(Brush::Solid(TEXT_MUTED)).horizontal_alignment(HorizontalAlignment::Right),
                                TextBlock::new().grid_column(3).text(&e.modified).font_size(11.0).foreground(Brush::Solid(TEXT_MUTED)).horizontal_alignment(HorizontalAlignment::Right),
                            )),
                    )
                    ).into()
            })
            .collect();

        Border::new()
            .background(Brush::Solid(PANEL_BG))
            .border_brush(Brush::Solid(CARD_STROKE))
            .border_thickness(Thickness::uniform(1.0))
            .corner_radius(CornerRadius::uniform(8.0))
            .content(
                Grid::new()
                    .rows([GridLength::Auto, GridLength::Auto, GridLength::STAR])
                    .children((
                        header,
                        path_bar,
                        ScrollViewer::new()
                            .grid_row(2)
                            .margin(Thickness::new(6.0, 0.0, 6.0, 8.0))
                            .content(StackPanel::new().spacing(2.0).children(rows)),
                    )),
            )
    }
}














