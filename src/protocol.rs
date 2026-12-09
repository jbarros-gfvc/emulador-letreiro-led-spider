//! Enquadramento e protocolo completo Spider (BCC e CRC16).

use crate::font::{CustomGraphic, PanelFont};

pub const SOH: u8 = 0x01;
pub const STX: u8 = 0x02;
pub const ETX: u8 = 0x03;
pub const ACK: u8 = 0x06;
pub const NAK: u8 = 0x15;

pub const CMD_FULL_MESSAGE: u8 = 0x52;
pub const CMD_UPLOAD_GRAPHIC: u8 = 0x67;
pub const CMD_QUICK_MESSAGE: u8 = 0x82;
pub const CMD_OUT_QUICK_MESSAGE: u8 = 0x83;
pub const CMD_CLEAR_SLOTS: u8 = 0x84;
pub const CMD_SET_CLOCK: u8 = 0x88;
pub const CMD_INSTANT_QUICK_MESSAGE_RESTART: u8 = 0x92;
pub const CMD_INSTANT_QUICK_MESSAGE: u8 = 0xA2;

pub const CRC_ESCAPE: u8 = 0xAA;

pub const MAX_BCC_DATA_LENGTH: usize = 240;
pub const MAX_CRC_DATA_LENGTH: usize = 1024;

// Classes do protocolo Spider CRC16
#[allow(dead_code)]
pub const CLASS_COM: u8 = 0x50; // PC / Editor de Mensagens
#[allow(dead_code)]
pub const CLASS_MSG: u8 = 0xAA; // Painel de mensagens

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameKind {
    Bcc,
    Crc16 {
        source_class: u8,
        source_group: u8,
        source_id: u8,
        dest_class: u8,
        dest_group: u8,
        dest_id: u8,
        curr_frame: u8,
        tot_frames: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub destination: u8,
    pub command: u8,
    pub data: Vec<u8>,
    pub kind: FrameKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    InvalidStart,
    #[allow(dead_code)]
    DataTooLong,
    #[allow(dead_code)]
    InvalidEnd,
    InvalidChecksum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedColor {
    Default,
    Red1,
    Red2,
    Green1,
    Green2,
    Yellow1,
    Yellow2,
    Yellow3,
    Yellow4,
    MultiColor,
    Gray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinePosition {
    Top,
    Bottom,
    Center,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollMode {
    Fixed,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollSpeed {
    Speed1,
    Speed2,
    Speed3,
    Speed4,
}

impl ScrollSpeed {
    /// Velocidade de rolagem em colunas de LED por segundo.
    pub const fn cols_per_sec(self) -> f32 {
        match self {
            Self::Speed1 => 28.0,
            Self::Speed2 => 20.0,
            Self::Speed3 => 13.0,
            Self::Speed4 => 7.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    Char(char),
    Clock,
    Date,
    Temperature,
    Graphic(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenEffect {
    None,
    RollUp,
    RollDown,
    OpenScreen,
    CloseScreen,
    OpenWindow,
    CloseWindow,
    Explode,
    Join,
    EntryUp,
    EntryDown,
    EntryDots,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledItem {
    pub kind: ContentKind,
    pub font: PanelFont,
    pub color: LedColor,
    pub position: LinePosition,
    pub scroll: ScrollMode,
    pub speed: ScrollSpeed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayPage {
    pub items: Vec<StyledItem>,
    pub pause_secs: f32,
    pub blink_times: u8,
    pub blink_inverted: bool,
    pub entry_effect: ScreenEffect,
    pub exit_effect: ScreenEffect,
}

impl Default for DisplayPage {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            pause_secs: 0.0,
            blink_times: 0,
            blink_inverted: false,
            entry_effect: ScreenEffect::None,
            exit_effect: ScreenEffect::None,
        }
    }
}

impl DisplayPage {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayMessage {
    pub pages: Vec<DisplayPage>,
    pub plain_text: String,
    pub repetitions: u8,
    pub relay_command: Option<bool>,
}

impl DisplayMessage {
    pub fn is_empty(&self) -> bool {
        self.pages.iter().all(DisplayPage::is_empty)
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.plain_text.clear();
        self.repetitions = 0x30;
        self.relay_command = None;
    }

    pub fn primary_font_label(&self) -> &'static str {
        self.pages
            .iter()
            .flat_map(|p| p.items.iter())
            .next()
            .map(|item| item.font.label())
            .unwrap_or("5x7")
    }
}

/// Parser incremental: aceita fragmentação de quadros e múltiplos quadros por leitura.
/// Suporta tanto o enquadramento legado BCC quanto o padrão de fábrica CRC16.
#[derive(Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
}

impl FrameDecoder {
    pub fn push(&mut self, incoming: &[u8]) -> Vec<Result<Frame, DecodeError>> {
        self.buffer.extend_from_slice(incoming);
        let mut results = Vec::new();

        loop {
            let Some(start) = self.buffer.iter().position(|byte| *byte == SOH) else {
                self.buffer.clear();
                break;
            };
            if start > 0 {
                self.buffer.drain(..start);
            }
            if self.buffer.len() < 2 {
                break;
            }
            if self.buffer[1] != STX {
                self.buffer.drain(..1);
                results.push(Err(DecodeError::InvalidStart));
                continue;
            }

            if self.buffer.len() < 5 {
                break;
            }

            // 1. Tenta decodificar como quadro CRC16 completo
            if self.buffer.len() >= 13 {
                let n_data = ((self.buffer[11] as usize) << 8) | (self.buffer[12] as usize);
                if n_data <= MAX_CRC_DATA_LENGTH {
                    let crc_frame_len = 16 + n_data;
                    if self.buffer.len() >= crc_frame_len
                        && self.buffer[13 + n_data] == ETX
                        && crc16(&self.buffer[..crc_frame_len]) == 0
                    {
                        let packet: Vec<u8> = self.buffer.drain(..crc_frame_len).collect();
                        results.push(Ok(Frame {
                            destination: packet[7],
                            command: packet[8],
                            data: packet[13..13 + n_data].to_vec(),
                            kind: FrameKind::Crc16 {
                                source_class: packet[2],
                                source_group: packet[3],
                                source_id: packet[4],
                                dest_class: packet[5],
                                dest_group: packet[6],
                                dest_id: packet[7],
                                curr_frame: packet[9],
                                tot_frames: packet[10],
                            },
                        }));
                        continue;
                    }
                }
            }

            // 2. Tenta decodificar como quadro legado BCC completo
            let bcc_data_len = self.buffer[4] as usize;
            if bcc_data_len <= MAX_BCC_DATA_LENGTH {
                let bcc_frame_len = 7 + bcc_data_len;
                if self.buffer.len() >= bcc_frame_len
                    && self.buffer[5 + bcc_data_len] == ETX
                    && bcc(&self.buffer[1..=5 + bcc_data_len]) == self.buffer[6 + bcc_data_len]
                {
                    let packet: Vec<u8> = self.buffer.drain(..bcc_frame_len).collect();
                    results.push(Ok(Frame {
                        destination: packet[2],
                        command: packet[3],
                        data: packet[5..5 + bcc_data_len].to_vec(),
                        kind: FrameKind::Bcc,
                    }));
                    continue;
                }
            }

            // 3. Verifica se pode ser quadro incompleto aguardando mais bytes
            let bcc_incomplete =
                bcc_data_len <= MAX_BCC_DATA_LENGTH && self.buffer.len() < 7 + bcc_data_len;
            let crc_incomplete = if self.buffer.len() < 13 {
                self.buffer[2] >= CLASS_COM
            } else {
                let n_data = ((self.buffer[11] as usize) << 8) | (self.buffer[12] as usize);
                n_data <= MAX_CRC_DATA_LENGTH && self.buffer.len() < 16 + n_data
            };

            if bcc_incomplete || crc_incomplete {
                break;
            }

            self.buffer.drain(..1);
            results.push(Err(DecodeError::InvalidChecksum));
        }

        results
    }
}

/// BCC documentado: XOR com cada byte e deslocamento à esquerda de 1 bit.
pub fn bcc(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |value, byte| (value ^ byte).wrapping_shl(1))
}

/// CRC-16-CCITT: Polinômio 0x1021, valor inicial 0xFFFF, sem XOR final.
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &byte in bytes {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Cria mensagem de resposta ACK/NAK.
pub fn build_response(kind: &FrameKind, command: u8, accepted: bool) -> Vec<u8> {
    match kind {
        FrameKind::Bcc => vec![if accepted { ACK } else { NAK }],
        FrameKind::Crc16 {
            source_class,
            source_group,
            source_id,
            dest_class,
            dest_group,
            dest_id,
            ..
        } => {
            let ack_byte = if accepted { ACK } else { NAK };
            let mut frame = Vec::with_capacity(17);
            frame.push(SOH);
            frame.push(STX);
            frame.push(*dest_class);
            frame.push(*dest_group);
            frame.push(*dest_id);
            frame.push(*source_class);
            frame.push(*source_group);
            frame.push(*source_id);
            frame.push(command);
            frame.push(1);
            frame.push(1);
            frame.push(0x00);
            frame.push(0x01);
            frame.push(ack_byte);
            frame.push(ETX);
            let crc = crc16(&frame);
            frame.push((crc >> 8) as u8);
            frame.push((crc & 0xFF) as u8);
            frame
        }
    }
}

/// Parse do comando `CMD 0x67` (Inserir Gráfico 16x16 na Memória, PDF pág. 4).
/// Formato: `[slot (0x31..=0x3A), R1..R32, G1..G32]` (65 bytes).
pub fn parse_upload_graphic(data: &[u8]) -> Option<(u8, CustomGraphic)> {
    if data.len() < 65 {
        return None;
    }
    let slot = data[0];
    if !(0x31..=0x3A).contains(&slot) {
        return None;
    }
    let mut red = [0u8; 32];
    let mut green = [0u8; 32];
    red.copy_from_slice(&data[1..33]);
    green.copy_from_slice(&data[33..65]);
    Some((slot, CustomGraphic { red, green }))
}

/// Tabela de caracteres acentuados do protocolo Spider (Protocolo Spider CRC16 v1.04, pág. 7).
fn decode_spider_accent(byte: u8) -> Option<char> {
    match byte {
        0x80 => Some('Ç'),
        0x81 => Some('ç'),
        0x82 => Some('À'),
        0x83 => Some('Á'),
        0x84 => Some('Â'),
        0x85 => Some('Ã'),
        0x86 => Some('É'),
        0x87 => Some('Ê'),
        0x88 => Some('Í'),
        0x89 => Some('Ó'),
        0x8A => Some('Ô'),
        0x8B => Some('Õ'),
        0x8C => Some('Ú'),
        0x8D => Some('à'),
        0x8E => Some('á'),
        0x8F => Some('â'),
        0x90 => Some('ã'),
        0x91 => Some('é'),
        0x92 => Some('ê'),
        0x93 => Some('í'),
        0x94 => Some('ó'),
        0x95 => Some('ô'),
        0x96 => Some('õ'),
        0x97 => Some('ú'),
        0x98 => Some('Ñ'),
        0x99 => Some('ñ'),
        _ => None,
    }
}

/// Decodifica mensagem estruturada com páginas, funções (Pausa, Relógio, Data, Temp, Gráficos) e efeitos.
pub fn decode_message(frame: &Frame) -> Option<DisplayMessage> {
    match frame.kind {
        FrameKind::Crc16 { .. } => {
            let payload = if frame.command == CMD_FULL_MESSAGE {
                if frame.data.len() < 9 {
                    return None;
                }
                let msg_size = ((frame.data[2] as usize) << 8) | (frame.data[3] as usize);
                let end = (9 + msg_size).min(frame.data.len());
                &frame.data[9..end]
            } else {
                frame.data.as_slice()
            };
            Some(decode_crc16_payload(payload))
        }
        FrameKind::Bcc => decode_bcc_payload(&frame.data),
    }
}

struct PageBuilder {
    pages: Vec<DisplayPage>,
    current: DisplayPage,
    split_on_next_content: bool,
}

impl PageBuilder {
    fn new() -> Self {
        Self {
            pages: Vec::new(),
            current: DisplayPage::default(),
            split_on_next_content: false,
        }
    }

    fn push_item(&mut self, item: StyledItem) {
        if self.split_on_next_content && !self.current.is_empty() {
            self.pages.push(std::mem::take(&mut self.current));
            self.split_on_next_content = false;
        }
        self.current.items.push(item);
    }

    fn flush_page(&mut self) {
        if !self.current.is_empty() {
            self.pages.push(std::mem::take(&mut self.current));
        }
        self.split_on_next_content = false;
    }

    fn add_pause(&mut self, secs: f32) {
        self.current.pause_secs += secs;
        if !self.current.is_empty() {
            self.split_on_next_content = true;
        }
    }

    fn set_blink(&mut self, times: u8, inverted: bool) {
        self.current.blink_times = self.current.blink_times.max(times.max(1));
        if inverted {
            self.current.blink_inverted = true;
        }
    }

    fn set_exit_effect(&mut self, effect: ScreenEffect) {
        self.current.exit_effect = effect;
        if !self.current.is_empty() {
            self.split_on_next_content = true;
        }
    }

    fn set_entry_effect(&mut self, effect: ScreenEffect) {
        if !self.current.is_empty() {
            self.flush_page();
        }
        self.current.entry_effect = effect;
    }

    fn finish(mut self, repetitions: u8, relay_command: Option<bool>) -> DisplayMessage {
        if !self.current.is_empty() {
            self.pages.push(self.current);
        }
        let plain_text = build_plain_text(&self.pages);
        DisplayMessage {
            pages: self.pages,
            plain_text,
            repetitions,
            relay_command,
        }
    }
}

fn decode_crc16_payload(payload: &[u8]) -> DisplayMessage {
    let mut repetitions: u8 = 0x30;
    let mut builder = PageBuilder::new();

    let mut font = PanelFont::Font5x7;
    let mut color = LedColor::Default;
    let mut position = LinePosition::Center;
    let mut scroll = ScrollMode::Fixed;
    let mut speed = ScrollSpeed::Speed3;

    let mut i = 0;
    while i < payload.len() {
        let byte = payload[i];
        if byte == CRC_ESCAPE {
            if i + 1 >= payload.len() {
                break;
            }
            let func = payload[i + 1];
            match func {
                // Posicionamento fixo
                0x01 => {
                    position = LinePosition::Top;
                    scroll = ScrollMode::Fixed;
                    i += 2;
                }
                0x02 => {
                    position = LinePosition::Bottom;
                    scroll = ScrollMode::Fixed;
                    i += 2;
                }
                0x03 => {
                    position = LinePosition::Center;
                    scroll = ScrollMode::Fixed;
                    i += 2;
                }
                0x04 => {
                    position = LinePosition::Full;
                    scroll = ScrollMode::Fixed;
                    i += 2;
                }
                // Fontes adicionais SpiderLibrary sem conflito com 0x01..0x04
                0x05 => {
                    font = PanelFont::Font11x14;
                    i += 2;
                }
                0x06 => {
                    font = PanelFont::Font8x15;
                    i += 2;
                }
                0x09 => {
                    font = PanelFont::Font10x16Bold;
                    i += 2;
                }
                // ClrTela -> separa tela/página
                0x0B => {
                    builder.flush_page();
                    i += 2;
                }
                // Pausa (0xAA 0x0F <seg>)
                0x0F => {
                    let secs = if i + 2 < payload.len() {
                        payload[i + 2].max(1) as f32
                    } else {
                        2.0
                    };
                    builder.add_pause(secs);
                    i = (i + 3).min(payload.len());
                }
                // Tamanhos de caracter oficiais CRC16
                0x10 => {
                    font = PanelFont::Font4x7;
                    i += 2;
                }
                0x11 => {
                    font = PanelFont::Font5x7;
                    i += 2;
                }
                0x12 => {
                    font = PanelFont::Font6x7;
                    i += 2;
                }
                0x13 => {
                    font = PanelFont::Font5x16;
                    i += 2;
                }
                0x14 => {
                    font = PanelFont::Font8x16;
                    i += 2;
                }
                0x15 => {
                    font = PanelFont::Font10x16;
                    i += 2;
                }
                0x16 => {
                    font = PanelFont::Font12x16;
                    i += 2;
                }
                0x17 => {
                    font = PanelFont::Font14x16;
                    i += 2;
                }
                // Caracter gráfico 16x16 (0xAA 0x18 <pos>)
                0x18 => {
                    if i + 2 < payload.len() {
                        builder.push_item(StyledItem {
                            kind: ContentKind::Graphic(payload[i + 2]),
                            font,
                            color,
                            position,
                            scroll,
                            speed,
                        });
                    }
                    i = (i + 3).min(payload.len());
                }
                // Relógio (0xAA 0x1D)
                0x1D => {
                    builder.push_item(StyledItem {
                        kind: ContentKind::Clock,
                        font,
                        color,
                        position,
                        scroll,
                        speed,
                    });
                    i += 2;
                }
                // Data (0xAA 0x1E)
                0x1E => {
                    builder.push_item(StyledItem {
                        kind: ContentKind::Date,
                        font,
                        color,
                        position,
                        scroll,
                        speed,
                    });
                    i += 2;
                }
                // Temperatura (0xAA 0x1F)
                0x1F => {
                    builder.push_item(StyledItem {
                        kind: ContentKind::Temperature,
                        font,
                        color,
                        position,
                        scroll,
                        speed,
                    });
                    i += 2;
                }
                // Pisca (0xAA 0x22 <n>) e Pisca Invertido (0xAA 0x26 <n>)
                0x22 | 0x26 => {
                    let times = if i + 2 < payload.len() { payload[i + 2] } else { 2 };
                    builder.set_blink(times, func == 0x26);
                    i = (i + 3).min(payload.len());
                }
                // Tipos de rolagem
                0x23 | 0x27 => {
                    position = LinePosition::Top;
                    scroll = ScrollMode::Scroll;
                    i += 2;
                }
                0x24 | 0x28 => {
                    position = LinePosition::Bottom;
                    scroll = ScrollMode::Scroll;
                    i += 2;
                }
                0x25 => {
                    position = LinePosition::Center;
                    scroll = ScrollMode::Scroll;
                    i += 2;
                }
                // Efeitos de Saída (PDF pág. 3)
                0x31..=0x33 => {
                    builder.set_exit_effect(ScreenEffect::RollUp);
                    i += 2;
                }
                0x34..=0x36 => {
                    builder.set_exit_effect(ScreenEffect::RollDown);
                    i += 2;
                }
                0x3A => {
                    builder.set_exit_effect(ScreenEffect::OpenScreen);
                    i += 2;
                }
                0x3B => {
                    builder.set_exit_effect(ScreenEffect::CloseScreen);
                    i += 2;
                }
                0x3C => {
                    builder.set_exit_effect(ScreenEffect::OpenWindow);
                    i += 2;
                }
                0x3D => {
                    builder.set_exit_effect(ScreenEffect::CloseWindow);
                    i += 2;
                }
                0x3E => {
                    builder.set_exit_effect(ScreenEffect::Explode);
                    i += 2;
                }
                0x3F => {
                    builder.set_exit_effect(ScreenEffect::Join);
                    i += 2;
                }
                // Time to live (Quick Message): 0xAA 0x39 <ciclos>
                0x39 => {
                    if i + 2 < payload.len() {
                        let ttl = payload[i + 2];
                        if ttl > 0 {
                            repetitions = 0x30u8.saturating_add(ttl);
                        }
                    }
                    i = (i + 3).min(payload.len());
                }
                // Velocidade de rolagem (0xAA 0x40 <vel>)
                0x40 => {
                    if i + 2 < payload.len() {
                        speed = match payload[i + 2] {
                            0x0A | 0x10 => ScrollSpeed::Speed1,
                            0x08 => ScrollSpeed::Speed2,
                            0x06 => ScrollSpeed::Speed3,
                            _ => ScrollSpeed::Speed4,
                        };
                    }
                    i = (i + 3).min(payload.len());
                }
                // Efeitos de Entrada (PDF pág. 3)
                0x41 => {
                    builder.set_entry_effect(ScreenEffect::EntryUp);
                    i += 2;
                }
                0x42 => {
                    builder.set_entry_effect(ScreenEffect::EntryDown);
                    i += 2;
                }
                0x43 => {
                    builder.set_entry_effect(ScreenEffect::EntryDots);
                    i += 2;
                }
                // Cores
                0x70 => {
                    color = LedColor::Red1;
                    i += 2;
                }
                0x71 => {
                    color = LedColor::Red2;
                    i += 2;
                }
                0x72 => {
                    color = LedColor::Green1;
                    i += 2;
                }
                0x73 => {
                    color = LedColor::Green2;
                    i += 2;
                }
                0x74 => {
                    color = LedColor::Yellow1;
                    i += 2;
                }
                0x75 => {
                    color = LedColor::Yellow2;
                    i += 2;
                }
                0x76 => {
                    color = LedColor::Yellow3;
                    i += 2;
                }
                0x77 => {
                    color = LedColor::Yellow4;
                    i += 2;
                }
                0x78 => {
                    color = LedColor::MultiColor;
                    i += 2;
                }
                0x79 => {
                    color = LedColor::Gray;
                    i += 2;
                }
                _ => {
                    i += 2;
                }
            }
            continue;
        }

        let decoded_char = match byte {
            b'\r' => None,
            b'\n' => Some(' '),
            0x20..=0x7e => Some(byte as char),
            0x80..=0x99 => decode_spider_accent(byte),
            0xa0..=0xff => Some(char::from(byte)),
            _ => None,
        };

        if let Some(ch) = decoded_char {
            builder.push_item(StyledItem {
                kind: ContentKind::Char(ch),
                font,
                color,
                position,
                scroll,
                speed,
            });
        }
        i += 1;
    }

    builder.finish(repetitions, None)
}

fn decode_bcc_payload(data: &[u8]) -> Option<DisplayMessage> {
    if data.is_empty() {
        return None;
    }
    let (&first_byte, rest) = data.split_first()?;
    let (repetitions, text_slice) = if first_byte >= 0x30 {
        (first_byte, rest)
    } else if first_byte == 0 {
        (0x30, rest)
    } else {
        (0x30, data)
    };

    let mut builder = PageBuilder::new();
    let mut font = PanelFont::Font5x7;
    let mut color = LedColor::Default;
    let mut position = LinePosition::Center;
    let mut scroll = ScrollMode::Fixed;
    let mut speed = ScrollSpeed::Speed3;
    let mut relay_command: Option<bool> = None;

    for &byte in text_slice {
        match byte {
            // Fontes BCC
            0x00 => font = PanelFont::Font4x7,
            0x01 => font = PanelFont::Font6x7,
            0x02 => font = PanelFont::Font5x16,
            0x03 => font = PanelFont::Font8x16,
            0x04 => font = PanelFont::Font5x7,
            0x05 => font = PanelFont::Font10x7,
            0x06 => font = PanelFont::Font5x16,
            0x07 => font = PanelFont::Font10x16,
            0x08 => font = PanelFont::Font6x7,
            0x09 => font = PanelFont::Font12x7,
            0x0A => font = PanelFont::Font8x16,
            0x0B => font = PanelFont::Font14x16,
            // Relógio, Calendário, Pausa, Pisca, Efeitos, Temperatura, Relé (BCC)
            0x9A => builder.push_item(StyledItem {
                kind: ContentKind::Clock,
                font,
                color,
                position,
                scroll,
                speed,
            }),
            0x9B => builder.push_item(StyledItem {
                kind: ContentKind::Date,
                font,
                color,
                position,
                scroll,
                speed,
            }),
            0x9C => builder.add_pause(2.0),
            0x9D => builder.set_blink(3, false),
            0x9F => builder.set_exit_effect(ScreenEffect::RollUp),
            0xA0 => builder.set_exit_effect(ScreenEffect::RollDown),
            0xA2 => relay_command = Some(true),
            0xA5 => builder.set_exit_effect(ScreenEffect::OpenWindow),
            0xA6 => builder.set_exit_effect(ScreenEffect::CloseWindow),
            0xAD => builder.push_item(StyledItem {
                kind: ContentKind::Temperature,
                font,
                color,
                position,
                scroll,
                speed,
            }),
            0x9E | 0xA1 | 0xA3 | 0xA4 | 0xA7..=0xAC | 0xAE => {}
            // Cores BCC
            0xAF => color = LedColor::Green2,
            0xB0 => color = LedColor::Green1,
            0xB1 => color = LedColor::Yellow4,
            0xB2 => color = LedColor::Yellow1,
            0xB3 => color = LedColor::Yellow2,
            0xB4 => color = LedColor::Yellow3,
            0xB5 => color = LedColor::Red2,
            0xB6 => color = LedColor::Red1,
            0xB7..=0xC0 => color = LedColor::MultiColor,
            // Velocidade BCC
            0xC1 => speed = ScrollSpeed::Speed1,
            0xC2 => speed = ScrollSpeed::Speed2,
            0xC3 => speed = ScrollSpeed::Speed3,
            0xC4 => speed = ScrollSpeed::Speed4,
            // Cursor BCC
            0xC5 => {
                position = LinePosition::Top;
                scroll = ScrollMode::Fixed;
            }
            0xC6 => {
                position = LinePosition::Bottom;
                scroll = ScrollMode::Fixed;
            }
            0xC7 => {
                position = LinePosition::Center;
                scroll = ScrollMode::Fixed;
            }
            0xC8 => {
                position = LinePosition::Top;
                scroll = ScrollMode::Scroll;
            }
            0xC9 => {
                position = LinePosition::Bottom;
                scroll = ScrollMode::Scroll;
            }
            // Gráficos pré-gravados BCC (0xCA..0xD3)
            0xCA..=0xD3 => builder.push_item(StyledItem {
                kind: ContentKind::Graphic(byte),
                font,
                color,
                position,
                scroll,
                speed,
            }),
            b'\r' => {}
            0x20..=0x7e => builder.push_item(StyledItem {
                kind: ContentKind::Char(byte as char),
                font,
                color,
                position,
                scroll,
                speed,
            }),
            0x80..=0x99 => {
                // Em BCC, 0x83 sozinho (sem texto) também é usado como RELAY_OFF
                if byte == 0x83 && text_slice.len() == 1 {
                    relay_command = Some(false);
                } else if let Some(ch) = decode_spider_accent(byte) {
                    builder.push_item(StyledItem {
                        kind: ContentKind::Char(ch),
                        font,
                        color,
                        position,
                        scroll,
                        speed,
                    });
                }
            }
            0xd4..=0xff => builder.push_item(StyledItem {
                kind: ContentKind::Char(char::from(byte)),
                font,
                color,
                position,
                scroll,
                speed,
            }),
            _ => {}
        }
    }

    Some(builder.finish(repetitions, relay_command))
}

fn build_plain_text(pages: &[DisplayPage]) -> String {
    let mut parts = Vec::new();
    for page in pages {
        let mut s = String::new();
        let mut last_pos: Option<LinePosition> = None;
        for item in &page.items {
            if let Some(prev) = last_pos
                && prev != item.position
                && !s.ends_with(' ')
                && !s.is_empty()
            {
                s.push(' ');
            }
            match item.kind {
                ContentKind::Char(ch) => s.push(ch),
                ContentKind::Clock => s.push_str("[RELÓGIO]"),
                ContentKind::Date => s.push_str("[DATA]"),
                ContentKind::Temperature => s.push_str("[TEMP]"),
                ContentKind::Graphic(code) => s.push_str(&format!("[GRAF:{code:02X}]")),
            }
            last_pos = Some(item.position);
        }
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_owned());
        }
    }
    parts.join(" | ")
}

/// Formata slice de bytes em hexadecimal para logs de depuração.
pub fn format_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_crc_frame(cmd: u8, payload: &[u8]) -> Vec<u8> {
        let len = payload.len();
        let mut raw = vec![
            SOH,
            STX,
            CLASS_COM,
            0x01,
            0x01,
            CLASS_MSG,
            0x00,
            0x01,
            cmd,
            0x01,
            0x01,
            (len >> 8) as u8,
            (len & 0xFF) as u8,
        ];
        raw.extend_from_slice(payload);
        raw.push(ETX);
        let crc = crc16(&raw);
        raw.push((crc >> 8) as u8);
        raw.push((crc & 0xFF) as u8);
        raw
    }

    #[test]
    fn test_crc16_calculation() {
        let frame_no_crc = [
            0x01, 0x02, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x82, 0x01, 0x01, 0x00, 0x05, 0x48,
            0x45, 0x4C, 0x4C, 0x4F, 0x03,
        ];
        let crc = crc16(&frame_no_crc);
        assert_eq!(crc, 0x5336);
        let mut full_frame = frame_no_crc.to_vec();
        full_frame.push((crc >> 8) as u8);
        full_frame.push((crc & 0xFF) as u8);
        assert_eq!(crc16(&full_frame), 0x0000);
    }

    #[test]
    fn test_crc16_functions_pause_clock_date_temp_graphic_effects() {
        // Página 1: "ALERTA" + Pisca 2x + Pausa 3s + SobeTela (0x33)
        // Página 2: Relógio + " " + Data + " " + Temp + Gráfico Carro (0x24)
        let payload = [
            0xAA, 0x01, 0xAA, 0x70, 0xAA, 0x11, b'A', b'L', b'E', b'R', b'T', b'A', 0xAA, 0x22,
            0x02, 0xAA, 0x0F, 0x03, 0xAA, 0x33, 0xAA, 0x1D, b' ', 0xAA, 0x1E, b' ', 0xAA, 0x1F,
            0xAA, 0x18, 0x24,
        ];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();

        assert_eq!(msg.pages.len(), 2);
        assert_eq!(msg.pages[0].blink_times, 2);
        assert_eq!(msg.pages[0].pause_secs, 3.0);
        assert_eq!(msg.pages[0].exit_effect, ScreenEffect::RollUp);
        assert_eq!(msg.pages[1].items[0].kind, ContentKind::Clock);
        assert_eq!(msg.pages[1].items[2].kind, ContentKind::Date);
        assert_eq!(msg.pages[1].items[4].kind, ContentKind::Temperature);
        assert_eq!(msg.pages[1].items[5].kind, ContentKind::Graphic(0x24));
        assert_eq!(msg.plain_text, "ALERTA | [RELÓGIO] [DATA] [TEMP][GRAF:24]");
    }

    #[test]
    fn test_crc16_editor_payload_preserves_font_color_cursor_speed() {
        let payload = [
            0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x15, 0xAA, 0x40, 0x0A, b'T', b'E', b'S', b'T', b'E',
        ];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();

        assert_eq!(msg.plain_text, "TESTE");
        assert_eq!(msg.pages.len(), 1);
        assert_eq!(msg.pages[0].items[0].font, PanelFont::Font10x16);
        assert_eq!(msg.pages[0].items[0].color, LedColor::Red1);
        assert_eq!(msg.pages[0].items[0].position, LinePosition::Top);
        assert_eq!(msg.pages[0].items[0].scroll, ScrollMode::Scroll);
        assert_eq!(msg.pages[0].items[0].speed, ScrollSpeed::Speed1);
    }

    #[test]
    fn test_crc16_empty_editor_controls_produces_empty_message() {
        let payload = [0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x11, 0xAA, 0x40, 0x06];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();
        assert!(msg.is_empty());
    }

    #[test]
    fn test_crc16_upload_graphic_67h() {
        let mut data = vec![0x31]; // Slot 1
        data.extend_from_slice(&[0xFF; 32]); // Red
        data.extend_from_slice(&[0x00; 32]); // Green
        let (slot, graphic) = parse_upload_graphic(&data).unwrap();
        assert_eq!(slot, 0x31);
        assert_eq!(graphic.pixel(0, 0), crate::font::GraphicPixel::Red);
    }

    #[test]
    fn test_bcc_pause_clock_graphic_and_relay() {
        let mut decoder = FrameDecoder::default();
        // Duração 5s (0x35), Carro (0xD0), "OK", Pisca (0x9D), Pausa (0x9C), Relógio (0x9A)
        let payload = [0x35, 0xD0, b'O', b'K', 0x9D, 0x9C, 0x9A];
        let mut raw = vec![0x01, 0x02, 0x01, 0x82, payload.len() as u8];
        raw.extend_from_slice(&payload);
        raw.push(0x03);
        let checksum = bcc(&raw[1..]);
        raw.push(checksum);

        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();
        assert_eq!(msg.pages.len(), 2);
        assert_eq!(msg.pages[0].items[0].kind, ContentKind::Graphic(0xD0));
        assert_eq!(msg.pages[0].blink_times, 3);
        assert_eq!(msg.pages[0].pause_secs, 2.0);
        assert_eq!(msg.pages[1].items[0].kind, ContentKind::Clock);
    }
}
