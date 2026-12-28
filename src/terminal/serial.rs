use serial2::{CharSize, FlowControl, Parity, SerialPort, Settings, StopBits};
use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

pub enum SerialEvent {
    Data(Vec<u8>),
    Error(String),
    Closed(String),
}

#[derive(Clone, Debug)]
pub struct SerialConfig {
    pub port: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: SerialParity,
    pub stop_bits: u8,
    pub local_echo: bool,
    pub send_crlf: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialParity {
    None,
    Even,
    Odd,
}

impl SerialParity {
    pub const ALL: [Self; 3] = [Self::None, Self::Even, Self::Odd];
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Even => "Even",
            Self::Odd => "Odd",
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::None => 0,
            Self::Even => 1,
            Self::Odd => 2,
        }
    }
    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::None)
    }
}

pub fn list_serial_ports() -> Vec<String> {
    let mut ports: Vec<String> = SerialPort::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let s = p.to_string_lossy().to_string();
            s.strip_prefix(r"\\.\").unwrap_or(&s).to_string()
        })
        .collect();
    ports.sort();
    ports.dedup();
    ports
}

pub struct SerialSession {
    tx: Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
}

impl SerialSession {
    pub fn open(
        cfg: &SerialConfig,
        on_event: impl Fn(SerialEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let on_event = Arc::new(on_event);
        let baud = cfg.baud_rate;
        let data_bits = match cfg.data_bits {
            5 => CharSize::Bits5,
            6 => CharSize::Bits6,
            7 => CharSize::Bits7,
            _ => CharSize::Bits8,
        };
        let parity = match cfg.parity {
            SerialParity::None => Parity::None,
            SerialParity::Even => Parity::Even,
            SerialParity::Odd => Parity::Odd,
        };
        let stop_bits = match cfg.stop_bits {
            2 => StopBits::Two,
            _ => StopBits::One,
        };

        // Ensure COM10+ opens reliably on Windows by prefixing \\.\ if needed
        let open_path = if cfg.port.starts_with(r"\\.\") {
            cfg.port.clone()
        } else if cfg.port.to_ascii_uppercase().starts_with("COM") {
            format!(r"\\.\{}", cfg.port)
        } else {
            cfg.port.clone()
        };

        let mut port = SerialPort::open(&open_path, move |mut s: Settings| {
            s.set_raw();
            s.set_baud_rate(baud)?;
            s.set_char_size(data_bits);
            s.set_parity(parity);
            s.set_stop_bits(stop_bits);
            s.set_flow_control(FlowControl::None);
            Ok(s)
        })
        .map_err(|e| format!("Failed to open {} @ {}: {e}", cfg.port, cfg.baud_rate))?;

        let _ = port.set_read_timeout(Duration::from_millis(80));
        let _ = port.set_write_timeout(Duration::from_secs(2));
        // Assert DTR & RTS so USB-to-UART / CDC devices (CH340, CP2102, FT232, STM32, ESP32) accept & send data!
        let _ = port.set_dtr(true);
        let _ = port.set_rts(true);
        let _ = port.discard_buffers();

        let port_arc = Arc::new(port);
        let stop = Arc::new(AtomicBool::new(false));

        // Reader thread
        {
            let reader_port = Arc::clone(&port_arc);
            let stop_flag = Arc::clone(&stop);
            let ev_cb = Arc::clone(&on_event);
            let port_name = cfg.port.clone();
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while !stop_flag.load(Ordering::Relaxed) {
                    match reader_port.read(&mut buf) {
                        Ok(0) => {}
                        Ok(n) => ev_cb(SerialEvent::Data(buf[..n].to_vec())),
                        Err(e)
                            if matches!(
                                e.kind(),
                                ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted
                            ) => {}
                        Err(e) => {
                            if !stop_flag.load(Ordering::Relaxed) {
                                ev_cb(SerialEvent::Closed(format!(
                                    "Serial {port_name} read error: {e}"
                                )));
                            }
                            break;
                        }
                    }
                }
            });
        }

        // Dedicated writer thread so UI never blocks and TX errors are surfaced clearly!
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        {
            let writer_port = Arc::clone(&port_arc);
            let stop_flag = Arc::clone(&stop);
            let ev_cb = Arc::clone(&on_event);
            thread::spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(bytes) => {
                            let mut written = 0usize;
                            while written < bytes.len() && !stop_flag.load(Ordering::Relaxed) {
                                match writer_port.write(&bytes[written..]) {
                                    Ok(0) => {
                                        ev_cb(SerialEvent::Error(
                                            "Serial write returned 0 bytes".into(),
                                        ));
                                        break;
                                    }
                                    Ok(n) => written += n,
                                    Err(e)
                                        if matches!(
                                            e.kind(),
                                            ErrorKind::WouldBlock | ErrorKind::Interrupted
                                        ) => {}
                                    Err(e) => {
                                        ev_cb(SerialEvent::Error(format!(
                                            "Serial write error: {e}"
                                        )));
                                        break;
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        }

        Ok(Self { tx, stop })
    }

    pub fn write(&self, data: &[u8]) {
        let _ = self.tx.send(data.to_vec());
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for SerialSession {
    fn drop(&mut self) {
        self.close();
    }
}
