use crate::clock::PanelClock;
use crate::font::{self, CustomGraphic, GraphicPixel, PanelFont};
use crate::protocol::{
    ContentKind, DisplayMessage, DisplayPage, LedColor, LinePosition, ScreenEffect, ScrollMode,
    ScrollSpeed,
};
use crate::transport::{
    self, DataBitsSetting, EmulatorConfig, ParitySetting, StopBitsSetting, TransportKind,
    WorkerEvent, WorkerHandle,
};
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "spider-emulator.json";
const EFFECT_DURATION_SECS: f32 = 0.55;
const BLINK_HALF_CYCLE_SECS: f32 = 0.28;

/// Framebuffer dinâmico da matriz LED (16 ou 32 linhas × 64, 96 ou 128 colunas).
#[derive(Clone)]
struct Framebuffer {
    rows: usize,
    cols: usize,
    pixels: Vec<Option<Color32>>,
}

impl Framebuffer {
    fn new(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            pixels: vec![None; rows * cols],
        }
    }

    #[inline]
    fn get(&self, row: usize, col: usize) -> Option<Color32> {
        self.pixels[row * self.cols + col]
    }

    #[inline]
    fn set(&mut self, row: usize, col: usize, val: Option<Color32>) {
        self.pixels[row * self.cols + col] = val;
    }

    fn clear_row(&mut self, row: usize) {
        let start = row * self.cols;
        self.pixels[start..start + self.cols].fill(None);
    }

    fn copy_row_from(&mut self, dst_row: usize, src: &Self, src_row: usize) {
        let dst_start = dst_row * self.cols;
        let src_start = src_row * src.cols;
        self.pixels[dst_start..dst_start + self.cols]
            .copy_from_slice(&src.pixels[src_start..src_start + src.cols]);
    }

    fn clear(&mut self) {
        self.pixels.fill(None);
    }
}

pub struct EmulatorApp {
    config: EmulatorConfig,
    tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
    worker: Option<WorkerHandle>,
    status: String,
    logs: VecDeque<String>,
    message: DisplayMessage,
    expires_at: Option<Instant>,
    started_at: Instant,
    clock: PanelClock,
    custom_graphics: HashMap<u8, CustomGraphic>,
    relay_active: bool,
    serial_ports: Vec<String>,
    config_feedback: String,
}

impl Default for EmulatorApp {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut config = fs::read_to_string(CONFIG_FILE)
            .ok()
            .and_then(|json| serde_json::from_str::<EmulatorConfig>(&json).ok())
            .unwrap_or_default();
        config.sanitize_layout();
        Self {
            config,
            tx,
            rx,
            worker: None,
            status: "Desconectado".to_owned(),
            logs: VecDeque::new(),
            message: DisplayMessage {
                pages: Vec::new(),
                plain_text: String::new(),
                repetitions: 0x30,
                relay_command: None,
            },
            expires_at: None,
            started_at: Instant::now(),
            clock: PanelClock::default(),
            custom_graphics: HashMap::new(),
            relay_active: false,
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
                    if let Some(relay) = msg.relay_command {
                        self.relay_active = relay;
                        self.push_log(if relay {
                            "Relé/Bip acionado.".to_owned()
                        } else {
                            "Relé/Bip desligado.".to_owned()
                        });
                    }
                    let repetitions = msg.repetitions;
                    if !msg.is_empty() || msg.relay_command.is_none() {
                        self.message = msg;
                        self.started_at = Instant::now();
                        self.expires_at = if repetitions <= 0x30 {
                            None
                        } else {
                            Some(Instant::now() + Duration::from_secs((repetitions - 0x30) as u64))
                        };
                    }
                }
                WorkerEvent::ClearQuickMessage => {
                    self.message.clear();
                    self.expires_at = None;
                }
                WorkerEvent::SetClock(dt) => {
                    self.clock.set(dt);
                }
                WorkerEvent::UploadGraphic { slot, graphic } => {
                    self.custom_graphics.insert(slot, graphic);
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
        while self.logs.len() > 100 {
            self.logs.pop_front();
        }
    }

    fn save_config(&mut self) {
        self.config.sanitize_layout();
        match serde_json::to_string_pretty(&self.config)
            .map_err(|error| error.to_string())
            .and_then(|json| fs::write(CONFIG_FILE, json).map_err(|error| error.to_string()))
        {
            Ok(()) => self.config_feedback = format!("Salvo em {CONFIG_FILE}."),
            Err(error) => self.config_feedback = format!("Erro ao salvar: {error}"),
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
            self.status = "Endereço inválido (1 a 32).".to_owned();
            return;
        }
        if self.config.transport == TransportKind::Tcp {
            if self.config.tcp_port == 0 {
                self.status = "Porta TCP inválida (1 a 65535).".to_owned();
                return;
            }
            if self.config.tcp_bind_ip.parse::<std::net::IpAddr>().is_err() {
                self.status = "Endereço IP inválido.".to_owned();
                return;
            }
        } else if self.config.baud_rate == 0 {
            self.status = "Baud rate deve ser > 0.".to_owned();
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

    fn draw_header(&self, ui: &mut egui::Ui) {
        let rows = self.config.matrix_rows();
        let cols = self.config.matrix_columns();
        let connected = self.worker.is_some();

        ui.horizontal(|ui| {
            ui.label(RichText::new("Emulador de Letreiro Spider").size(20.0).strong());
            ui.add_space(6.0);
            badge(ui, &format!("{rows}×{cols} LEDs"), Color32::from_rgb(55, 85, 130));
            badge(
                ui,
                if self.config.panel_lines == 2 { "2 Linhas" } else { "1 Linha" },
                Color32::from_rgb(70, 75, 85),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let status_color = if connected {
                    Color32::from_rgb(38, 150, 72)
                } else {
                    Color32::from_rgb(130, 55, 55)
                };
                badge(ui, self.status.as_str(), status_color);
                ui.add_space(6.0);
                let relay_color = if self.relay_active {
                    Color32::from_rgb(185, 120, 20)
                } else {
                    Color32::from_rgb(65, 68, 74)
                };
                badge(
                    ui,
                    if self.relay_active { "Relé: ATIVO" } else { "Relé: OFF" },
                    relay_color,
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "{}  {}",
                        self.clock.format_date(),
                        self.clock.format_time()
                    ))
                    .monospace()
                    .color(Color32::from_rgb(195, 200, 210)),
                );
            });
        });
    }

    fn draw_settings_cards(&mut self, ui: &mut egui::Ui) {
        let card_frame = |ui: &egui::Ui| {
            Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .stroke(Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
        };

        let avail = ui.available_width();
        let col_gap = 12.0;
        let card_width = ((avail - col_gap) / 2.0).max(320.0);

        ui.horizontal_top(|ui| {
            // Card 1: Leiaute & Hardware do Painel
            ui.allocate_ui_with_layout(
                Vec2::new(card_width, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    card_frame(ui).show(ui, |ui| {
                        ui.set_min_width(card_width - 24.0);
                        ui.label(RichText::new("Painel & Leiaute").strong().size(14.0));
                        ui.add_space(6.0);

                        egui::Grid::new("panel_hardware_grid")
                            .num_columns(2)
                            .spacing([14.0, 8.0])
                            .min_col_width(115.0)
                            .show(ui, |ui| {
                                ui.label("Linhas (16 LEDs/lin)");
                                ui.horizontal(|ui| {
                                    ui.selectable_value(
                                        &mut self.config.panel_lines,
                                        1,
                                        "1 linha (16 LEDs)",
                                    );
                                    ui.selectable_value(
                                        &mut self.config.panel_lines,
                                        2,
                                        "2 linhas (32 LEDs)",
                                    );
                                });
                                ui.end_row();

                                ui.label("Colunas (LEDs)");
                                ui.horizontal(|ui| {
                                    ui.selectable_value(&mut self.config.panel_columns, 64, "64");
                                    ui.selectable_value(&mut self.config.panel_columns, 96, "96");
                                    ui.selectable_value(&mut self.config.panel_columns, 128, "128");
                                });
                                ui.end_row();

                                ui.label("Endereço do painel");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.config.panel_address)
                                            .range(1..=32)
                                            .speed(0.2),
                                    );
                                    ui.label(RichText::new("(ID 1–32)").weak());
                                });
                                ui.end_row();

                                ui.label("Cor dos LEDs");
                                egui::ComboBox::from_id_salt("panel_color")
                                    .width(170.0)
                                    .selected_text(self.config.panel_color.as_str())
                                    .show_ui(ui, |ui| {
                                        for color in
                                            ["Tricolor (RGY)", "Âmbar", "Vermelho", "Verde", "RGB"]
                                        {
                                            ui.selectable_value(
                                                &mut self.config.panel_color,
                                                color.to_owned(),
                                                color,
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label("Sensor temperatura");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.config.simulated_temp_c)
                                            .range(-20..=80)
                                            .suffix(" °C"),
                                    );
                                    ui.label(RichText::new("(simulado)").weak());
                                });
                                ui.end_row();
                            });
                    });
                },
            );

            ui.add_space(col_gap);

            // Card 2: Comunicação (TCP / Serial) + Controles
            ui.allocate_ui_with_layout(
                Vec2::new(card_width, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    card_frame(ui).show(ui, |ui| {
                        ui.set_min_width(card_width - 24.0);
                        ui.label(RichText::new("Comunicação").strong().size(14.0));
                        ui.add_space(6.0);

                        egui::Grid::new("panel_comm_grid")
                            .num_columns(2)
                            .spacing([14.0, 8.0])
                            .min_col_width(110.0)
                            .show(ui, |ui| {
                                ui.label("Transporte");
                                ui.horizontal(|ui| {
                                    ui.selectable_value(
                                        &mut self.config.transport,
                                        TransportKind::Tcp,
                                        "TCP/IP",
                                    );
                                    ui.selectable_value(
                                        &mut self.config.transport,
                                        TransportKind::Serial,
                                        "Serial (RS-232/485)",
                                    );
                                });
                                ui.end_row();

                                match self.config.transport {
                                    TransportKind::Tcp => {
                                        ui.label("IP de escuta");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.config.tcp_bind_ip)
                                                .desired_width(170.0),
                                        );
                                        ui.end_row();

                                        ui.label("Porta TCP");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::DragValue::new(&mut self.config.tcp_port)
                                                    .range(1..=65535),
                                            );
                                            ui.label(RichText::new("(escuta local)").weak());
                                        });
                                        ui.end_row();
                                    }
                                    TransportKind::Serial => {
                                        ui.label("Porta serial");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.config.serial_port,
                                                )
                                                .desired_width(82.0),
                                            );
                                            if ui.button("Listar").clicked() {
                                                self.serial_ports = match serialport::available_ports()
                                                {
                                                    Ok(ports) => ports
                                                        .into_iter()
                                                        .map(|p| p.port_name)
                                                        .collect(),
                                                    Err(error) => {
                                                        self.config_feedback =
                                                            format!("Erro portas: {error}");
                                                        Vec::new()
                                                    }
                                                };
                                            }
                                            if !self.serial_ports.is_empty() {
                                                egui::ComboBox::from_id_salt("serial_ports")
                                                    .width(85.0)
                                                    .selected_text("Escolher")
                                                    .show_ui(ui, |ui| {
                                                        for port in &self.serial_ports {
                                                            ui.selectable_value(
                                                                &mut self.config.serial_port,
                                                                port.clone(),
                                                                port.as_str(),
                                                            );
                                                        }
                                                    });
                                            }
                                        });
                                        ui.end_row();

                                        ui.label("Baud rate");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::DragValue::new(&mut self.config.baud_rate)
                                                    .range(1..=1_000_000),
                                            );
                                            ui.label(RichText::new("(padrão: 4800)").weak());
                                        });
                                        ui.end_row();

                                        ui.label("Enquadramento");
                                        ui.horizontal(|ui| {
                                            egui::ComboBox::from_id_salt("data_bits")
                                                .width(42.0)
                                                .selected_text(match self.config.data_bits {
                                                    DataBitsSetting::Seven => "7",
                                                    DataBitsSetting::Eight => "8",
                                                })
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut self.config.data_bits,
                                                        DataBitsSetting::Seven,
                                                        "7",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.config.data_bits,
                                                        DataBitsSetting::Eight,
                                                        "8",
                                                    );
                                                });
                                            egui::ComboBox::from_id_salt("parity")
                                                .width(78.0)
                                                .selected_text(match self.config.parity {
                                                    ParitySetting::None => "Nenhuma",
                                                    ParitySetting::Even => "Par",
                                                    ParitySetting::Odd => "Ímpar",
                                                })
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut self.config.parity,
                                                        ParitySetting::None,
                                                        "Nenhuma",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.config.parity,
                                                        ParitySetting::Even,
                                                        "Par",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.config.parity,
                                                        ParitySetting::Odd,
                                                        "Ímpar",
                                                    );
                                                });
                                            egui::ComboBox::from_id_salt("stop_bits")
                                                .width(42.0)
                                                .selected_text(match self.config.stop_bits {
                                                    StopBitsSetting::One => "1",
                                                    StopBitsSetting::Two => "2",
                                                })
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut self.config.stop_bits,
                                                        StopBitsSetting::One,
                                                        "1",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.config.stop_bits,
                                                        StopBitsSetting::Two,
                                                        "2",
                                                    );
                                                });
                                        });
                                        ui.end_row();
                                    }
                                }
                            });

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            let running = self.worker.is_some();
                            let action_btn = egui::Button::new(
                                RichText::new(if running {
                                    "Parar emulador"
                                } else {
                                    "Iniciar emulador"
                                })
                                .strong()
                                .color(Color32::WHITE),
                            )
                            .fill(if running {
                                Color32::from_rgb(175, 55, 55)
                            } else {
                                Color32::from_rgb(38, 138, 72)
                            })
                            .min_size(Vec2::new(135.0, 28.0));

                            if ui.add(action_btn).clicked() {
                                self.toggle_connection();
                            }
                            if ui
                                .add(
                                    egui::Button::new("Salvar configuração")
                                        .min_size(Vec2::new(130.0, 28.0)),
                                )
                                .clicked()
                            {
                                self.save_config();
                            }
                            if !self.config_feedback.is_empty() {
                                ui.label(RichText::new(self.config_feedback.as_str()).small().weak());
                            }
                        });
                    });
                },
            );
        });
    }

    fn draw_log_card(&mut self, ui: &mut egui::Ui) {
        Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .stroke(Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Log de Comunicação").strong().size(14.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Limpar log").clicked() {
                            self.logs.clear();
                        }
                    });
                });
                ui.add_space(4.0);
                let log_height = ui.available_height().max(95.0);
                egui::ScrollArea::vertical()
                    .max_height(log_height)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if self.logs.is_empty() {
                            ui.label(RichText::new("Nenhum quadro recebido ainda.").weak().monospace());
                        }
                        for line in &self.logs {
                            ui.label(RichText::new(line.as_str()).monospace().size(11.5));
                        }
                    });
            });
    }
}

fn badge(ui: &mut egui::Ui, text: &str, fill: Color32) {
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(Color32::WHITE).small().strong());
        });
}

impl eframe::App for EmulatorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events();
        self.config.sanitize_layout();

        egui::CentralPanel::default()
            .frame(Frame::central_panel(&ctx.style()).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                self.draw_header(ui);
                ui.add_space(10.0);

                let matrix_rows = self.config.matrix_rows();
                let matrix_cols = self.config.matrix_columns();
                draw_sign(
                    ui,
                    &self.message,
                    &self.config.panel_color,
                    matrix_rows,
                    matrix_cols,
                    self.started_at,
                    &self.clock,
                    self.config.simulated_temp_c,
                    &self.custom_graphics,
                );

                ui.add_space(4.0);
                let repetitions = if self.message.repetitions <= 0x30 {
                    "permanente".to_owned()
                } else {
                    format!("~{} s", self.message.repetitions - 0x30)
                };
                ui.label(if self.message.is_empty() {
                    RichText::new("Sem mensagem ativa no letreiro.").weak()
                } else {
                    RichText::new(format!(
                        "Ativo ({repetitions} | fonte {} | {} pág.): {}",
                        self.message.primary_font_label(),
                        self.message.pages.len(),
                        self.message.plain_text
                    ))
                    .strong()
                });

                ui.add_space(10.0);
                self.draw_settings_cards(ui);
                ui.add_space(10.0);
                self.draw_log_card(ui);
            });

        if !self.message.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30));
        } else if self.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[derive(Clone)]
enum RenderGlyph {
    Char { ch: char, font: PanelFont },
    Graphic { code: u8 },
}

#[derive(Clone)]
struct RenderCell {
    glyph: RenderGlyph,
    color: LedColor,
    position: LinePosition,
    scroll: ScrollMode,
    speed: ScrollSpeed,
}

impl RenderCell {
    fn dimensions(&self) -> (usize, usize) {
        match self.glyph {
            RenderGlyph::Char { font, .. } => font.dimensions(),
            RenderGlyph::Graphic { .. } => (16, 16),
        }
    }

    fn advance(&self) -> usize {
        match self.glyph {
            RenderGlyph::Char { font, .. } => font.advance(),
            RenderGlyph::Graphic { .. } => 17,
        }
    }

    fn is_full_height(&self) -> bool {
        match self.glyph {
            RenderGlyph::Char { font, .. } => font.is_full_height(),
            RenderGlyph::Graphic { .. } => true,
        }
    }
}

fn expand_page_cells(page: &DisplayPage, clock: &PanelClock, temp_c: i32) -> Vec<RenderCell> {
    let mut out = Vec::new();
    for item in &page.items {
        match item.kind {
            ContentKind::Char(ch) => out.push(RenderCell {
                glyph: RenderGlyph::Char { ch, font: item.font },
                color: item.color,
                position: item.position,
                scroll: item.scroll,
                speed: item.speed,
            }),
            ContentKind::Clock => {
                for ch in clock.format_time().chars() {
                    out.push(RenderCell {
                        glyph: RenderGlyph::Char { ch, font: item.font },
                        color: item.color,
                        position: item.position,
                        scroll: item.scroll,
                        speed: item.speed,
                    });
                }
            }
            ContentKind::Date => {
                for ch in clock.format_date().chars() {
                    out.push(RenderCell {
                        glyph: RenderGlyph::Char { ch, font: item.font },
                        color: item.color,
                        position: item.position,
                        scroll: item.scroll,
                        speed: item.speed,
                    });
                }
            }
            ContentKind::Temperature => {
                for ch in format!("{temp_c}°C").chars() {
                    out.push(RenderCell {
                        glyph: RenderGlyph::Char { ch, font: item.font },
                        color: item.color,
                        position: item.position,
                        scroll: item.scroll,
                        speed: item.speed,
                    });
                }
            }
            ContentKind::Graphic(code) => out.push(RenderCell {
                glyph: RenderGlyph::Graphic { code },
                color: item.color,
                position: item.position,
                scroll: item.scroll,
                speed: item.speed,
            }),
        }
    }
    out
}

struct PageTiming {
    entry_dur: f32,
    scroll_in_dur: f32,
    hold_dur: f32,
    scroll_out_dur: f32,
    exit_dur: f32,
}

impl PageTiming {
    fn total(&self) -> f32 {
        (self.entry_dur + self.scroll_in_dur + self.hold_dur + self.scroll_out_dur + self.exit_dur)
            .max(0.5)
    }
}

fn lane_width(cells: &[&RenderCell]) -> usize {
    cells
        .iter()
        .enumerate()
        .map(|(i, c)| if i + 1 == cells.len() { c.dimensions().0 } else { c.advance() })
        .sum()
}

fn compute_page_timing(
    page: &DisplayPage,
    cells: &[RenderCell],
    matrix_cols: usize,
    multi_page: bool,
) -> PageTiming {
    let top: Vec<&RenderCell> = cells.iter().filter(|c| c.position == LinePosition::Top).collect();
    let bot: Vec<&RenderCell> = cells.iter().filter(|c| c.position == LinePosition::Bottom).collect();
    let ctr: Vec<&RenderCell> = cells
        .iter()
        .filter(|c| matches!(c.position, LinePosition::Center | LinePosition::Full))
        .collect();

    let mut max_cols = 0usize;
    let mut wants_scroll = false;
    let mut speed = ScrollSpeed::Speed3.cols_per_sec();
    for lane in [&top, &bot, &ctr] {
        if lane.is_empty() {
            continue;
        }
        let w = lane_width(lane);
        max_cols = max_cols.max(w);
        if lane.iter().any(|c| c.scroll == ScrollMode::Scroll) || w > matrix_cols {
            wants_scroll = true;
            speed = lane[0].speed.cols_per_sec();
        }
    }

    let entry_dur = if page.entry_effect != ScreenEffect::None {
        EFFECT_DURATION_SECS
    } else {
        0.0
    };
    let exit_dur = if page.exit_effect != ScreenEffect::None {
        EFFECT_DURATION_SECS
    } else {
        0.0
    };
    let blink_dur = (page.blink_times as f32) * (BLINK_HALF_CYCLE_SECS * 2.0);
    let has_hold = page.pause_secs > 0.0 || page.blink_times > 0;

    if wants_scroll {
        if has_hold {
            let target_x = if max_cols <= matrix_cols {
                ((matrix_cols - max_cols) as f32) / 2.0
            } else {
                0.0
            };
            let scroll_in_dur = ((matrix_cols as f32) - target_x).max(0.0) / speed;
            let hold_dur = page.pause_secs.max(blink_dur);
            let scroll_out_dur = if exit_dur > 0.0 {
                0.0
            } else {
                (target_x + max_cols as f32).max(0.0) / speed
            };
            PageTiming {
                entry_dur,
                scroll_in_dur,
                hold_dur,
                scroll_out_dur,
                exit_dur,
            }
        } else {
            let full_scroll = (max_cols + matrix_cols) as f32 / speed;
            PageTiming {
                entry_dur,
                scroll_in_dur: full_scroll,
                hold_dur: 0.0,
                scroll_out_dur: 0.0,
                exit_dur,
            }
        }
    } else {
        let min_hold = if multi_page || exit_dur > 0.0 || entry_dur > 0.0 {
            3.0
        } else {
            2.0
        };
        let hold_dur = page.pause_secs.max(blink_dur).max(min_hold);
        PageTiming {
            entry_dur,
            scroll_in_dur: 0.0,
            hold_dur,
            scroll_out_dur: 0.0,
            exit_dur,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_sign(
    ui: &mut egui::Ui,
    message: &DisplayMessage,
    panel_color: &str,
    matrix_rows: usize,
    matrix_cols: usize,
    started_at: Instant,
    clock: &PanelClock,
    temp_c: i32,
    custom_graphics: &HashMap<u8, CustomGraphic>,
) {
    let available = ui.available_width().max(480.0);
    let desired_height = if matrix_rows > 16 { 265.0 } else { 195.0 };
    let desired = Vec2::new(available, desired_height);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 10.0, Color32::from_rgb(13, 15, 18));
    painter.rect_stroke(
        rect,
        10.0_f32,
        Stroke::new(2.0_f32, Color32::from_rgb(60, 66, 74)),
        egui::StrokeKind::Inside,
    );

    let pitch_x = (rect.width() - 28.0) / matrix_cols as f32;
    let pitch_y = (rect.height() - 26.0) / matrix_rows as f32;
    let pitch = pitch_x.min(pitch_y).max(2.0);
    let dot_radius = (pitch * 0.32).max(1.0);
    let origin = egui::pos2(
        rect.center().x - pitch * matrix_cols as f32 / 2.0,
        rect.center().y - pitch * matrix_rows as f32 / 2.0,
    );

    let mut framebuffer = Framebuffer::new(matrix_rows, matrix_cols);

    if !message.is_empty() {
        let multi_page = message.pages.len() > 1;
        let expanded: Vec<(Vec<RenderCell>, PageTiming)> = message
            .pages
            .iter()
            .map(|p| {
                let cells = expand_page_cells(p, clock, temp_c);
                let timing = compute_page_timing(p, &cells, matrix_cols, multi_page);
                (cells, timing)
            })
            .collect();

        let total_cycle: f32 = expanded.iter().map(|(_, t)| t.total()).sum::<f32>().max(0.5);
        let mut cursor_t = started_at.elapsed().as_secs_f32() % total_cycle;

        let mut active_idx = 0;
        for (idx, (_, t)) in expanded.iter().enumerate() {
            let dur = t.total();
            if cursor_t < dur || idx + 1 == expanded.len() {
                active_idx = idx;
                break;
            }
            cursor_t -= dur;
        }

        let page = &message.pages[active_idx];
        let (cells, timing) = &expanded[active_idx];
        render_page(page, cells, timing, cursor_t, panel_color, custom_graphics, &mut framebuffer);
    }

    // Linha divisória sutil entre as 2 faixas de 16 LEDs no modo 2 linhas
    if matrix_rows == 32 {
        let divider_y = origin.y + 16.0 * pitch;
        painter.line_segment(
            [
                egui::pos2(origin.x, divider_y),
                egui::pos2(origin.x + matrix_cols as f32 * pitch, divider_y),
            ],
            Stroke::new(0.7_f32, Color32::from_rgb(35, 40, 46)),
        );
    }

    let led_off = Color32::from_rgb(34, 30, 26);
    for row in 0..matrix_rows {
        let py = origin.y + (row as f32 + 0.5) * pitch;
        for column in 0..matrix_cols {
            let px = origin.x + (column as f32 + 0.5) * pitch;
            let point = egui::pos2(px, py);
            match framebuffer.get(row, column) {
                Some(color) => {
                    painter.circle_filled(point, dot_radius * 1.12, color);
                }
                None => {
                    painter.circle_filled(point, dot_radius, led_off);
                }
            }
        }
    }
}

fn render_page(
    page: &DisplayPage,
    cells: &[RenderCell],
    timing: &PageTiming,
    page_t: f32,
    panel_color: &str,
    custom_graphics: &HashMap<u8, CustomGraphic>,
    framebuffer: &mut Framebuffer,
) {
    let t_after_entry = (page_t - timing.entry_dur).max(0.0);
    let in_entry = timing.entry_dur > 0.0 && page_t < timing.entry_dur;
    let entry_progress = if in_entry {
        (page_t / timing.entry_dur).clamp(0.0, 1.0)
    } else {
        1.0
    };

    let hold_start = timing.entry_dur + timing.scroll_in_dur;
    let hold_end = hold_start + timing.hold_dur;
    let exit_start = hold_end + timing.scroll_out_dur;
    let in_hold = page_t >= hold_start && page_t < hold_end;
    let in_exit = timing.exit_dur > 0.0 && page_t >= exit_start;
    let exit_progress = if in_exit {
        ((page_t - exit_start) / timing.exit_dur).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let scroll_time = if in_entry {
        0.0
    } else if page_t < hold_start {
        t_after_entry
    } else if in_hold {
        timing.scroll_in_dur
    } else {
        timing.scroll_in_dur + (page_t - hold_end).min(timing.scroll_out_dur)
    };

    let top_lane: Vec<&RenderCell> = cells.iter().filter(|c| c.position == LinePosition::Top).collect();
    let bot_lane: Vec<&RenderCell> = cells.iter().filter(|c| c.position == LinePosition::Bottom).collect();
    let ctr_lane: Vec<&RenderCell> = cells
        .iter()
        .filter(|c| matches!(c.position, LinePosition::Center | LinePosition::Full))
        .collect();

    for lane in [&top_lane, &bot_lane, &ctr_lane] {
        if !lane.is_empty() {
            rasterize_lane(lane, panel_color, scroll_time, custom_graphics, framebuffer);
        }
    }

    if page.blink_times > 0 && in_hold {
        let hold_elapsed = page_t - hold_start;
        let half_cycles = (hold_elapsed / BLINK_HALF_CYCLE_SECS) as u32;
        let max_half_cycles = (page.blink_times as u32) * 2;
        if half_cycles < max_half_cycles && !half_cycles.is_multiple_of(2) {
            if page.blink_inverted {
                let fallback = resolve_led_color(panel_color, LedColor::Default, 0);
                for px in &mut framebuffer.pixels {
                    *px = if px.is_some() { None } else { Some(fallback) };
                }
            } else {
                framebuffer.clear();
            }
        }
    }

    if in_entry {
        apply_entry_effect(page.entry_effect, entry_progress, framebuffer);
    }
    if in_exit {
        apply_exit_effect(page.exit_effect, exit_progress, framebuffer);
    }
}

fn rasterize_lane(
    lane: &[&RenderCell],
    panel_color: &str,
    scroll_time: f32,
    custom_graphics: &HashMap<u8, CustomGraphic>,
    framebuffer: &mut Framebuffer,
) {
    let matrix_rows = framebuffer.rows;
    let matrix_cols = framebuffer.cols;
    let total_cols = lane_width(lane);
    let wants_scroll =
        lane.iter().any(|c| c.scroll == ScrollMode::Scroll) || total_cols > matrix_cols;
    let speed = lane[0].speed.cols_per_sec();

    let start_col: f32 = if wants_scroll {
        let cycle = (total_cols + matrix_cols) as f32;
        matrix_cols as f32 - (scroll_time * speed) % cycle
    } else if lane
        .first()
        .is_some_and(|c| matches!(c.glyph, RenderGlyph::Char { ch: ' ', .. }))
    {
        0.0
    } else {
        ((matrix_cols.saturating_sub(total_cols)) as f32) / 2.0
    };

    let two_lines_32 = matrix_rows >= 32;
    let mut cursor_x = start_col.floor() as isize;
    for cell in lane {
        let (w, h) = cell.dimensions();
        let advance = cell.advance() as isize;

        if cursor_x + w as isize > 0 && cursor_x < matrix_cols as isize {
            let y_offset = if two_lines_32 {
                // Painel 2 linhas (32 LEDs = 16 LEDs por linha)
                match cell.position {
                    LinePosition::Top => 16usize.saturating_sub(h) / 2,
                    LinePosition::Bottom => 16 + 16usize.saturating_sub(h) / 2,
                    LinePosition::Center | LinePosition::Full => {
                        matrix_rows.saturating_sub(h) / 2
                    }
                }
            } else if cell.is_full_height() {
                matrix_rows.saturating_sub(h) / 2
            } else {
                match cell.position {
                    LinePosition::Top => 0,
                    LinePosition::Bottom => matrix_rows.saturating_sub(h),
                    LinePosition::Center | LinePosition::Full => {
                        matrix_rows.saturating_sub(h) / 2
                    }
                }
            };

            for gy in 0..h {
                let row = y_offset + gy;
                if row >= matrix_rows {
                    continue;
                }
                for gx in 0..w {
                    let col = cursor_x + gx as isize;
                    if !(0..matrix_cols as isize).contains(&col) {
                        continue;
                    }
                    match cell.glyph {
                        RenderGlyph::Char { ch, font } => {
                            if font::glyph_pixel(ch, font, gx, gy) {
                                framebuffer.set(
                                    row,
                                    col as usize,
                                    Some(resolve_led_color(panel_color, cell.color, row)),
                                );
                            }
                        }
                        RenderGlyph::Graphic { code } => {
                            let gp = if let Some(custom) = custom_graphics.get(&code) {
                                custom.pixel(gx, gy)
                            } else {
                                font::fixed_graphic_pixel(code, gx, gy)
                            };
                            let led = match gp {
                                GraphicPixel::Off => None,
                                GraphicPixel::Red => {
                                    Some(resolve_led_color(panel_color, LedColor::Red1, row))
                                }
                                GraphicPixel::Green => {
                                    Some(resolve_led_color(panel_color, LedColor::Green1, row))
                                }
                                GraphicPixel::Yellow => {
                                    Some(resolve_led_color(panel_color, LedColor::Yellow1, row))
                                }
                                GraphicPixel::Foreground => {
                                    Some(resolve_led_color(panel_color, cell.color, row))
                                }
                            };
                            if let Some(c) = led {
                                framebuffer.set(row, col as usize, Some(c));
                            }
                        }
                    }
                }
            }
        }
        cursor_x += advance;
    }
}

fn apply_entry_effect(effect: ScreenEffect, progress: f32, fb: &mut Framebuffer) {
    let rows = fb.rows;
    let cols = fb.cols;
    match effect {
        ScreenEffect::EntryUp => {
            let visible_from = ((1.0 - progress) * rows as f32).round() as usize;
            for r in 0..visible_from.min(rows) {
                fb.clear_row(r);
            }
        }
        ScreenEffect::EntryDown => {
            let visible_rows = (progress * rows as f32).round() as usize;
            for r in visible_rows.min(rows)..rows {
                fb.clear_row(r);
            }
        }
        ScreenEffect::EntryDots => {
            let threshold = (progress * 100.0) as usize;
            for r in 0..rows {
                for c in 0..cols {
                    let hash = (r * 37 + c * 73 + r * c * 11) % 100;
                    if hash >= threshold {
                        fb.set(r, c, None);
                    }
                }
            }
        }
        _ => {}
    }
}

fn apply_exit_effect(effect: ScreenEffect, progress: f32, fb: &mut Framebuffer) {
    let snapshot = fb.clone();
    let rows = fb.rows;
    let cols = fb.cols;
    let half_rows = rows / 2;
    let half_cols = (cols / 2) as isize;

    match effect {
        ScreenEffect::RollUp => {
            let shift = (progress * rows as f32).round() as usize;
            for r in 0..rows {
                if r + shift < rows {
                    fb.copy_row_from(r, &snapshot, r + shift);
                } else {
                    fb.clear_row(r);
                }
            }
        }
        ScreenEffect::RollDown => {
            let shift = (progress * rows as f32).round() as usize;
            for r in 0..rows {
                if r >= shift {
                    fb.copy_row_from(r, &snapshot, r - shift);
                } else {
                    fb.clear_row(r);
                }
            }
        }
        ScreenEffect::OpenScreen => {
            let shift = (progress * half_rows as f32).round() as usize;
            for r in 0..rows {
                if r < half_rows {
                    if r + shift < half_rows {
                        fb.copy_row_from(r, &snapshot, r + shift);
                    } else {
                        fb.clear_row(r);
                    }
                } else if r >= half_rows + shift {
                    fb.copy_row_from(r, &snapshot, r - shift);
                } else {
                    fb.clear_row(r);
                }
            }
        }
        ScreenEffect::CloseScreen => {
            let shift = (progress * half_rows as f32).round() as usize;
            for r in 0..rows {
                if r < half_rows {
                    if r >= shift {
                        fb.copy_row_from(r, &snapshot, r - shift);
                    } else {
                        fb.clear_row(r);
                    }
                } else if r + shift < rows {
                    fb.copy_row_from(r, &snapshot, r + shift);
                } else {
                    fb.clear_row(r);
                }
            }
        }
        ScreenEffect::OpenWindow => {
            let half = (progress * half_cols as f32).round() as isize;
            for r in 0..rows {
                for c in 0..cols {
                    if (c as isize - half_cols).abs() < half {
                        fb.set(r, c, None);
                    }
                }
            }
        }
        ScreenEffect::CloseWindow => {
            let keep = ((1.0 - progress) * half_cols as f32).round() as isize;
            for r in 0..rows {
                for c in 0..cols {
                    if (c as isize - half_cols).abs() > keep {
                        fb.set(r, c, None);
                    }
                }
            }
        }
        ScreenEffect::Explode => {
            let rx = (progress * half_cols as f32).round() as isize;
            let ry = (progress * half_rows as f32).round() as isize;
            let mid_r = half_rows as isize;
            for r in 0..rows {
                for c in 0..cols {
                    if (c as isize - half_cols).abs() < rx && (r as isize - mid_r).abs() < ry {
                        fb.set(r, c, None);
                    }
                }
            }
        }
        ScreenEffect::Join => {
            let rx = ((1.0 - progress) * half_cols as f32).round() as isize;
            let ry = ((1.0 - progress) * half_rows as f32).round() as isize;
            let mid_r = half_rows as isize;
            for r in 0..rows {
                for c in 0..cols {
                    if (c as isize - half_cols).abs() > rx || (r as isize - mid_r).abs() > ry {
                        fb.set(r, c, None);
                    }
                }
            }
        }
        _ => {}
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
