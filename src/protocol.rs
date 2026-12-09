//! Enquadramento e subconjunto do protocolo descrito no manual Spider (BCC e CRC16).

use crate::font::PanelFont;

pub const SOH: u8 = 0x01;
pub const STX: u8 = 0x02;
pub const ETX: u8 = 0x03;
pub const ACK: u8 = 0x06;
pub const NAK: u8 = 0x15;

pub const CMD_FULL_MESSAGE: u8 = 0x52;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledChar {
    pub ch: char,
    pub font: PanelFont,
    pub color: LedColor,
    pub position: LinePosition,
    pub scroll: ScrollMode,
    pub speed: ScrollSpeed,
    pub blink: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayMessage {
    pub chars: Vec<StyledChar>,
    pub plain_text: String,
    pub repetitions: u8,
}

impl DisplayMessage {
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.plain_text.clear();
        self.repetitions = 0x30;
    }

    /// Resumo da fonte principal ativa (para exibir na barra de status do emulador).
    pub fn primary_font_label(&self) -> &'static str {
        self.chars
            .first()
            .map(|c| c.font.label())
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

            // Precisamos de pelo menos 5 bytes para inspecionar tamanho BCC
            if self.buffer.len() < 5 {
                break;
            }

            // 1. Tenta decodificar como quadro CRC16 completo
            // Header 13 bytes: SOH STX sC sG sI dC dG dI cmd cur tot lenHi lenLo
            if self.buffer.len() >= 13 {
                let n_data = ((self.buffer[11] as usize) << 8) | (self.buffer[12] as usize);
                if n_data <= MAX_CRC_DATA_LENGTH {
                    let crc_frame_len = 16 + n_data; // 13 header + n_data + ETX(1) + CRC(2)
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

            // 2. Tenta decodificar como quadro legado BCC completo (SOH STX DEST CMD LEN DATA ETX BCC)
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

            // 3. Verifica se pode ser quadro incompleto (fragmentado) aguardando mais bytes
            let bcc_incomplete =
                bcc_data_len <= MAX_BCC_DATA_LENGTH && self.buffer.len() < 7 + bcc_data_len;
            let crc_incomplete = if self.buffer.len() < 13 {
                // Classes CRC16 começam em 0x50 (COM) ou 0xAA+ (painéis); BCC usa dest 1..32
                self.buffer[2] >= CLASS_COM
            } else {
                let n_data = ((self.buffer[11] as usize) << 8) | (self.buffer[12] as usize);
                n_data <= MAX_CRC_DATA_LENGTH && self.buffer.len() < 16 + n_data
            };

            if bcc_incomplete || crc_incomplete {
                break;
            }

            // Buffer com início inválido/corrompido: descarta SOH e reporta erro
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
/// Quando calculado sobre a mensagem completa incluindo os dois bytes de CRC ao final,
/// o resultado é sempre 0x0000.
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
/// - BCC: byte único 0x06 (ACK) ou 0x15 (NAK).
/// - CRC16: quadro completo de 17 bytes invertendo origem e destino, com 1 byte de dados.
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
            // Inverte: transmissor agora é o painel (dest_* do request)
            frame.push(*dest_class);
            frame.push(*dest_group);
            frame.push(*dest_id);
            // Receptor é o PC/Editor (source_* do request)
            frame.push(*source_class);
            frame.push(*source_group);
            frame.push(*source_id);
            frame.push(command);
            frame.push(1); // curr_frame
            frame.push(1); // tot_frames
            frame.push(0x00); // nData hi
            frame.push(0x01); // nData lo
            frame.push(ack_byte);
            frame.push(ETX);
            let crc = crc16(&frame);
            frame.push((crc >> 8) as u8);
            frame.push((crc & 0xFF) as u8);
            frame
        }
    }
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

/// Decodifica mensagem estruturada (texto + fontes, cores, cursor, velocidade e pisca).
pub fn decode_message(frame: &Frame) -> Option<DisplayMessage> {
    match frame.kind {
        FrameKind::Crc16 { .. } => {
            let payload = if frame.command == CMD_FULL_MESSAGE {
                // Header de Mensagem Completa (9 bytes): nMsg, nSlot, sizeHi, sizeLo, active, func, week, tOn, tOff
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

/// Decodifica payload CRC16 preservando fontes (`0x10..0x17`), cores (`0x70..0x79`),
/// posicionamento/rolagem (`0x01..0x04`, `0x23..0x28`), velocidade (`0x40`) e pisca (`0x22`/`0x26`).
fn decode_crc16_payload(payload: &[u8]) -> DisplayMessage {
    let mut repetitions: u8 = 0x30;
    let mut chars: Vec<StyledChar> = Vec::new();

    let mut font = PanelFont::Font5x7;
    let mut color = LedColor::Default;
    let mut position = LinePosition::Center;
    let mut scroll = ScrollMode::Fixed;
    let mut speed = ScrollSpeed::Speed3;
    let mut blink = false;

    let mut i = 0;
    while i < payload.len() {
        let byte = payload[i];
        if byte == CRC_ESCAPE {
            if i + 1 >= payload.len() {
                break;
            }
            let func = payload[i + 1];
            match func {
                // Posicionamento fixo (PDF pág. 2)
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
                // Fontes adicionais da SpiderLibrary sem conflito com 0x01..0x04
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
                // ClrTela
                0x0B => {
                    chars.clear();
                    i += 2;
                }
                // Pausa (0xAA 0x0F <seg>)
                0x0F => {
                    i = (i + 3).min(payload.len());
                }
                // Tamanhos de caracter oficiais CRC16 (PDF pág. 2)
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
                // Caracter gráfico (0xAA 0x18 <pos>)
                0x18 => {
                    i = (i + 3).min(payload.len());
                }
                // Pisca / Pisca Invertido (0xAA 0x22 <n> / 0xAA 0x26 <n>)
                0x22 | 0x26 => {
                    blink = true;
                    for c in &mut chars {
                        if c.position == position {
                            c.blink = true;
                        }
                    }
                    i = (i + 3).min(payload.len());
                }
                // Tipos de rolagem (PDF pág. 3)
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
                // Cores (PDF pág. 2 + SpiderLibrary.PanelColors)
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
                // Demais comandos 2B (relógio, data, efeitos de saída/entrada)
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
            chars.push(StyledChar {
                ch,
                font,
                color,
                position,
                scroll,
                speed,
                blink,
            });
        }
        i += 1;
    }

    build_display_message(chars, repetitions)
}

/// Decodifica payload BCC legado preservando fontes (`0x00..0x0B`), cores (`0xAF..0xC0`),
/// velocidade (`0xC1..0xC4`), cursor (`0xC5..0xC9`) e pisca (`0x9D`).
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

    let mut chars: Vec<StyledChar> = Vec::new();
    let mut font = PanelFont::Font5x7;
    let mut color = LedColor::Default;
    let mut position = LinePosition::Center;
    let mut scroll = ScrollMode::Fixed;
    let mut speed = ScrollSpeed::Speed3;
    let mut blink = false;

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
            // Pisca BCC
            0x9D => {
                blink = true;
                for c in &mut chars {
                    if c.position == position {
                        c.blink = true;
                    }
                }
            }
            // Cores BCC (RGY)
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
            // Demais efeitos/gráficos BCC ignorados
            0x9A..=0xAE | 0xCA..=0xD3 => {}
            b'\r' => {}
            0x20..=0x7e => chars.push(StyledChar {
                ch: byte as char,
                font,
                color,
                position,
                scroll,
                speed,
                blink,
            }),
            0x80..=0x99 => {
                if let Some(ch) = decode_spider_accent(byte) {
                    chars.push(StyledChar {
                        ch,
                        font,
                        color,
                        position,
                        scroll,
                        speed,
                        blink,
                    });
                }
            }
            0xd4..=0xff => chars.push(StyledChar {
                ch: char::from(byte),
                font,
                color,
                position,
                scroll,
                speed,
                blink,
            }),
            _ => {}
        }
    }

    Some(build_display_message(chars, repetitions))
}

fn build_display_message(chars: Vec<StyledChar>, repetitions: u8) -> DisplayMessage {
    let mut plain = String::new();
    let mut last_pos: Option<LinePosition> = None;
    for sc in &chars {
        if let Some(prev) = last_pos
            && prev != sc.position
            && !plain.ends_with(' ')
            && !plain.is_empty()
        {
            plain.push(' ');
        }
        plain.push(sc.ch);
        last_pos = Some(sc.position);
    }

    DisplayMessage {
        chars,
        plain_text: plain.trim().to_owned(),
        repetitions,
    }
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
    fn test_crc16_frame_decode() {
        let mut decoder = FrameDecoder::default();
        let full = make_crc_frame(CMD_QUICK_MESSAGE, b"HELLO");

        let frames = decoder.push(&full);
        assert_eq!(frames.len(), 1);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(frame.destination, 1);
        assert_eq!(frame.command, 0x82);
        assert_eq!(frame.data, b"HELLO");
    }

    #[test]
    fn test_crc16_fragmented_under_13_bytes() {
        let mut decoder = FrameDecoder::default();
        let full = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, b"OK");

        assert!(decoder.push(&full[..8]).is_empty());
        let frames = decoder.push(&full[8..]);
        assert_eq!(frames.len(), 1);
        let frame = frames[0].as_ref().unwrap();
        let msg = decode_message(frame).unwrap();
        assert_eq!(msg.plain_text, "OK");
        assert_eq!(msg.repetitions, 0x30);
    }

    #[test]
    fn test_crc16_editor_payload_preserves_font_color_cursor_speed() {
        // Payload real gerado por DotPanel.GetMessageData():
        // AA-27 (Rol_Superior) AA-70 (Red1) AA-15 (10x16) AA-40-0A (Speed1) "TESTE"
        let payload = [
            0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x15, 0xAA, 0x40, 0x0A, b'T', b'E', b'S', b'T', b'E',
        ];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();

        assert_eq!(msg.plain_text, "TESTE");
        assert_eq!(msg.chars.len(), 5);
        assert_eq!(msg.chars[0].font, PanelFont::Font10x16);
        assert_eq!(msg.chars[0].color, LedColor::Red1);
        assert_eq!(msg.chars[0].position, LinePosition::Top);
        assert_eq!(msg.chars[0].scroll, ScrollMode::Scroll);
        assert_eq!(msg.chars[0].speed, ScrollSpeed::Speed1);
    }

    #[test]
    fn test_crc16_empty_editor_controls_produces_empty_message() {
        let payload = [0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x11, 0xAA, 0x40, 0x06];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();
        assert!(msg.is_empty());
        assert_eq!(msg.plain_text, "");
    }

    #[test]
    fn test_crc16_pdf_example_two_lines_and_accents() {
        let mut payload = vec![
            0xAA, 0x12, 0xAA, 0x70, 0xAA, 0x01, 0x20, 0x20, b'S', b'P', b'I', b'D', b'E', b'R',
            0x20, 0xAA, 0x72, 0xAA, 0x24,
        ];
        payload.extend_from_slice(b"Tecnologia ");
        payload.extend_from_slice(&[0x80, 0x85, 0x89]); // ÇÃÓ

        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_QUICK_MESSAGE, &payload);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();

        assert_eq!(msg.plain_text, "SPIDER Tecnologia ÇÃÓ");
        // Linha superior: Font6x7, Red1, Top, Fixed
        let top_char = msg.chars.iter().find(|c| c.ch == 'S').unwrap();
        assert_eq!(top_char.font, PanelFont::Font6x7);
        assert_eq!(top_char.color, LedColor::Red1);
        assert_eq!(top_char.position, LinePosition::Top);
        assert_eq!(top_char.scroll, ScrollMode::Fixed);
        // Linha inferior: Font6x7, Green1, Bottom, Scroll
        let bot_char = msg.chars.iter().find(|c| c.ch == 'T').unwrap();
        assert_eq!(bot_char.font, PanelFont::Font6x7);
        assert_eq!(bot_char.color, LedColor::Green1);
        assert_eq!(bot_char.position, LinePosition::Bottom);
        assert_eq!(bot_char.scroll, ScrollMode::Scroll);
    }

    #[test]
    fn test_crc16_full_message_slot_52h() {
        let msg_bytes = [
            0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x17, 0xAA, 0x40, 0x06, b'S', b'L', b'O', b'T', b'1',
        ];
        let mut data = vec![0x01, 0x01, 0x00, msg_bytes.len() as u8, 0x01, 0x00, 0x00, 0x00, 0x00];
        data.extend_from_slice(&msg_bytes);

        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_FULL_MESSAGE, &data);
        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();
        assert_eq!(msg.plain_text, "SLOT1");
        assert_eq!(msg.chars[0].font, PanelFont::Font14x16);
    }

    #[test]
    fn test_crc16_response_generation() {
        let kind = FrameKind::Crc16 {
            source_class: 0x50,
            source_group: 0x01,
            source_id: 0x01,
            dest_class: 0xAA,
            dest_group: 0x00,
            dest_id: 0x01,
            curr_frame: 0x01,
            tot_frames: 0x01,
        };
        let resp = build_response(&kind, 0x82, true);
        assert_eq!(
            resp,
            vec![
                0x01, 0x02, 0xAA, 0x00, 0x01, 0x50, 0x01, 0x01, 0x82, 0x01, 0x01, 0x00, 0x01,
                0x06, 0x03, 0x14, 0x82
            ]
        );
        assert_eq!(crc16(&resp), 0x0000);
    }

    #[test]
    fn test_bcc_frame_decode_styles_and_response() {
        let mut decoder = FrameDecoder::default();
        // Duração 5s (0x35), fonte 10x16 (0x07), cor amarela (0xB2), texto "AÇO"
        let payload = [0x35, 0x07, 0xB2, b'A', 0x80, b'O'];
        let mut raw = vec![0x01, 0x02, 0x01, 0x82, payload.len() as u8];
        raw.extend_from_slice(&payload);
        raw.push(0x03);
        let checksum = bcc(&raw[1..]);
        raw.push(checksum);

        let frame = decoder.push(&raw).pop().unwrap().unwrap();
        let msg = decode_message(&frame).unwrap();
        assert_eq!(msg.plain_text, "AÇO");
        assert_eq!(msg.repetitions, 0x35);
        assert_eq!(msg.chars[0].font, PanelFont::Font10x16);
        assert_eq!(msg.chars[0].color, LedColor::Yellow1);

        let resp = build_response(&frame.kind, frame.command, true);
        assert_eq!(resp, vec![0x06]);
    }
}
