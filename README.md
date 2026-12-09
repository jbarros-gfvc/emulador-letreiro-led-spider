# Emulador de Letreiro LED Spider

Emulador desktop em Rust para painéis eletrônicos **Spider Tecnologia**. Atua como dispositivo virtual via **TCP/IP** (listener) ou **Serial (RS-232/RS-485)**, compatível com o **Editor de Mensagens oficial da Spider (`SpiderMessageEditor.exe`)** no protocolo **CRC16** e com clientes legados no protocolo **BCC** (como a biblioteca [`spider-lib`](https://github.com/jbarros-gfvc/spider-lib)).

## Recursos

- **Protocolo duplo automático (CRC16 + BCC)**:
  - **CRC16 v1.04**: cabeçalho de 13 bytes, verificação CRC-16-CCITT (`0x1021`, init `0xFFFF`), resposta ACK/NAK em quadro de 17 bytes e parser de comandos com escape `0xAA`.
  - **BCC legado**: enquadramento `SOH STX DEST CMD NCHAR DADOS ETX BCC` com resposta ACK/NAK de 1 byte.
- **Comandos suportados**:
  - `0x82` (`QuickMessage`), `0x92` / `0xA2` (`InstantQuickMessage` com/sem reinício), `0x83` (`OutQuickMessage`), `0x52` (`FullMessage` em slot), `0x84` (`ClearSlots`), `0x88` (`SetClock`), `0x67` (`UploadGraphic` 16×16 R+G em 10 slots `0x31..0x3A`).
- **Leiaute configurável do painel**:
  - **Linhas**: `1 linha` (16 LEDs) ou `2 linhas` (32 LEDs — 16 LEDs por linha), selecionável independentemente.
  - **Colunas**: `64`, `96` ou `128` LEDs.
  - **Cores**: `Tricolor (RGY)` / `RGB` (respeita cores por caractere do protocolo) ou monocromático (`Âmbar`, `Vermelho`, `Verde`).
- **Renderização fiel**:
  - Fontes Spider `4x7`, `5x7`, `6x7`, `10x7`, `12x7`, `11x14`, `8x15`, `5x16`, `8x16`, `10x16`, `10x16 Bold`, `12x16`, `14x16`.
  - Tabela de acentos PT-BR Spider (`0x80..0x99`).
  - Funções do painel: **Pausa**, **Relógio** (`HH:MM` sincronizável via `0x88` ou hora local), **Data** (`DD/MM/AA`), **Temperatura** (sensor simulado editável na interface), **Gráficos 16×16** (fixos e editáveis), **Pisca / Pisca Invertido**, **Relé/Bip**, velocidades de rolagem e efeitos de entrada/saída.
- **Diagnóstico integrado**: log monospace com dump hexadecimal dos quadros recebidos (`RX [CRC16|BCC]`).

## Clonar

```bash
git clone https://github.com/jbarros-gfvc/emulador-letreiro-led-spider.git
cd emulador-letreiro-led-spider
```

Instale o Rust pelo [rustup](https://rustup.rs/) caso ainda não esteja disponível.

## Executar e Testar

```bash
# Iniciar o emulador
cargo run

# Rodar testes unitários
cargo test
```

## Teste via Python (`spider-lib`)

O utilitário [`tools/test_tcp.py`](tools/test_tcp.py) usa a biblioteca externa [`spider-lib`](https://github.com/jbarros-gfvc/spider-lib):

```bash
pip install git+https://github.com/jbarros-gfvc/spider-lib.git

python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 "TESTE SPIDER"
python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 --duration 5 "MENSAGEM 5S"
python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 --out
```

Detalhes completos do protocolo e da arquitetura: [`docs/arquitetura-e-plano.md`](docs/arquitetura-e-plano.md).
