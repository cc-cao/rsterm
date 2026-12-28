use crate::model::KnownHostEntry;
use crate::storage::{KnownHostStatus, check_known_host};
use russh::ChannelMsg;
use russh::client::{self, Handle, Handler};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, oneshot};

pub enum SshEvent {
    Data(Vec<u8>),
    Status(String),
    Connected {
        handle: SshSessionHandle,
    },
    VerifyHostKey {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        old_fingerprint: Option<String>,
        respond: oneshot::Sender<bool>,
    },
    Error(String),
    Closed(String),
}

enum SshCommand {
    Write(Vec<u8>),
    Resize(u16, u16),
    Close,
}

#[derive(Clone)]
pub struct SshSessionHandle {
    cmd_tx: mpsc::UnboundedSender<SshCommand>,
    pub client: Arc<Mutex<Handle<ClientHandler>>>,
    pub host: String,
    pub port: u16,
    pub username: String,
}

impl SshSessionHandle {
    pub fn write(&self, data: Vec<u8>) {
        let _ = self.cmd_tx.send(SshCommand::Write(data));
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.cmd_tx.send(SshCommand::Resize(cols, rows));
    }

    pub fn close(&self) {
        let _ = self.cmd_tx.send(SshCommand::Close);
    }
}

pub struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: Vec<KnownHostEntry>,
    on_event: Arc<dyn Fn(SshEvent) + Send + Sync>,
}

impl Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pk = server_public_key.public_key();
        let algorithm = pk.algorithm().to_string();
        let fingerprint = pk.fingerprint(HashAlg::Sha256).to_string();
        match check_known_host(&self.known_hosts, &self.host, self.port, &fingerprint) {
            KnownHostStatus::Matched => Ok(true),
            KnownHostStatus::Unknown => {
                let (tx, rx) = oneshot::channel();
                (self.on_event)(SshEvent::VerifyHostKey {
                    host: self.host.clone(),
                    port: self.port,
                    algorithm,
                    fingerprint,
                    old_fingerprint: None,
                    respond: tx,
                });
                Ok(rx.await.unwrap_or(false))
            }
            KnownHostStatus::Mismatch { old_fingerprint } => {
                let (tx, rx) = oneshot::channel();
                (self.on_event)(SshEvent::VerifyHostKey {
                    host: self.host.clone(),
                    port: self.port,
                    algorithm,
                    fingerprint,
                    old_fingerprint: Some(old_fingerprint),
                    respond: tx,
                });
                Ok(rx.await.unwrap_or(false))
            }
        }
    }
}

pub fn connect_ssh(
    runtime: &tokio::runtime::Handle,
    host: String,
    port: u16,
    username: String,
    password: String,
    known_hosts: Vec<KnownHostEntry>,
    cols: u16,
    rows: u16,
    on_event: impl Fn(SshEvent) + Send + Sync + 'static,
) {
    let on_event: Arc<dyn Fn(SshEvent) + Send + Sync> = Arc::new(on_event);
    runtime.spawn(async move {
        (on_event)(SshEvent::Status(format!(
            "Connecting to {username}@{host}:{port}..."
        )));

        let mut cfg = client::Config::default();
        cfg.inactivity_timeout = Some(Duration::from_secs(3600));
        cfg.keepalive_interval = Some(Duration::from_secs(30));
        cfg.keepalive_max = 5;
        cfg.nodelay = true;
        let config = Arc::new(cfg);

        let handler = ClientHandler {
            host: host.clone(),
            port,
            known_hosts,
            on_event: Arc::clone(&on_event),
        };

        let mut handle = match client::connect(config, (host.as_str(), port), handler).await {
            Ok(h) => h,
            Err(e) => {
                (on_event)(SshEvent::Error(format!("Connection failed: {e}")));
                return;
            }
        };

        (on_event)(SshEvent::Status("Authenticating...".into()));
        match handle.authenticate_password(&username, &password).await {
            Ok(res) if res.success() => {}
            Ok(_) => {
                (on_event)(SshEvent::Error(
                    "Authentication failed: invalid username or password.".into(),
                ));
                return;
            }
            Err(e) => {
                (on_event)(SshEvent::Error(format!("Authentication error: {e}")));
                return;
            }
        }

        let mut channel = match handle.channel_open_session().await {
            Ok(ch) => ch,
            Err(e) => {
                (on_event)(SshEvent::Error(format!("Failed to open channel: {e}")));
                return;
            }
        };

        if let Err(e) = channel
            .request_pty(
                false,
                "xterm-256color",
                cols.max(10) as u32,
                rows.max(2) as u32,
                0,
                0,
                &[],
            )
            .await
        {
            (on_event)(SshEvent::Error(format!("PTY request failed: {e}")));
            return;
        }

        if let Err(e) = channel.request_shell(false).await {
            (on_event)(SshEvent::Error(format!("Shell request failed: {e}")));
            return;
        }

        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<SshCommand>();
        let client_arc = Arc::new(Mutex::new(handle));
        let session_handle = SshSessionHandle {
            cmd_tx,
            client: Arc::clone(&client_arc),
            host,
            port,
            username,
        };
        (on_event)(SshEvent::Connected {
            handle: session_handle,
        });

        let mut close_reason = String::from("Session closed");
        loop {
            tokio::select! {
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        SshCommand::Write(bytes) => {
                            if let Err(e) = channel.data(&bytes[..]).await {
                                close_reason = format!("Write error: {e}");
                                break;
                            }
                        }
                        SshCommand::Resize(c, r) => {
                            let _ = channel.window_change(c.max(10) as u32, r.max(2) as u32, 0, 0).await;
                        }
                        SshCommand::Close => {
                            let _ = channel.eof().await;
                            let _ = channel.close().await;
                            close_reason = "Disconnected by user".into();
                            break;
                        }
                    }
                }
                msg = channel.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { ref data }) => {
                            (on_event)(SshEvent::Data(data.to_vec()));
                        }
                        Some(ChannelMsg::ExtendedData { ref data, .. }) => {
                            (on_event)(SshEvent::Data(data.to_vec()));
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => {
                            close_reason = format!("Remote exited (status {exit_status})");
                        }
                        Some(ChannelMsg::Eof) => {}
                        Some(ChannelMsg::Close) | None => {
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        (on_event)(SshEvent::Closed(close_reason));
    });
}

