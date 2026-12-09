//! Adaptadores de transporte para a mesma máquina de protocolo.

use crate::clock::{self, PanelDateTime};
use crate::font::CustomGraphic;
use crate::protocol::{
    self, CMD_CLEAR_SLOTS, CMD_FULL_MESSAGE, CMD_INSTANT_QUICK_MESSAGE,
    CMD_INSTANT_QUICK_MESSAGE_RESTART, CMD_OUT_QUICK_MESSAGE, CMD_QUICK_MESSAGE, CMD_SET_CLOCK,
    CMD_UPLOAD_GRAPHIC, DisplayMessage, Frame, FrameDecoder, FrameKind,
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportKind { Serial, Tcp }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataBitsSetting { Seven, Eight }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParitySetting { None, Even, Odd }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopBitsSetting { One, Two }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EmulatorConfig {
    pub transport: TransportKind,
    pub panel_address: u8,
    pub serial_port: String,
    pub baud_rate: u32,
    pub data_bits: DataBitsSetting,
    pub parity: ParitySetting,
    pub stop_bits: StopBitsSetting,
    pub tcp_bind_ip: String,
    pub tcp_port: u16,
    pub panel_color: String,
    pub simulated_temp_c: i32,
    pub panel_lines: u8,
    pub panel_columns: u16,
}

impl Default for EmulatorConfig {
    fn default() -> Self {
        Self {
            transport: TransportKind::Serial,
            panel_address: 1,
            serial_port: "COM1".to_owned(),
            baud_rate: 4800,
            data_bits: DataBitsSetting::Eight,
            parity: ParitySetting::None,
            stop_bits: StopBitsSetting::One,
            tcp_bind_ip: "0.0.0.0".to_owned(),
            tcp_port: 5000,
            panel_color: "Tricolor (RGY)".to_owned(),
            simulated_temp_c: 25,
            panel_lines: 1,
            panel_columns: 64,
        }
    }
}

impl EmulatorConfig {
    /// Normaliza dimensões do painel para valores suportados (1-2 linhas, 64/96/128 colunas).
    pub fn sanitize_layout(&mut self) {
        if self.panel_lines != 1 && self.panel_lines != 2 {
            self.panel_lines = 1;
        }
        if !matches!(self.panel_columns, 64 | 96 | 128) {
            self.panel_columns = 64;
        }
    }

    pub fn matrix_rows(&self) -> usize {
        (self.panel_lines.clamp(1, 2) as usize) * 16
    }

    pub fn matrix_columns(&self) -> usize {
        match self.panel_columns {
            96 => 96,
            128 => 128,
            _ => 64,
        }
    }
}

#[derive(Debug)]
pub enum WorkerEvent {
    Status(String),
    Log(String),
    ShowMessage(DisplayMessage),
    ClearQuickMessage,
    SetClock(PanelDateTime),
    UploadGraphic { slot: u8, graphic: CustomGraphic },
    Finished,
}

pub struct WorkerHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) { self.stop(); }
}

pub fn start(config: EmulatorConfig, events: Sender<WorkerEvent>) -> Result<WorkerHandle, String> {
    if !(1..=0x20).contains(&config.panel_address) {
        return Err("Endereço do painel deve ficar entre 1 e 32.".to_owned());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let finished_events = events.clone();
    let thread = thread::Builder::new()
        .name("spider-transport".to_owned())
        .spawn(move || {
            match config.transport {
                TransportKind::Serial => serial_worker(config, worker_stop, events),
                TransportKind::Tcp => tcp_worker(config, worker_stop, events),
            }
            let _ = finished_events.send(WorkerEvent::Finished);
        })
        .map_err(|error| format!("Não foi possível iniciar a conexão: {error}"))?;
    Ok(WorkerHandle { stop, thread: Some(thread) })
}

fn serial_worker(config: EmulatorConfig, stop: Arc<AtomicBool>, events: Sender<WorkerEvent>) {
    let data_bits = match config.data_bits {
        DataBitsSetting::Seven => serialport::DataBits::Seven,
        DataBitsSetting::Eight => serialport::DataBits::Eight,
    };
    let parity = match config.parity {
        ParitySetting::None => serialport::Parity::None,
        ParitySetting::Even => serialport::Parity::Even,
        ParitySetting::Odd => serialport::Parity::Odd,
    };
    let stop_bits = match config.stop_bits {
        StopBitsSetting::One => serialport::StopBits::One,
        StopBitsSetting::Two => serialport::StopBits::Two,
    };
    let mut port = match serialport::new(&config.serial_port, config.baud_rate)
        .data_bits(data_bits).parity(parity).stop_bits(stop_bits)
        .timeout(Duration::from_millis(100)).open()
    {
        Ok(port) => port,
        Err(error) => {
            let _ = events.send(WorkerEvent::Status(format!("Falha na serial: {error}")));
            return;
        }
    };
    let _ = events.send(WorkerEvent::Status(format!(
        "Serial conectada: {} @ {} baud", config.serial_port, config.baud_rate
    )));
    receive_loop(&mut *port, config.panel_address, &stop, &events);
    let _ = events.send(WorkerEvent::Status("Serial desconectada.".to_owned()));
}

fn tcp_worker(config: EmulatorConfig, stop: Arc<AtomicBool>, events: Sender<WorkerEvent>) {
    let bind_address = format!("{}:{}", config.tcp_bind_ip, config.tcp_port);
    let listener = match TcpListener::bind(&bind_address) {
        Ok(listener) => listener,
        Err(error) => {
            let _ = events.send(WorkerEvent::Status(format!("Falha ao abrir TCP {bind_address}: {error}")));
            return;
        }
    };
    if let Err(error) = listener.set_nonblocking(true) {
        let _ = events.send(WorkerEvent::Status(format!("Falha ao configurar TCP: {error}")));
        return;
    }
    let _ = events.send(WorkerEvent::Status(format!("Aguardando controlador em {bind_address}")));
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((mut stream, peer)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let _ = events.send(WorkerEvent::Status(format!("Controlador conectado: {peer}")));
                receive_loop(&mut stream, config.panel_address, &stop, &events);
                let _ = events.send(WorkerEvent::Status("Controlador desconectado; aguardando reconexão.".to_owned()));
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                let _ = events.send(WorkerEvent::Status(format!("Erro no listener TCP: {error}")));
                break;
            }
        }
    }
}

fn receive_loop<T: Read + Write + ?Sized>(
    stream: &mut T,
    panel_address: u8,
    stop: &AtomicBool,
    events: &Sender<WorkerEvent>,
) {
    let mut decoder = FrameDecoder::default();
    let mut bytes = [0u8; 512];
    while !stop.load(Ordering::Relaxed) {
        match stream.read(&mut bytes) {
            Ok(0) => break,
            Ok(count) => for decoded in decoder.push(&bytes[..count]) {
                let (_accepted, log, response_bytes) = match decoded {
                    Err(error) => (false, format!("Quadro rejeitado: {error:?}"), vec![protocol::NAK]),
                    Ok(frame) => {
                        let proto = match frame.kind {
                            FrameKind::Bcc => "BCC",
                            FrameKind::Crc16 { .. } => "CRC16",
                        };
                        let preview_len = frame.data.len().min(64);
                        let hex = protocol::format_hex(&frame.data[..preview_len]);
                        let suffix = if frame.data.len() > preview_len { " …" } else { "" };
                        let _ = events.send(WorkerEvent::Log(format!(
                            "RX [{proto}] DEST={:02X} CMD={:02X}h LEN={} DATA=[{hex}{suffix}]",
                            frame.destination,
                            frame.command,
                            frame.data.len()
                        )));
                        let (accepted, log) = process_frame(&frame, panel_address, events);
                        let resp = protocol::build_response(&frame.kind, frame.command, accepted);
                        (accepted, log, resp)
                    }
                };
                if let Err(error) = stream.write_all(&response_bytes) {
                    let _ = events.send(WorkerEvent::Status(format!("Falha ao responder: {error}")));
                    return;
                }
                let _ = events.send(WorkerEvent::Log(log));
            },
            Err(error) if matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {}
            Err(error) => {
                let _ = events.send(WorkerEvent::Status(format!("Erro de leitura: {error}")));
                break;
            }
        }
    }
}

fn process_frame(frame: &Frame, panel_address: u8, events: &Sender<WorkerEvent>) -> (bool, String) {
    if frame.destination != panel_address {
        return (false, format!("Destino {:02X} diferente do painel {:02X}.", frame.destination, panel_address));
    }
    match frame.command {
        CMD_QUICK_MESSAGE
        | CMD_INSTANT_QUICK_MESSAGE
        | CMD_INSTANT_QUICK_MESSAGE_RESTART
        | CMD_FULL_MESSAGE => match protocol::decode_message(frame) {
            Some(msg) => {
                let text_preview = msg.plain_text.clone();
                let font_label = msg.primary_font_label();
                let _ = events.send(WorkerEvent::ShowMessage(msg));
                let cmd_name = match frame.command {
                    CMD_QUICK_MESSAGE => "QuickMessage (82h)",
                    CMD_INSTANT_QUICK_MESSAGE => "InstantQuickMessage (A2h)",
                    CMD_INSTANT_QUICK_MESSAGE_RESTART => "InstantQuickMessageRestart (92h)",
                    CMD_FULL_MESSAGE => "FullMessage (52h)",
                    _ => "Mensagem",
                };
                (true, format!("{cmd_name} aceito [{font_label}] -> \"{text_preview}\""))
            }
            None => (false, format!("Comando {:02X}h sem dados de mensagem válidos.", frame.command)),
        },
        CMD_OUT_QUICK_MESSAGE | CMD_CLEAR_SLOTS => {
            let _ = events.send(WorkerEvent::ClearQuickMessage);
            let msg = if frame.command == CMD_CLEAR_SLOTS {
                "ClearSlots (84h) aceito; slots apagados."
            } else {
                "OutQuickMessage (83h) aceito; mensagem rápida encerrada."
            };
            (true, msg.to_owned())
        }
        CMD_SET_CLOCK => match clock::parse_set_clock_crc16(&frame.data) {
            Some(dt) => {
                let _ = events.send(WorkerEvent::SetClock(dt));
                (
                    true,
                    format!(
                        "SetClock (88h) aceito -> {:02}/{:02}/{:04} {:02}:{:02}:{:02}",
                        dt.day, dt.month, dt.year, dt.hour, dt.minute, dt.second
                    ),
                )
            }
            None => (true, "SetClock (88h) aceito (formato alternativo).".to_owned()),
        },
        CMD_UPLOAD_GRAPHIC => match protocol::parse_upload_graphic(&frame.data) {
            Some((slot, graphic)) => {
                let _ = events.send(WorkerEvent::UploadGraphic { slot, graphic });
                (true, format!("Gráfico 16x16 (67h) gravado no slot 0x{slot:02X}."))
            }
            None => (false, "Gráfico (67h) inválido (esperado slot 31h..3Ah + 64 bytes).".to_owned()),
        },
        other => (false, format!("Comando {other:02X}h não implementado; NAK enviado.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_panel_layout_dimensions() {
        let mut cfg = EmulatorConfig::default();
        assert_eq!((cfg.matrix_rows(), cfg.matrix_columns()), (16, 64));

        cfg.panel_lines = 2;
        cfg.panel_columns = 96;
        cfg.sanitize_layout();
        assert_eq!((cfg.matrix_rows(), cfg.matrix_columns()), (32, 96));

        cfg.panel_lines = 2;
        cfg.panel_columns = 128;
        cfg.sanitize_layout();
        assert_eq!((cfg.matrix_rows(), cfg.matrix_columns()), (32, 128));

        // Valores inválidos voltam ao padrão seguro
        cfg.panel_lines = 5;
        cfg.panel_columns = 50;
        cfg.sanitize_layout();
        assert_eq!((cfg.matrix_rows(), cfg.matrix_columns()), (16, 64));
    }
}

