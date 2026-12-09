use crate::font;
use crate::protocol::{DisplayMessage, LedColor, LinePosition, ScrollMode, StyledChar};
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
    message: DisplayMessage,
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
            message: DisplayMessage {
                chars: Vec::new(),
                plain_text: String::new(),
                repetitions: 0x30,
            },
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
                WorkerEvent::ShowMessage(msg) => {
                    let repetitions = msg.repetitions;
                    self.message = msg;
                    self.scroll_started = Instant::now();
                    self.expires_at = if repetitions <= 0x30 {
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
                    for color in ["Tricolor (RGY)", "Âmbar", "Vermelho", "Verde", "RGB"] {
                        ui.selectable_value(&mut self.config.panel_color, color.to_owned(), color);
                    }
                });
            ui.label("Tricolor/RGB respeita cor enviada no protocolo");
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
            ui.label("Dispositivo virtual 16×64: recebe quadros BCC e CRC16 com fontes, cores e rolagem.");
            ui.add_space(8.0);
            draw_sign(ui, &self.message, &self.config.panel_color, self.scroll_started);
            let repetitions = if self.message.repetitions <= 0x30 {
                "permanente".to_owned()
            } else {
                format!("~{} s", self.message.repetitions - 0x30)
            };
            ui.label(if self.message.is_empty() {
                "Sem mensagem ativa".to_owned()
            } else {
                format!(
                    "Exibindo ({repetitions}, fonte {}): {}",
                    self.message.primary_font_label(),
                    self.message.plain_text
                )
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

fn draw_sign(ui: &mut egui::Ui, message: &DisplayMessage, panel_color: &str, started: Instant) {
    let available = ui.available_width().max(420.0);
    let desired = Vec2::new(available, 205.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, Color32::from_rgb(15, 17, 20));
    painter.rect_stroke(
        rect,
        8.0_f32,
        Stroke::new(2.0_f32, Color32::from_rgb(55, 60, 65)),
        egui::StrokeKind::Inside,
    );

    let pitch_x = (rect.width() - 30.0) / MATRIX_COLUMNS as f32;
    let pitch_y = (rect.height() - 30.0) / MATRIX_ROWS as f32;
    let pitch = pitch_x.min(pitch_y).max(2.0);
    let dot_radius = (pitch * 0.30).max(1.0);
    let origin = egui::pos2(
        rect.center().x - pitch * MATRIX_COLUMNS as f32 / 2.0,
        rect.center().y - pitch * MATRIX_ROWS as f32 / 2.0,
    );

    // Framebuffer da matriz LED 16x64 (None = LED apagado, Some(cor) = LED aceso)
    let mut framebuffer = [[Option::<Color32>::None; MATRIX_COLUMNS]; MATRIX_ROWS];

    if !message.is_empty() {
        let elapsed = started.elapsed().as_secs_f32();
        let blink_visible = ((elapsed * 1000.0) as u64 / 350).is_multiple_of(2);

        let top_lane: Vec<&StyledChar> = message
            .chars
            .iter()
            .filter(|c| c.position == LinePosition::Top)
            .collect();
        let bottom_lane: Vec<&StyledChar> = message
            .chars
            .iter()
            .filter(|c| c.position == LinePosition::Bottom)
            .collect();
        let center_lane: Vec<&StyledChar> = message
            .chars
            .iter()
            .filter(|c| matches!(c.position, LinePosition::Center | LinePosition::Full))
            .collect();

        for lane in [&top_lane, &bottom_lane, &center_lane] {
            if !lane.is_empty() {
                rasterize_lane(lane, panel_color, elapsed, blink_visible, &mut framebuffer);
            }
        }
    }

    let led_off = Color32::from_rgb(36, 32, 28);
    for (row, line) in framebuffer.iter().enumerate() {
        let py = origin.y + (row as f32 + 0.5) * pitch;
        for (column, pixel) in line.iter().enumerate() {
            let px = origin.x + (column as f32 + 0.5) * pitch;
            let point = egui::pos2(px, py);
            match pixel {
                Some(color) => {
                    painter.circle_filled(point, dot_radius * 1.12, *color);
                }
                None => {
                    painter.circle_filled(point, dot_radius, led_off);
                }
            }
        }
    }
}

fn rasterize_lane(
    lane: &[&StyledChar],
    panel_color: &str,
    elapsed: f32,
    blink_visible: bool,
    framebuffer: &mut [[Option<Color32>; MATRIX_COLUMNS]; MATRIX_ROWS],
) {
    let total_cols: usize = lane
        .iter()
        .enumerate()
        .map(|(idx, sc)| {
            if idx + 1 == lane.len() {
                sc.font.dimensions().0
            } else {
                sc.font.advance()
            }
        })
        .sum();

    let wants_scroll =
        lane.iter().any(|c| c.scroll == ScrollMode::Scroll) || total_cols > MATRIX_COLUMNS;
    let speed = lane[0].speed.cols_per_sec();

    let start_col: f32 = if wants_scroll {
        let cycle = (total_cols + MATRIX_COLUMNS) as f32;
        MATRIX_COLUMNS as f32 - (elapsed * speed) % cycle
    } else if lane.first().is_some_and(|c| c.ch == ' ') {
        // Texto fixo com espaços iniciais (ex: alinhamento manual do Editor) mantém alinhamento à esquerda
        0.0
    } else {
        ((MATRIX_COLUMNS - total_cols) as f32) / 2.0
    };

    let mut cursor_x = start_col.floor() as isize;
    for sc in lane {
        let (w, h) = sc.font.dimensions();
        let advance = sc.font.advance() as isize;

        if !(sc.blink && !blink_visible) && cursor_x + w as isize > 0 && cursor_x < MATRIX_COLUMNS as isize {
            let y_offset = if sc.font.is_full_height() {
                (MATRIX_ROWS.saturating_sub(h)) / 2
            } else {
                match sc.position {
                    LinePosition::Top => 0,
                    LinePosition::Bottom => MATRIX_ROWS.saturating_sub(h),
                    LinePosition::Center | LinePosition::Full => (MATRIX_ROWS.saturating_sub(h)) / 2,
                }
            };

            for gy in 0..h {
                let row = y_offset + gy;
                if row >= MATRIX_ROWS {
                    continue;
                }
                for gx in 0..w {
                    let col = cursor_x + gx as isize;
                    if !(0..MATRIX_COLUMNS as isize).contains(&col) {
                        continue;
                    }
                    if font::glyph_pixel(sc.ch, sc.font, gx, gy) {
                        let led_color = resolve_led_color(panel_color, sc.color, row);
                        framebuffer[row][col as usize] = Some(led_color);
                    }
                }
            }
        }

        cursor_x += advance;
    }
}

fn resolve_led_color(panel_color: &str, msg_color: LedColor, row: usize) -> Color32 {
    let tricolor = matches!(panel_color, "Tricolor (RGY)" | "RGB");
    if !tricolor {
        return match panel_color {
            "Vermelho" => Color32::from_rgb(255, 40, 30),
            "Verde" => Color32::from_rgb(45, 255, 75),
            _ => Color32::from_rgb(255, 174, 35),
        };
    }

    match msg_color {
        LedColor::Red1 => Color32::from_rgb(255, 38, 30),
        LedColor::Red2 => Color32::from_rgb(175, 25, 20),
        LedColor::Green1 => Color32::from_rgb(40, 255, 70),
        LedColor::Green2 => Color32::from_rgb(24, 165, 45),
        LedColor::Yellow1 => Color32::from_rgb(255, 235, 35),
        LedColor::Yellow2 | LedColor::Default => Color32::from_rgb(255, 174, 30),
        LedColor::Yellow3 => Color32::from_rgb(255, 110, 22),
        LedColor::Yellow4 => Color32::from_rgb(175, 255, 40),
        LedColor::Gray => Color32::from_rgb(155, 155, 155),
        LedColor::MultiColor => match row % 6 {
            0 | 1 => Color32::from_rgb(255, 40, 30),
            2 | 3 => Color32::from_rgb(255, 220, 30),
            _ => Color32::from_rgb(40, 255, 70),
        },
    }
}
