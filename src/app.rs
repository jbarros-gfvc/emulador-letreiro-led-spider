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
use eframe::egui::{self, Color32, RichText, Sense, Stroke, Vec2};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "spider-emulator.json";
const MATRIX_COLUMNS: usize = 64;
const MATRIX_ROWS: usize = 16;
const EFFECT_DURATION_SECS: f32 = 0.55;
const BLINK_HALF_CYCLE_SECS: f32 = 0.28;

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
                    // Se o pacote só trouxe comando de relé sem conteúdo visual, mantém a tela atual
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
            ui.add_space(12.0);
            ui.label("Sensor Temp.");
            ui.add(egui::DragValue::new(&mut self.config.simulated_temp_c).range(-20..=80).suffix(" °C"));
            ui.add_space(12.0);
            ui.label(format!(
                "Relógio: {} {} | Relé: {}",
                self.clock.format_date(),
                self.clock.format_time(),
                if self.relay_active { "ATIVO" } else { "OFF" }
            ));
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
            ui.label("Dispositivo virtual 16×64: BCC/CRC16, fontes, cores, pausa, relógio, data, temperatura, gráficos e efeitos.");
            ui.add_space(8.0);
            draw_sign(
                ui,
                &self.message,
                &self.config.panel_color,
                self.started_at,
                &self.clock,
                self.config.simulated_temp_c,
                &self.custom_graphics,
            );
            let repetitions = if self.message.repetitions <= 0x30 {
                "permanente".to_owned()
            } else {
                format!("~{} s", self.message.repetitions - 0x30)
            };
            ui.label(if self.message.is_empty() {
                "Sem mensagem ativa".to_owned()
            } else {
                format!(
                    "Exibindo ({repetitions}, fonte {}, {} pág.): {}",
                    self.message.primary_font_label(),
                    self.message.pages.len(),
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
    wants_scroll: bool,
    total_cols: usize,
    speed: f32,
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

fn compute_page_timing(page: &DisplayPage, cells: &[RenderCell], multi_page: bool) -> PageTiming {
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
        if lane.iter().any(|c| c.scroll == ScrollMode::Scroll) || w > MATRIX_COLUMNS {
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
            // Entra rolando até encaixar na tela, congela durante Pausa/Pisca, depois sai
            let target_x = if max_cols <= MATRIX_COLUMNS {
                ((MATRIX_COLUMNS - max_cols) as f32) / 2.0
            } else {
                0.0
            };
            let scroll_in_dur = ((MATRIX_COLUMNS as f32) - target_x).max(0.0) / speed;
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
                wants_scroll: true,
                total_cols: max_cols,
                speed,
            }
        } else {
            let full_scroll = (max_cols + MATRIX_COLUMNS) as f32 / speed;
            PageTiming {
                entry_dur,
                scroll_in_dur: full_scroll,
                hold_dur: 0.0,
                scroll_out_dur: 0.0,
                exit_dur,
                wants_scroll: true,
                total_cols: max_cols,
                speed,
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
            wants_scroll: false,
            total_cols: max_cols,
            speed,
        }
    }
}

fn draw_sign(
    ui: &mut egui::Ui,
    message: &DisplayMessage,
    panel_color: &str,
    started_at: Instant,
    clock: &PanelClock,
    temp_c: i32,
    custom_graphics: &HashMap<u8, CustomGraphic>,
) {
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

    let mut framebuffer = [[Option::<Color32>::None; MATRIX_COLUMNS]; MATRIX_ROWS];

    if !message.is_empty() {
        let multi_page = message.pages.len() > 1;
        let expanded: Vec<(Vec<RenderCell>, PageTiming)> = message
            .pages
            .iter()
            .map(|p| {
                let cells = expand_page_cells(p, clock, temp_c);
                let timing = compute_page_timing(p, &cells, multi_page);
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

fn render_page(
    page: &DisplayPage,
    cells: &[RenderCell],
    timing: &PageTiming,
    page_t: f32,
    panel_color: &str,
    custom_graphics: &HashMap<u8, CustomGraphic>,
    framebuffer: &mut [[Option<Color32>; MATRIX_COLUMNS]; MATRIX_ROWS],
) {
    let t_after_entry = (page_t - timing.entry_dur).max(0.0);
    let in_entry = timing.entry_dur > 0.0 && page_t < timing.entry_dur;
    let entry_progress = if in_entry { (page_t / timing.entry_dur).clamp(0.0, 1.0) } else { 1.0 };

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

    // Tempo de rolagem efetivo (congela durante entrada, pausa e saída)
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

    // Pisca / Pisca Invertido durante a fase de pausa/hold
    if page.blink_times > 0 && in_hold {
        let hold_elapsed = page_t - hold_start;
        let half_cycles = (hold_elapsed / BLINK_HALF_CYCLE_SECS) as u32;
        let max_half_cycles = (page.blink_times as u32) * 2;
        if half_cycles < max_half_cycles && !half_cycles.is_multiple_of(2) {
            if page.blink_inverted {
                let fallback = resolve_led_color(panel_color, LedColor::Default, 0);
                for row in framebuffer.iter_mut() {
                    for px in row.iter_mut() {
                        *px = if px.is_some() { None } else { Some(fallback) };
                    }
                }
            } else {
                for row in framebuffer.iter_mut() {
                    row.fill(None);
                }
            }
        }
    }

    if in_entry {
        apply_entry_effect(page.entry_effect, entry_progress, framebuffer);
    }
    if in_exit {
        apply_exit_effect(page.exit_effect, exit_progress, framebuffer);
    }
    let _ = timing.total_cols + timing.wants_scroll as usize + timing.speed as usize;
}

fn rasterize_lane(
    lane: &[&RenderCell],
    panel_color: &str,
    scroll_time: f32,
    custom_graphics: &HashMap<u8, CustomGraphic>,
    framebuffer: &mut [[Option<Color32>; MATRIX_COLUMNS]; MATRIX_ROWS],
) {
    let total_cols = lane_width(lane);
    let wants_scroll =
        lane.iter().any(|c| c.scroll == ScrollMode::Scroll) || total_cols > MATRIX_COLUMNS;
    let speed = lane[0].speed.cols_per_sec();

    let start_col: f32 = if wants_scroll {
        let cycle = (total_cols + MATRIX_COLUMNS) as f32;
        MATRIX_COLUMNS as f32 - (scroll_time * speed) % cycle
    } else if lane
        .first()
        .is_some_and(|c| matches!(c.glyph, RenderGlyph::Char { ch: ' ', .. }))
    {
        0.0
    } else {
        ((MATRIX_COLUMNS.saturating_sub(total_cols)) as f32) / 2.0
    };

    let mut cursor_x = start_col.floor() as isize;
    for cell in lane {
        let (w, h) = cell.dimensions();
        let advance = cell.advance() as isize;

        if cursor_x + w as isize > 0 && cursor_x < MATRIX_COLUMNS as isize {
            let y_offset = if cell.is_full_height() {
                (MATRIX_ROWS.saturating_sub(h)) / 2
            } else {
                match cell.position {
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
                    match cell.glyph {
                        RenderGlyph::Char { ch, font } => {
                            if font::glyph_pixel(ch, font, gx, gy) {
                                framebuffer[row][col as usize] =
                                    Some(resolve_led_color(panel_color, cell.color, row));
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
                                framebuffer[row][col as usize] = Some(c);
                            }
                        }
                    }
                }
            }
        }
        cursor_x += advance;
    }
}

fn apply_entry_effect(
    effect: ScreenEffect,
    progress: f32,
    fb: &mut [[Option<Color32>; MATRIX_COLUMNS]; MATRIX_ROWS],
) {
    match effect {
        ScreenEffect::EntryUp => {
            let visible_from = ((1.0 - progress) * MATRIX_ROWS as f32).round() as usize;
            for row in fb.iter_mut().take(visible_from.min(MATRIX_ROWS)) {
                row.fill(None);
            }
        }
        ScreenEffect::EntryDown => {
            let visible_rows = (progress * MATRIX_ROWS as f32).round() as usize;
            for row in fb.iter_mut().skip(visible_rows.min(MATRIX_ROWS)) {
                row.fill(None);
            }
        }
        ScreenEffect::EntryDots => {
            let threshold = (progress * 100.0) as usize;
            for (r, row) in fb.iter_mut().enumerate() {
                for (c, px) in row.iter_mut().enumerate() {
                    let hash = (r * 37 + c * 73 + r * c * 11) % 100;
                    if hash >= threshold {
                        *px = None;
                    }
                }
            }
        }
        _ => {}
    }
}

fn apply_exit_effect(
    effect: ScreenEffect,
    progress: f32,
    fb: &mut [[Option<Color32>; MATRIX_COLUMNS]; MATRIX_ROWS],
) {
    let snapshot = *fb;
    match effect {
        ScreenEffect::RollUp => {
            let shift = (progress * MATRIX_ROWS as f32).round() as usize;
            for (r, row) in fb.iter_mut().enumerate() {
                if r + shift < MATRIX_ROWS {
                    *row = snapshot[r + shift];
                } else {
                    row.fill(None);
                }
            }
        }
        ScreenEffect::RollDown => {
            let shift = (progress * MATRIX_ROWS as f32).round() as usize;
            for (r, row) in fb.iter_mut().enumerate() {
                if r >= shift {
                    *row = snapshot[r - shift];
                } else {
                    row.fill(None);
                }
            }
        }
        ScreenEffect::OpenScreen => {
            let shift = (progress * 8.0).round() as usize;
            for (r, row) in fb.iter_mut().enumerate() {
                if r < 8 {
                    if r + shift < 8 {
                        *row = snapshot[r + shift];
                    } else {
                        row.fill(None);
                    }
                } else if r >= 8 + shift {
                    *row = snapshot[r - shift];
                } else {
                    row.fill(None);
                }
            }
        }
        ScreenEffect::CloseScreen => {
            let shift = (progress * 8.0).round() as usize;
            for (r, row) in fb.iter_mut().enumerate() {
                if r < 8 {
                    if r >= shift {
                        *row = snapshot[r - shift];
                    } else {
                        row.fill(None);
                    }
                } else if r + shift < MATRIX_ROWS {
                    *row = snapshot[r + shift];
                } else {
                    row.fill(None);
                }
            }
        }
        ScreenEffect::OpenWindow => {
            let half = (progress * (MATRIX_COLUMNS as f32 / 2.0)).round() as isize;
            let mid = (MATRIX_COLUMNS / 2) as isize;
            for row in fb.iter_mut() {
                for (c, px) in row.iter_mut().enumerate() {
                    if (c as isize - mid).abs() < half {
                        *px = None;
                    }
                }
            }
        }
        ScreenEffect::CloseWindow => {
            let keep = ((1.0 - progress) * (MATRIX_COLUMNS as f32 / 2.0)).round() as isize;
            let mid = (MATRIX_COLUMNS / 2) as isize;
            for row in fb.iter_mut() {
                for (c, px) in row.iter_mut().enumerate() {
                    if (c as isize - mid).abs() > keep {
                        *px = None;
                    }
                }
            }
        }
        ScreenEffect::Explode => {
            let rx = (progress * 32.0).round() as isize;
            let ry = (progress * 8.0).round() as isize;
            for (r, row) in fb.iter_mut().enumerate() {
                for (c, px) in row.iter_mut().enumerate() {
                    if (c as isize - 32).abs() < rx && (r as isize - 8).abs() < ry {
                        *px = None;
                    }
                }
            }
        }
        ScreenEffect::Join => {
            let rx = ((1.0 - progress) * 32.0).round() as isize;
            let ry = ((1.0 - progress) * 8.0).round() as isize;
            for (r, row) in fb.iter_mut().enumerate() {
                for (c, px) in row.iter_mut().enumerate() {
                    if (c as isize - 32).abs() > rx || (r as isize - 8).abs() > ry {
                        *px = None;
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
