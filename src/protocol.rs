//! Enquadramento e subconjunto do protocolo descrito no manual Spider (BCC e CRC16).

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

/// Decodifica texto e duração/repetições a partir de um quadro Spider (CRC16 ou BCC).
pub fn decode_message(frame: &Frame) -> Option<(String, u8)> {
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

/// Decodifica payload CRC16 ignorando comandos de formatação `0xAA <cmd> [param]`
/// e traduzindo acentos Spider (`0x80..0x99`).
fn decode_crc16_payload(payload: &[u8]) -> (String, u8) {
    let mut repetitions: u8 = 0x30; // permanente por padrão
    let mut result = String::new();
    let mut i = 0;

    while i < payload.len() {
        let byte = payload[i];
        if byte == CRC_ESCAPE {
            if i + 1 >= payload.len() {
                break;
            }
            let func = payload[i + 1];
            match func {
                // Funções de 3 bytes: 0xAA <func> <param>
                0x0F | 0x18 | 0x22 | 0x26 | 0x40 => {
                    i = (i + 3).min(payload.len());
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
                // Troca de linha / cursor: separa blocos de texto caso já haja conteúdo
                0x01..=0x04 | 0x23..=0x28 => {
                    if !result.is_empty() && !result.ends_with(' ') && !result.ends_with('\n') {
                        result.push(' ');
                    }
                    i += 2;
                }
                // Demais funções de 2 bytes: fontes (0x10..0x17), cores (0x70..0x79), efeitos, etc.
                _ => {
                    i += 2;
                }
            }
            continue;
        }

        match byte {
            b'\r' => {}
            b'\n' => result.push('\n'),
            0x20..=0x7e => result.push(byte as char),
            0x80..=0x99 => {
                if let Some(ch) = decode_spider_accent(byte) {
                    result.push(ch);
                }
            }
            0xa0..=0xff => result.push(char::from(byte)),
            _ => {}
        }
        i += 1;
    }

    (result.trim().to_owned(), repetitions)
}

/// Decodifica payload BCC legado: 1º byte é duração (`>= 0x30`, `0x30` = permanente),
/// ignorando bytes de controle BCC (`0x00..0x0B` e `0x9A..0xD3`).
fn decode_bcc_payload(data: &[u8]) -> Option<(String, u8)> {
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

    let mut result = String::new();
    for &byte in text_slice {
        match byte {
            b'\r' => {}
            b'\n' => result.push('\n'),
            0x20..=0x7e => result.push(byte as char),
            0x80..=0x99 => {
                if let Some(ch) = decode_spider_accent(byte) {
                    result.push(ch);
                }
            }
            // Comandos de controle BCC (fontes 0x00..0x0B, efeitos/cores/cursor/velocidade/gráficos 0x9A..0xD3)
            0x00..=0x0b | 0x9a..=0xd3 => {}
            0xd4..=0xff => result.push(char::from(byte)),
            _ => {}
        }
    }
    Some((result, repetitions))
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
        // Teste oficial com base no frame gerado pela SpiderLibrary.dll:
        // 01-02-01-01-01-01-01-01-82-01-01-00-05-48-45-4C-4C-4F-03 -> CRC = 0x5336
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
        assert_eq!(
            frame.kind,
            FrameKind::Crc16 {
                source_class: 0x50,
                source_group: 0x01,
                source_id: 0x01,
                dest_class: 0xAA,
                dest_group: 0x00,
                dest_id: 0x01,
                curr_frame: 0x01,
                tot_frames: 0x01,
            }
        );
    }

    #[test]
    fn test_crc16_fragmented_under_13_bytes() {
        let mut decoder = FrameDecoder::default();
        let full = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, b"OK");

        // Envia primeiro 8 bytes (< 13 bytes de header CRC16)
        assert!(decoder.push(&full[..8]).is_empty());
        // Envia o restante
        let frames = decoder.push(&full[8..]);
        assert_eq!(frames.len(), 1);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(frame.command, CMD_INSTANT_QUICK_MESSAGE);
        assert_eq!(decode_message(frame), Some(("OK".to_owned(), 0x30)));
    }

    #[test]
    fn test_crc16_editor_payload_strips_aa_controls() {
        // Payload real gerado por DotPanel.GetMessageData() no SpiderMessageEditor:
        // AA-27 (WriteUp) AA-70 (Red1) AA-11 (Font 5x7) AA-40-06 (Speed3) "TESTE"
        let payload = [
            0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x11, 0xAA, 0x40, 0x06, b'T', b'E', b'S', b'T', b'E',
        ];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frames = decoder.push(&raw);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(decode_message(frame), Some(("TESTE".to_owned(), 0x30)));
    }

    #[test]
    fn test_crc16_empty_editor_controls_produces_empty_text() {
        // Sem texto digitado no DotPanel: só cabeçalho de formatação (antes gerava "'ªpªª@" -> 'P')
        let payload = [0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x11, 0xAA, 0x40, 0x06];
        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_INSTANT_QUICK_MESSAGE, &payload);
        let frames = decoder.push(&raw);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(decode_message(frame), Some((String::new(), 0x30)));
    }

    #[test]
    fn test_crc16_pdf_example_two_lines_and_accents() {
        // Exemplo oficial do manual CRC16 v1.04 pág. 4 + acentos (pág. 7)
        let mut payload = vec![
            0xAA, 0x12, 0xAA, 0x70, 0xAA, 0x01, 0x20, 0x20, b'S', b'P', b'I', b'D', b'E', b'R',
            0x20, 0xAA, 0x72, 0xAA, 0x24,
        ];
        payload.extend_from_slice(b"Tecnologia ");
        payload.extend_from_slice(&[0x80, 0x85, 0x89]); // ÇÃÓ
        payload.extend_from_slice(&[0x20, 0x20, 0x20]);

        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_QUICK_MESSAGE, &payload);
        let frames = decoder.push(&raw);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(
            decode_message(frame),
            Some(("SPIDER Tecnologia ÇÃÓ".to_owned(), 0x30))
        );
    }

    #[test]
    fn test_crc16_full_message_slot_52h() {
        // Header 9B: nMsg=1, nSlot=1, size=14, active=1, func=0, week=0, tOn=0, tOff=0
        let msg = [
            0xAA, 0x27, 0xAA, 0x70, 0xAA, 0x11, 0xAA, 0x40, 0x06, b'S', b'L', b'O', b'T', b'1',
        ];
        let mut data = vec![0x01, 0x01, 0x00, msg.len() as u8, 0x01, 0x00, 0x00, 0x00, 0x00];
        data.extend_from_slice(&msg);

        let mut decoder = FrameDecoder::default();
        let raw = make_crc_frame(CMD_FULL_MESSAGE, &data);
        let frames = decoder.push(&raw);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(decode_message(frame), Some(("SLOT1".to_owned(), 0x30)));
    }

    #[test]
    fn test_crc16_response_generation() {
        let kind = FrameKind::Crc16 {
            source_class: 0x50, // PC
            source_group: 0x01,
            source_id: 0x01,
            dest_class: 0xAA, // Painel
            dest_group: 0x00,
            dest_id: 0x01,
            curr_frame: 0x01,
            tot_frames: 0x01,
        };
        let resp = build_response(&kind, 0x82, true);
        assert_eq!(resp.len(), 17);
        // Esperado validado contra SpiderLibrary.dll:
        // 01 02 AA 00 01 50 01 01 82 01 01 00 01 06 03 14 82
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
    fn test_bcc_frame_decode_and_response() {
        let mut decoder = FrameDecoder::default();
        // SOH STX DEST CMD LEN DATA ETX BCC
        // Payload BCC com duração 5s (0x35), cor amarela (0xB2) e acento Ç (0x80)
        let payload = [0x35, 0xB2, b'A', 0x80, b'O'];
        let mut raw = vec![0x01, 0x02, 0x01, 0x82, payload.len() as u8];
        raw.extend_from_slice(&payload);
        raw.push(0x03);
        let checksum = bcc(&raw[1..]);
        raw.push(checksum);

        let frames = decoder.push(&raw);
        assert_eq!(frames.len(), 1);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(frame.destination, 1);
        assert_eq!(frame.command, 0x82);
        assert_eq!(frame.kind, FrameKind::Bcc);
        assert_eq!(decode_message(frame), Some(("AÇO".to_owned(), 0x35)));

        let resp = build_response(&frame.kind, frame.command, true);
        assert_eq!(resp, vec![0x06]);
    }
}
