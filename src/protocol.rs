//! Enquadramento e subconjunto do protocolo descrito no manual Spider.

pub const SOH: u8 = 0x01;
pub const STX: u8 = 0x02;
pub const ETX: u8 = 0x03;
pub const ACK: u8 = 0x06;
pub const NAK: u8 = 0x15;
pub const CMD_QUICK_MESSAGE: u8 = 0x82;
pub const CMD_OUT_QUICK_MESSAGE: u8 = 0x83;
pub const MAX_DATA_LENGTH: usize = 240;

#[derive(Debug, Clone)]
pub struct Frame {
    pub destination: u8,
    pub command: u8,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub enum DecodeError {
    InvalidStart,
    DataTooLong,
    InvalidEnd,
    InvalidChecksum,
}

/// Parser incremental: aceita fragmentação de quadros e vários quadros por leitura.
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

            let data_length = self.buffer[4] as usize;
            if data_length > MAX_DATA_LENGTH {
                self.buffer.drain(..5);
                results.push(Err(DecodeError::DataTooLong));
                continue;
            }
            let frame_length = data_length + 7;
            if self.buffer.len() < frame_length {
                break;
            }

            let packet: Vec<u8> = self.buffer.drain(..frame_length).collect();
            if packet[5 + data_length] != ETX {
                results.push(Err(DecodeError::InvalidEnd));
                continue;
            }
            if bcc(&packet[1..=5 + data_length]) != packet[6 + data_length] {
                results.push(Err(DecodeError::InvalidChecksum));
                continue;
            }

            results.push(Ok(Frame {
                destination: packet[2],
                command: packet[3],
                data: packet[5..5 + data_length].to_vec(),
            }));
        }

        results
    }
}

/// BCC documentado: XOR com cada byte e deslocamento à esquerda em 8 bits.
pub fn bcc(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |value, byte| (value ^ byte).wrapping_shl(1))
}

/// Cria mensagem de resposta ACK/NAK (byte único, sem quadro).
pub fn response(accepted: bool) -> u8 {
    if accepted { ACK } else { NAK }
}

/// Decodificação visual inicial: ASCII e Latin-1 imprimível; comandos Spider
/// especiais e fontes proprietárias ainda não são interpretados.
pub fn quick_message_text(data: &[u8]) -> Option<(String, u8)> {
    let (&repetitions, text) = data.split_first()?;
    if repetitions < 0x30 {
        return None;
    }

    let mut result = String::new();
    for byte in text {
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

