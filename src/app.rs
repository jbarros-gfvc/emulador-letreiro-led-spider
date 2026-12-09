use crate::transport::{
    self, DataBitsSetting, EmulatorConfig, ParitySetting, StopBitsSetting, TransportKind,
    WorkerEvent, WorkerHandle,
};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, Vec2};
use std::collections::VecDeque;
use std::fs;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "spider-emulator.json";
const MATRIX_COLUMNS: usize = 64;
const MATRIX_ROWS: usize = 16;

pub struct EmulatorApp {
    config: EmulatorConfig,
    tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
    worker: Option<WorkerHandle>,
    status: String,
    logs: VecDeque<String>,
    message: String,
    repetitions: u8,
    expires_at: Option<Instant>,
    scroll_started: Instant,
    serial_ports: Vec<String>,
    config_feedback: String,
}

impl Default for EmulatorApp {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let config = fs::read_to_string(CONFIG_FILE)
            .ok()
            .and_then(|json| serde_json::from_str::<EmulatorConfig>(&json).ok())
            .unwrap_or_default();
        Self {
            config,
            tx,
            rx,
            worker: None,
            status: "Desconectado".to_owned(),
            logs: VecDeque::new(),
            message: String::new(),
            repetitions: 0x30,
            expires_at: None,
            scroll_started: Instant::now(),
            serial_ports: Vec::new(),
            config_feedback: String::new(),
        }
    }
}

impl EmulatorApp {
    fn poll_events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                WorkerEvent::Status(status) => {
                    self.status = status.clone();
                    self.push_log(status);
                }
                WorkerEvent::Log(log) => self.push_log(log),
                WorkerEvent::ShowMessage { text, repetitions } => {
                    self.message = text;
                    self.repetitions = repetitions;
                    self.scroll_started = Instant::now();
                    self.expires_at = if repetitions == 0x30 {
                        None
                    } else {
                        Some(Instant::now() + Duration::from_secs((repetitions - 0x30) as u64))
                    };
                }
                WorkerEvent::ClearQuickMessage => {
                    self.message.clear();
                    self.expires_at = None;
                }
                WorkerEvent::Finished => {
                    let _ = self.worker.take();
                }
            }
        }

        if self.expires_at.is_some_and(|expires| Instant::now() >= expires) {
            self.message.clear();
            self.expires_at = None;
            self.push_log("Duração da mensagem rápida encerrada.".to_owned());
        }
    }

    fn push_log(&mut self, line: String) {
        self.logs.push_back(line);
        while self.logs.len() > 80 {
            self.logs.pop_front();
        }
    }

    fn save_config(&mut self) {
        match serde_json::to_string_pretty(&self.config)
            .map_err(|error| error.to_string())
            .and_then(|json| fs::write(CONFIG_FILE, json).map_err(|error| error.to_string()))
        {
            Ok(()) => self.config_feedback = format!("Configuração salva em {CONFIG_FILE}."),
            Err(error) => self.config_feedback = format!("Falha ao salvar configuração: {error}"),
        }
    }

    fn toggle_connection(&mut self) {
        if let Some(mut worker) = self.worker.take() {
            worker.stop();
            self.status = "Desconectado".to_owned();
            self.push_log("Transporte parado pelo usuário.".to_owned());
            return;
        }

        if !(1..=32).contains(&self.config.panel_address) {
            self.status = "Endereço inválido; use um valor de 1 a 32.".to_owned();
            return;
        }
        if self.config.transport == TransportKind::Tcp {
            if self.config.tcp_port == 0 {
                self.status = "A porta TCP deve ficar entre 1 e 65535.".to_owned();
                return;
            }
            if self.config.tcp_bind_ip.parse::<std::net::IpAddr>().is_err() {
                self.status = "Endereço IP inválido.".to_owned();
                return;
            }
        } else if self.config.baud_rate == 0 {
            self.status = "A taxa serial deve ser maior que zero.".to_owned();
            return;
        }

        let _ = self.tx.send(WorkerEvent::Status("Iniciando transporte…".to_owned()));
        match transport::start(self.config.clone(), self.tx.clone()) {
            Ok(worker) => {
                self.worker = Some(worker);
                self.save_config();
            }
            Err(error) => self.status = error,
        }
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Configuração do dispositivo");
        ui.horizontal(|ui| {
            ui.label("Transporte");
            egui::ComboBox::from_id_salt("transport_kind")
                .selected_text(match self.config.transport {
                    TransportKind::Serial => "Serial (RS-232 / adaptador RS-485)",
                    TransportKind::Tcp => "TCP/IP (aguardar controlador)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.config.transport, TransportKind::Serial, "Serial");
                    ui.selectable_value(&mut self.config.transport, TransportKind::Tcp, "TCP/IP");
                });
            ui.add_space(16.0);
            ui.label("Endereço do painel");
            ui.add(egui::DragValue::new(&mut self.config.panel_address).range(1..=32));
            ui.label("(1–32)");
        });

        match self.config.transport {
            TransportKind::Serial => self.draw_serial_settings(ui),
            TransportKind::Tcp => self.draw_tcp_settings(ui),
        }

        ui.horizontal(|ui| {
            ui.label("Cor do painel");
            egui::ComboBox::from_id_salt("panel_color")
                .selected_text(self.config.panel_color.as_str())
                .show_ui(ui, |ui| {
                    for color in ["Âmbar", "Vermelho", "Verde", "RGB"] {
                        ui.selectable_value(&mut self.config.panel_color, color.to_owned(), color);
                    }
                });
            ui.label("Representação visual aproximada");
        });

        ui.horizontal(|ui| {
            let button = if self.worker.is_some() { "Parar emulador" } else { "Iniciar emulador" };
            if ui.button(button).clicked() {
                self.toggle_connection();
            }
            if ui.button("Salvar configuração").clicked() {
                self.save_config();
            }
            ui.label(RichText::new(self.status.as_str()).strong());
        });
        if !self.config_feedback.is_empty() {
            ui.label(self.config_feedback.as_str());
        }
    }

    fn draw_serial_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Porta");
            ui.add(egui::TextEdit::singleline(&mut self.config.serial_port).desired_width(110.0));
            if ui.button("Listar portas").clicked() {
                self.serial_ports = match serialport::available_ports() {
                    Ok(ports) => ports.into_iter().map(|port| port.port_name).collect(),
                    Err(error) => {
                        self.config_feedback = format!("Falha ao listar portas: {error}");
                        Vec::new()
                    }
                };
            }
            if !self.serial_ports.is_empty() {
                egui::ComboBox::from_id_salt("serial_ports")
                    .selected_text("Portas encontradas")
                    .show_ui(ui, |ui| {
                        for port in &self.serial_ports {
                            ui.selectable_value(&mut self.config.serial_port, port.clone(), port.as_str());
                        }
                    });
            }
            ui.label("Baud");
            ui.add(egui::DragValue::new(&mut self.config.baud_rate).range(1..=1_000_000));
        });

        ui.horizontal(|ui| {
            ui.label("Bits de dados");
            egui::ComboBox::from_id_salt("data_bits")
                .selected_text(match self.config.data_bits { DataBitsSetting::Seven => "7", DataBitsSetting::Eight => "8" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.config.data_bits, DataBitsSetting::Seven, "7");
                    ui.selectable_value(&mut self.config.data_bits, DataBitsSetting::Eight, "8");
                });
            ui.label("Paridade");
            egui::ComboBox::from_id_salt("parity")
                .selected_text(match self.config.parity { ParitySetting::None => "Nenhuma", ParitySetting::Even => "Par", ParitySetting::Odd => "Ímpar" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.config.parity, ParitySetting::None, "Nenhuma");
                    ui.selectable_value(&mut self.config.parity, ParitySetting::Even, "Par");
                    ui.selectable_value(&mut self.config.parity, ParitySetting::Odd, "Ímpar");
                });
            ui.label("Bits de parada");
            egui::ComboBox::from_id_salt("stop_bits")
                .selected_text(match self.config.stop_bits { StopBitsSetting::One => "1", StopBitsSetting::Two => "2" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.config.stop_bits, StopBitsSetting::One, "1");
                    ui.selectable_value(&mut self.config.stop_bits, StopBitsSetting::Two, "2");
                });
        });
        ui.label("Padrão do manual: 4800 baud, 8 bits, sem paridade, 1 bit de parada (8N1).");
    }

    fn draw_tcp_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("IP local para escuta");
            ui.add(egui::TextEdit::singleline(&mut self.config.tcp_bind_ip).desired_width(150.0));
            ui.label("Porta");
            ui.add(egui::DragValue::new(&mut self.config.tcp_port).range(1..=65535));
            ui.label("Padrão do emulador: 0.0.0.0:5000 (editável)");
        });
        ui.label("O manual não especifica a porta nem confirma o papel cliente/servidor; este modo escuta conexões TCP.");
    }
}

impl eframe::App for EmulatorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events();
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Emulador de Letreiro Spider");
            ui.label("Dispositivo virtual: recebe quadros do software controlador externo.");
            ui.add_space(8.0);
            draw_sign(ui, &self.message, &self.config.panel_color, self.scroll_started);
            let repetitions = if self.repetitions == 0x30 {
                "permanente".to_owned()
            } else {
                format!("~{} s", self.repetitions - 0x30)
            };
            ui.label(if self.message.is_empty() {
                "Sem mensagem rápida ativa".to_owned()
            } else {
                format!("Exibindo mensagem rápida ({repetitions}): {}", self.message)
            });
            ui.separator();
            self.draw_settings(ui);
            ui.separator();
            ui.heading("Comunicação");
            egui::ScrollArea::vertical().max_height(115.0).stick_to_bottom(true).show(ui, |ui| {
                if self.logs.is_empty() {
                    ui.label("Nenhum quadro recebido ainda.");
                }
                for line in &self.logs {
                    ui.label(line.as_str());
                }
            });
        });
        if !self.message.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30));
        } else if self.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn draw_sign(ui: &mut egui::Ui, message: &str, color_name: &str, started: Instant) {
    let available = ui.available_width().max(420.0);
    let desired = Vec2::new(available, 205.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, Color32::from_rgb(15, 17, 20));
    painter.rect_stroke(rect, 8.0_f32, Stroke::new(2.0_f32, Color32::from_rgb(55, 60, 65)), egui::StrokeKind::Inside);

    let led = match color_name {
        "Vermelho" => Color32::from_rgb(255, 45, 35),
        "Verde" => Color32::from_rgb(50, 255, 80),
        "RGB" => Color32::from_rgb(255, 85, 45),
        _ => Color32::from_rgb(255, 174, 35),
    };
    let pitch_x = (rect.width() - 30.0) / MATRIX_COLUMNS as f32;
    let pitch_y = (rect.height() - 30.0) / MATRIX_ROWS as f32;
    let pitch = pitch_x.min(pitch_y).max(2.0);
    let dot_radius = (pitch * 0.28).max(1.0);
    let origin = egui::pos2(
        rect.center().x - pitch * MATRIX_COLUMNS as f32 / 2.0,
        rect.center().y - pitch * MATRIX_ROWS as f32 / 2.0,
    );

    for row in 0..MATRIX_ROWS {
        for column in 0..MATRIX_COLUMNS {
            let point = egui::pos2(origin.x + (column as f32 + 0.5) * pitch, origin.y + (row as f32 + 0.5) * pitch);
            painter.circle_filled(point, dot_radius, Color32::from_rgb(42, 35, 27));
        }
    }

    if message.is_empty() {
        return;
    }
    let chars: Vec<char> = message.to_uppercase().chars().collect();
    let text_columns = chars.len() as f32 * 6.0;
    let elapsed = started.elapsed().as_secs_f32();
    let start_column = if text_columns <= MATRIX_COLUMNS as f32 {
        (MATRIX_COLUMNS as f32 - text_columns) / 2.0
    } else {
        MATRIX_COLUMNS as f32 - (elapsed * 10.0) % (text_columns + MATRIX_COLUMNS as f32)
    };
    for (index, ch) in chars.iter().enumerate() {
        let x = start_column + index as f32 * 6.0;
        if x < -5.0 || x >= MATRIX_COLUMNS as f32 {
            continue;
        }
        let glyph = glyph_for(*ch);
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    let matrix_x = x + column as f32;
                    if (0.0..MATRIX_COLUMNS as f32).contains(&matrix_x) {
                        let point = egui::pos2(origin.x + (matrix_x + 0.5) * pitch, origin.y + (row as f32 + 4.5) * pitch);
                        painter.circle_filled(point, dot_radius * 1.08, led);
                    }
                }
            }
        }
    }
}

fn glyph_for(ch: char) -> [u8; 7] {
    let normalized = match ch {
        'Á' | 'À' | 'Â' | 'Ã' => 'A',
        'É' | 'Ê' => 'E',
        'Í' => 'I',
        'Ó' | 'Ô' | 'Õ' => 'O',
        'Ú' => 'U',
        'Ç' => 'C',
        'Ñ' => 'N',
        other => other,
    };
    match normalized {
        'A' => [14, 17, 17, 31, 17, 17, 17], 'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14], 'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31], 'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15], 'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14], 'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17], 'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17], 'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14], 'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13], 'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30], 'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14], 'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10], 'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4], 'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14], '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31], '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2], '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14], '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14], '9' => [14, 17, 17, 15, 1, 1, 14],
        '-' => [0, 0, 0, 31, 0, 0, 0], '_' => [0, 0, 0, 0, 0, 0, 31],
        '.' => [0, 0, 0, 0, 0, 12, 12], ',' => [0, 0, 0, 0, 4, 4, 8],
        ':' => [0, 12, 12, 0, 12, 12, 0], '!' => [4, 4, 4, 4, 4, 0, 4],
        '?' => [14, 17, 1, 2, 4, 0, 4], '/' => [1, 2, 2, 4, 8, 8, 16],
        '+' => [0, 4, 4, 31, 4, 4, 0], '=' => [0, 31, 0, 31, 0, 0, 0],
        _ => [0; 7],
    }
}
