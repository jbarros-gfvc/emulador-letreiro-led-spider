//! Fontes matriciais e rasterização para o painel LED Spider (16x64).

/// Tamanhos de fonte suportados pelo protocolo Spider (CRC16 e BCC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelFont {
    Font4x7,
    Font5x7,
    Font6x7,
    Font10x7,
    Font12x7,
    #[allow(dead_code)]
    Font6x10,
    #[allow(dead_code)]
    Font7x14,
    Font11x14,
    Font8x15,
    Font5x16,
    Font8x16,
    Font10x16,
    Font10x16Bold,
    Font12x16,
    Font14x16,
}

impl PanelFont {
    /// Largura e altura do glifo em LEDs (colunas, linhas).
    pub const fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Font4x7 => (4, 7),
            Self::Font5x7 => (5, 7),
            Self::Font6x7 => (6, 7),
            Self::Font10x7 => (10, 7),
            Self::Font12x7 => (12, 7),
            Self::Font6x10 => (6, 10),
            Self::Font7x14 => (7, 14),
            Self::Font11x14 => (11, 14),
            Self::Font8x15 => (8, 15),
            Self::Font5x16 => (5, 16),
            Self::Font8x16 => (8, 16),
            Self::Font10x16 | Self::Font10x16Bold => (10, 16),
            Self::Font12x16 => (12, 16),
            Self::Font14x16 => (14, 16),
        }
    }

    /// Espaçamento horizontal em colunas de LED entre caracteres consecutivos.
    pub const fn spacing(self) -> usize {
        match self {
            Self::Font4x7 | Self::Font5x7 | Self::Font6x7 | Self::Font6x10 | Self::Font5x16 => 1,
            Self::Font7x14
            | Self::Font8x15
            | Self::Font8x16
            | Self::Font10x7
            | Self::Font10x16
            | Self::Font10x16Bold => 1,
            Self::Font11x14 | Self::Font12x7 | Self::Font12x16 | Self::Font14x16 => 2,
        }
    }

    pub const fn advance(self) -> usize {
        self.dimensions().0 + self.spacing()
    }

    pub const fn is_full_height(self) -> bool {
        self.dimensions().1 > 8
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Font4x7 => "4x7",
            Self::Font5x7 => "5x7",
            Self::Font6x7 => "6x7",
            Self::Font10x7 => "10x7",
            Self::Font12x7 => "12x7",
            Self::Font6x10 => "6x10",
            Self::Font7x14 => "7x14",
            Self::Font11x14 => "11x14",
            Self::Font8x15 => "8x15",
            Self::Font5x16 => "5x16",
            Self::Font8x16 => "8x16",
            Self::Font10x16 => "10x16",
            Self::Font10x16Bold => "10x16 Bold",
            Self::Font12x16 => "12x16",
            Self::Font14x16 => "14x16",
        }
    }
}

/// Consulta se o pixel `(x, y)` de um caractere na fonte especificada está aceso.
pub fn glyph_pixel(ch: char, font: PanelFont, x: usize, y: usize) -> bool {
    let (w, h) = font.dimensions();
    if x >= w || y >= h {
        return false;
    }

    let base = base_glyph_5x7(ch);
    let src_y = map_axis(y, h, 7);

    // Font4x7: compactação 5 -> 4 preservando bordas e haste central
    if w == 4 {
        let row = base[src_y];
        return match x {
            0 => (row & 0b10000) != 0,
            1 => (row & 0b01000) != 0 || ((row & 0b00100) != 0 && (row & 0b01010) == 0),
            2 => (row & 0b00010) != 0 || ((row & 0b00100) != 0 && (row & 0b01010) == 0),
            3 => (row & 0b00001) != 0,
            _ => false,
        };
    }

    let src_x = map_axis(x, w, 5);
    let lit = (base[src_y] & (1 << (4 - src_x))) != 0;

    if font == PanelFont::Font10x16Bold && !lit && x > 0 {
        let prev_x = map_axis(x - 1, w, 5);
        return (base[src_y] & (1 << (4 - prev_x))) != 0;
    }

    lit
}

/// Mapeamento simétrico de coordenada destino [0..dst) para origem [0..src).
fn map_axis(pos: usize, dst: usize, src: usize) -> usize {
    if dst == src {
        return pos;
    }
    // Mapeamento simétrico para manter traços esquerda/direita equilibrados
    if dst == 6 && src == 5 {
        return [0, 1, 2, 2, 3, 4][pos];
    }
    ((pos * src) / dst).min(src - 1)
}

/// Matriz base 5x7 (bit 4 = coluna esquerda, bit 0 = coluna direita).
fn base_glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        // Maiúsculas
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        // Minúsculas
        'a' => [0, 0, 14, 1, 15, 17, 15],
        'b' => [16, 16, 30, 17, 17, 17, 30],
        'c' => [0, 0, 14, 17, 16, 17, 14],
        'd' => [1, 1, 15, 17, 17, 17, 15],
        'e' => [0, 0, 14, 17, 31, 16, 14],
        'f' => [6, 9, 8, 28, 8, 8, 8],
        'g' => [0, 15, 17, 17, 15, 1, 14],
        'h' => [16, 16, 22, 25, 17, 17, 17],
        'i' => [4, 0, 12, 4, 4, 4, 14],
        'j' => [2, 0, 6, 2, 2, 18, 12],
        'k' => [16, 16, 18, 20, 24, 20, 18],
        'l' => [12, 4, 4, 4, 4, 4, 14],
        'm' => [0, 0, 26, 21, 21, 21, 17],
        'n' => [0, 0, 22, 25, 17, 17, 17],
        'o' => [0, 0, 14, 17, 17, 17, 14],
        'p' => [0, 0, 30, 17, 30, 16, 16],
        'q' => [0, 0, 15, 17, 15, 1, 1],
        'r' => [0, 0, 22, 25, 16, 16, 16],
        's' => [0, 0, 15, 16, 14, 1, 30],
        't' => [8, 8, 28, 8, 8, 9, 6],
        'u' => [0, 0, 17, 17, 17, 19, 13],
        'v' => [0, 0, 17, 17, 17, 10, 4],
        'w' => [0, 0, 17, 17, 21, 21, 10],
        'x' => [0, 0, 17, 10, 4, 10, 17],
        'y' => [0, 0, 17, 17, 15, 1, 14],
        'z' => [0, 0, 31, 2, 4, 8, 31],
        // Acentos PT-BR (com marcação diacrítica visível na matriz 5x7)
        'Ç' => [14, 17, 16, 16, 17, 14, 4],
        'ç' => [0, 14, 16, 16, 14, 4, 8],
        'Á' | 'À' | 'Â' | 'Ã' => [10, 4, 14, 17, 31, 17, 17],
        'á' | 'à' | 'â' | 'ã' => [2, 4, 14, 1, 15, 17, 15],
        'É' | 'Ê' => [2, 4, 31, 16, 30, 16, 31],
        'é' | 'ê' => [2, 4, 14, 17, 31, 16, 14],
        'Í' => [2, 4, 14, 4, 4, 4, 14],
        'í' => [2, 4, 12, 4, 4, 4, 14],
        'Ó' | 'Ô' | 'Õ' => [10, 4, 14, 17, 17, 17, 14],
        'ó' | 'ô' | 'õ' => [2, 4, 14, 17, 17, 17, 14],
        'Ú' => [2, 4, 17, 17, 17, 17, 14],
        'ú' => [2, 4, 17, 17, 17, 19, 13],
        'Ñ' => [13, 22, 17, 25, 21, 19, 17],
        'ñ' => [13, 22, 0, 22, 25, 17, 17],
        // Dígitos
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        // Pontuação e símbolos
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 4, 4, 8],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        ';' => [0, 12, 12, 0, 4, 4, 8],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '?' => [14, 17, 1, 2, 4, 0, 4],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        '\\' => [16, 8, 8, 4, 2, 2, 1],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '*' => [0, 4, 21, 14, 21, 4, 0],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '[' => [14, 8, 8, 8, 8, 8, 14],
        ']' => [14, 2, 2, 2, 2, 2, 14],
        '%' => [25, 25, 2, 4, 8, 19, 19],
        '$' => [4, 15, 20, 14, 5, 30, 4],
        '#' => [10, 10, 31, 10, 31, 10, 10],
        '@' => [14, 17, 1, 13, 21, 21, 14],
        '&' => [12, 18, 20, 8, 21, 18, 13],
        '\'' => [4, 4, 8, 0, 0, 0, 0],
        '"' => [10, 10, 0, 0, 0, 0, 0],
        '<' => [2, 4, 8, 16, 8, 4, 2],
        '>' => [8, 4, 2, 1, 2, 4, 8],
        '|' => [4, 4, 4, 4, 4, 4, 4],
        '°' => [12, 18, 18, 12, 0, 0, 0],
        _ => [0; 7],
    }
}

/// Gráfico customizável 16x16 gravado na memória via CMD 0x67 (32B Vermelho + 32B Verde).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomGraphic {
    pub red: [u8; 32],
    pub green: [u8; 32],
}

/// Cor de pixel de um gráfico 16x16 (bicolor RGY).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicPixel {
    Off,
    Red,
    Green,
    Yellow,
    Foreground,
}

impl CustomGraphic {
    pub fn pixel(&self, x: usize, y: usize) -> GraphicPixel {
        if x >= 16 || y >= 16 {
            return GraphicPixel::Off;
        }
        let byte_idx = y * 2 + (x / 8);
        let bit = 7 - (x % 8);
        let r = (self.red[byte_idx] & (1 << bit)) != 0;
        let g = (self.green[byte_idx] & (1 << bit)) != 0;
        match (r, g) {
            (true, true) => GraphicPixel::Yellow,
            (true, false) => GraphicPixel::Red,
            (false, true) => GraphicPixel::Green,
            (false, false) => GraphicPixel::Off,
        }
    }
}

/// Gráficos pré-gravados de fábrica (Protocolo Spider CRC16 v1.04 pág. 5 + BCC).
pub fn fixed_graphic_pixel(code: u8, x: usize, y: usize) -> GraphicPixel {
    if x >= 16 || y >= 16 {
        return GraphicPixel::Off;
    }
    let bitmap: [u16; 16] = match code {
        // 0x20: SIGA (seta para frente/direita)
        0x20 => [
            0x0000, 0x0000, 0x0180, 0x03C0, 0x07E0, 0x0FF0, 0x1FF8, 0x03C0,
            0x03C0, 0x03C0, 0x03C0, 0x03C0, 0x03C0, 0x03C0, 0x0000, 0x0000,
        ],
        // 0x21: PROIBIDO ESTACIONAR (círculo com corte + E)
        0x21 => [
            0x07E0, 0x1818, 0x2004, 0x4C02, 0x57C2, 0x9401, 0x9781, 0x9441,
            0x9421, 0x97D1, 0x9009, 0x4006, 0x4002, 0x2004, 0x1818, 0x07E0,
        ],
        // 0x22 / 0xCA: TELEFONE
        0x22 | 0xCA => [
            0x0000, 0x0FF0, 0x3FFC, 0x781E, 0x700E, 0x0000, 0x03C0, 0x07E0,
            0x1FF8, 0x3DB8, 0x3FF8, 0x3DB8, 0x3FF8, 0x3FFC, 0x0000, 0x0000,
        ],
        // 0x23: RECICLAGEM
        0x23 => [
            0x0000, 0x03C0, 0x07E0, 0x0C30, 0x1818, 0x0018, 0x301C, 0x700E,
            0x3004, 0x1800, 0x1C38, 0x0FFE, 0x07FC, 0x0038, 0x0000, 0x0000,
        ],
        // 0x24 / 0xD0: CARRO
        0x24 | 0xD0 => [
            0x0000, 0x0000, 0x0000, 0x0000, 0x07E0, 0x0FF0, 0x1818, 0x3FFC,
            0x7FFE, 0xFFFF, 0xFFFF, 0x7FFE, 0x3C3C, 0x1818, 0x0000, 0x0000,
        ],
        // 0xCB: CORAÇÃO (BCC)
        0xCB => [
            0x0000, 0x0000, 0x1C38, 0x3E7C, 0x7FFE, 0xFFFF, 0xFFFF, 0xFFFF,
            0x7FFE, 0x3FFC, 0x1FF8, 0x0FF0, 0x07E0, 0x03C0, 0x0180, 0x0000,
        ],
        // 0xD2: CASA (BCC)
        0xD2 => [
            0x0180, 0x03C0, 0x07E0, 0x0FF0, 0x1FF8, 0x3FFC, 0x7FFE, 0xFFFF,
            0x3FFC, 0x3FFC, 0x3C3C, 0x3C3C, 0x3C3C, 0x3FFC, 0x3FFC, 0x0000,
        ],
        // 0xD3: CHAVE (BCC)
        0xD3 => [
            0x0000, 0x0000, 0x0000, 0x0E00, 0x1100, 0x2080, 0x20FE, 0x20FF,
            0x2095, 0x1105, 0x0E00, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
        ],
        // Fallback: ícone quadrado com borda
        _ => [
            0x0000, 0x7FFE, 0x4002, 0x5FFA, 0x500A, 0x53CA, 0x524A, 0x53CA,
            0x500A, 0x5FFA, 0x4002, 0x7FFE, 0x0000, 0x0000, 0x0000, 0x0000,
        ],
    };

    if (bitmap[y] & (1 << (15 - x))) != 0 {
        GraphicPixel::Foreground
    } else {
        GraphicPixel::Off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_font_dimensions_increase_with_size() {
        assert_eq!(PanelFont::Font4x7.dimensions(), (4, 7));
        assert_eq!(PanelFont::Font5x7.dimensions(), (5, 7));
        assert_eq!(PanelFont::Font6x7.dimensions(), (6, 7));
        assert_eq!(PanelFont::Font5x16.dimensions(), (5, 16));
        assert_eq!(PanelFont::Font10x16.dimensions(), (10, 16));
        assert_eq!(PanelFont::Font14x16.dimensions(), (14, 16));
        assert!(!PanelFont::Font5x7.is_full_height());
        assert!(PanelFont::Font5x16.is_full_height());
        assert!(PanelFont::Font14x16.is_full_height());
    }

    #[test]
    fn test_glyph_scaling_preserves_pixels() {
        // 'T' tem barra superior cheia e haste vertical central em todas as fontes
        for font in [
            PanelFont::Font4x7,
            PanelFont::Font5x7,
            PanelFont::Font6x7,
            PanelFont::Font5x16,
            PanelFont::Font10x16,
            PanelFont::Font14x16,
        ] {
            let (w, h) = font.dimensions();
            for x in 0..w {
                assert!(glyph_pixel('T', font, x, 0), "top bar missing in {font:?} x={x}");
            }
            let mid_x = w / 2;
            assert!(glyph_pixel('T', font, mid_x, h - 1), "stem missing in {font:?}");
        }
    }
}
