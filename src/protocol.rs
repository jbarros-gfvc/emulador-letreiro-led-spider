//! Enquadramento e subconjunto do protocolo descrito no manual Spider (BCC e CRC16).

pub const SOH: u8 = 0x01;
pub const STX: u8 = 0x02;
pub const ETX: u8 = 0x03;
pub const ACK: u8 = 0x06;
pub const NAK: u8 = 0x15;
pub const CMD_QUICK_MESSAGE: u8 = 0x82;
pub const CMD_OUT_QUICK_MESSAGE: u8 = 0x83;
pub const CMD_INSTANT_QUICK_MESSAGE_RESTART: u8 = 0x92;
pub const CMD_INSTANT_QUICK_MESSAGE: u8 = 0xA2;
pub const CMD_SET_CLOCK: u8 = 0x88;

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

            // 1. Tenta decodificar como quadro CRC16 (Header 13 bytes: SOH STX sC sG sI dC dG dI cmd cur tot lenHi lenLo)
            if self.buffer.len() >= 13 {
                let n_data = ((self.buffer[11] as usize) << 8) | (self.buffer[12] as usize);
                if n_data <= MAX_CRC_DATA_LENGTH {
                    let crc_frame_len = 16 + n_data; // 13 header + n_data + ETX(1) + CRC(2)
                    if self.buffer.len() < crc_frame_len {
                        // Quadro CRC16 ainda não terminou de chegar; aguarda próximos bytes
                        // Só verifica BCC se o buffer for inconsistente com CRC
                        let bcc_candidate_len = 7 + (self.buffer[4] as usize);
                        if self.buffer.len() >= bcc_candidate_len && self.buffer[5 + (self.buffer[4] as usize)] == ETX {
                            // Poderia ser BCC
                        } else {
                            break;
                        }
                    } else if self.buffer[13 + n_data] == ETX && crc16(&self.buffer[..crc_frame_len]) == 0 {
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

            // 2. Tenta decodificar como quadro legado BCC (SOH STX DEST CMD LEN DATA ETX BCC)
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

            // Se o buffer não pôde ser resolvido como BCC nem CRC16:
            // Se o buffer for menor que um quadro CRC completo potencial, aguarda
            if self.buffer.len() >= 13 {
                let n_data = ((self.buffer[11] as usize) << 8) | (self.buffer[12] as usize);
                if n_data <= MAX_CRC_DATA_LENGTH && self.buffer.len() < 16 + n_data {
                    break;
                }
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

/// Decodificação visual inicial: aceita ASCII e Latin-1 imprimível.
pub fn quick_message_text(data: &[u8]) -> Option<(String, u8)> {
    if data.is_empty() {
        return None;
    }
    let (&first_byte, rest) = data.split_first()?;
    let (repetitions, text_slice) = if first_byte >= 0x30 {
        (first_byte, rest)
    } else if first_byte == 0 {
        (0x30, rest) // 0 => permanente
    } else {
        // Formato sem prefixo explícito de repetições: exibe texto completo permanente
        (0x30, data)
    };

    let mut result = String::new();
    for byte in text_slice {
        match *byte {
            b'\r' => {}
            b'\n' => result.push('\n'),
            0x20..=0x7e => result.push(*byte as char),
            0xa0..=0xff => result.push(char::from(*byte)),
            _ => {}
        }
    }
    Some((result, repetitions))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Frame do SpiderMessageEditor (dest_id = 1, cmd = 0x82)
        let frame_bytes = [
            0x01, 0x02, 0x50, 0x01, 0x01, 0xAA, 0x00, 0x01, 0x82, 0x01, 0x01, 0x00, 0x05, b'H',
            b'E', b'L', b'L', b'O', 0x03,
        ];
        let crc = crc16(&frame_bytes);
        let mut full = frame_bytes.to_vec();
        full.push((crc >> 8) as u8);
        full.push((crc & 0xFF) as u8);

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
        let payload = b"1OI";
        let mut raw = vec![0x01, 0x02, 0x01, 0x82, payload.len() as u8];
        raw.extend_from_slice(payload);
        raw.push(0x03);
        let checksum = bcc(&raw[1..]);
        raw.push(checksum);

        let frames = decoder.push(&raw);
        assert_eq!(frames.len(), 1);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(frame.destination, 1);
        assert_eq!(frame.command, 0x82);
        assert_eq!(frame.kind, FrameKind::Bcc);

        let resp = build_response(&frame.kind, frame.command, true);
        assert_eq!(resp, vec![0x06]);
    }

    #[test]
    fn test_cmd_a2_instant_message() {
        let mut decoder = FrameDecoder::default();
        let payload = b"URGENTE";
        let mut raw = vec![
            SOH, STX, 0x50, 0x01, 0x01, 0xAA, 0x00, 0x01, CMD_INSTANT_QUICK_MESSAGE, 0x01, 0x01,
            0x00, payload.len() as u8,
        ];
        raw.extend_from_slice(payload);
        raw.push(ETX);
        let crc = crc16(&raw);
        raw.push((crc >> 8) as u8);
        raw.push((crc & 0xFF) as u8);

        let frames = decoder.push(&raw);
        assert_eq!(frames.len(), 1);
        let frame = frames[0].as_ref().unwrap();
        assert_eq!(frame.command, CMD_INSTANT_QUICK_MESSAGE);
        let resp = build_response(&frame.kind, frame.command, true);
        assert_eq!(resp.len(), 17);
        assert_eq!(resp[8], CMD_INSTANT_QUICK_MESSAGE);
        assert_eq!(resp[13], ACK);
        assert_eq!(crc16(&resp), 0x0000);
    }
}
