use crate::model::SftpFileEntry;
use crate::terminal::ssh::ClientHandler;
use chrono::{DateTime, Local, Utc};
use russh::client::Handle;
use russh_sftp::client::SftpSession;
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

pub async fn open_sftp(client: Arc<Mutex<Handle<ClientHandler>>>) -> Result<SftpSession, String> {
    let channel = {
        let handle = client.lock().await;
        handle
            .channel_open_session()
            .await
            .map_err(|e| format!("SFTP open channel failed: {e}"))?
    };
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("SFTP subsystem request failed: {e}"))?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| format!("SFTP init failed: {e}"))
}

pub async fn list_remote(sftp: &SftpSession, path: &str) -> Result<(String, Vec<SftpFileEntry>), String> {
    let resolved = sftp
        .canonicalize(path)
        .await
        .unwrap_or_else(|_| path.to_string());
    let entries = sftp
        .read_dir(&resolved)
        .await
        .map_err(|e| format!("Failed to list '{resolved}': {e}"))?;

    let mut list = Vec::new();
    for entry in entries {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let meta = entry.metadata();
        let is_dir = meta.is_dir();
        let size = meta.size.unwrap_or(0);
        let modified = meta
            .mtime
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts as i64, 0))
            .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let full_path = join_remote(&resolved, &name);
        list.push(SftpFileEntry {
            name,
            path: full_path,
            is_dir,
            size,
            modified,
        });
    }
    list.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok((resolved, list))
}

pub fn list_local(path: &Path) -> Result<(String, Vec<SftpFileEntry>), String> {
    let resolved = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf());
    let display = strip_verbatim(&resolved.to_string_lossy());
    let rd = std::fs::read_dir(&resolved)
        .map_err(|e| format!("Failed to list local '{display}': {e}"))?;
    let mut list = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().to_string();
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let modified = meta
            .modified()
            .ok()
            .map(|t| {
                let dt: DateTime<Local> = t.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_default();
        list.push(SftpFileEntry {
            name,
            path: strip_verbatim(&item.path().to_string_lossy()),
            is_dir,
            size,
            modified,
        });
    }
    list.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok((display, list))
}

pub fn strip_verbatim(s: &str) -> String {
    s.strip_prefix(r"\\?\").unwrap_or(s).to_string()
}

pub fn join_remote(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

pub fn parent_remote(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    match trimmed.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => trimmed[..idx].to_string(),
    }
}

pub async fn upload_file(
    sftp: &SftpSession,
    local_path: &Path,
    remote_path: &str,
    on_progress: impl Fn(u64, u64) + Send,
) -> Result<(), String> {
    let mut local = tokio::fs::File::open(local_path)
        .await
        .map_err(|e| format!("Failed to open local file: {e}"))?;
    let total = local.metadata().await.map(|m| m.len()).unwrap_or(0);
    let mut remote = sftp
        .create(remote_path)
        .await
        .map_err(|e| format!("Failed to create remote file '{remote_path}': {e}"))?;

    let mut buf = vec![0u8; 64 * 1024];
    let mut sent = 0u64;
    loop {
        let n = local
            .read(&mut buf)
            .await
            .map_err(|e| format!("Local read error: {e}"))?;
        if n == 0 {
            break;
        }
        remote
            .write_all(&buf[..n])
            .await
            .map_err(|e| format!("Remote write error: {e}"))?;
        sent += n as u64;
        on_progress(sent, total);
    }
    remote
        .flush()
        .await
        .map_err(|e| format!("Remote flush error: {e}"))?;
    let _ = remote.shutdown().await;
    Ok(())
}

pub async fn download_file(
    sftp: &SftpSession,
    remote_path: &str,
    local_path: &Path,
    on_progress: impl Fn(u64, u64) + Send,
) -> Result<(), String> {
    let meta = sftp
        .metadata(remote_path)
        .await
        .map_err(|e| format!("Failed to stat remote file: {e}"))?;
    let total = meta.size.unwrap_or(0);
    let mut remote = sftp
        .open(remote_path)
        .await
        .map_err(|e| format!("Failed to open remote file '{remote_path}': {e}"))?;
    let mut local = tokio::fs::File::create(local_path)
        .await
        .map_err(|e| format!("Failed to create local file: {e}"))?;

    let mut buf = vec![0u8; 64 * 1024];
    let mut received = 0u64;
    loop {
        let n = remote
            .read(&mut buf)
            .await
            .map_err(|e| format!("Remote read error: {e}"))?;
        if n == 0 {
            break;
        }
        local
            .write_all(&buf[..n])
            .await
            .map_err(|e| format!("Local write error: {e}"))?;
        received += n as u64;
        on_progress(received, total);
    }
    local
        .flush()
        .await
        .map_err(|e| format!("Local flush error: {e}"))?;
    Ok(())
}

pub fn format_size(bytes: u64, is_dir: bool) -> String {
    if is_dir {
        return "--".to_string();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
