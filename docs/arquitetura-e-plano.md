# Emulador de Letreiro Spider — Arquitetura e Protocolo

## Objetivo

Emular o comportamento de um painel eletrônico de LED **Spider** como dispositivo virtual. Um software controlador externo (como o **Editor de Mensagens oficial da Spider** ou uma aplicação usando [`spider-lib`](https://github.com/jbarros-gfvc/spider-lib)) conecta-se ao emulador por **TCP/IP** ou **Serial (RS-232/RS-485)**, envia quadros do protocolo Spider e recebe as confirmações `ACK`/`NAK` enquanto o letreiro virtual renderiza a mensagem em tempo real.

## Referências consultadas

1. `docs/manual-letreiro-spider.pdf` — Manual do Usuário (protocolo serial legado BCC, páginas 4–6 e 19–26).
2. `Protocolo Spider CRC16 v104.pdf` e `SpiderLibrary.dll` (Editor de Mensagens oficial da Spider) — enquadramento CRC16, comandos instantâneos (`0x92`/`0xA2`), escapes `0xAA`, tabela de acentos, slots (`0x52`/`0x84`), relógio (`0x88`) e gráficos 16×16 (`0x67`).

## Protocolos suportados

O `FrameDecoder` em `src/protocol.rs` é incremental (suporta fragmentação e múltiplos quadros por leitura) e identifica automaticamente **CRC16** e **BCC** no mesmo fluxo.

### 1. Protocolo CRC16 v1.04 (Editor oficial Spider)

```text
SOH STX sClass sGroup sId dClass dGroup dId CMD NFR NFRAME TAM_HI TAM_LO DADOS... ETX CRC_HI CRC_LO
```

- Cabeçalho fixo de 13 bytes (`SOH = 0x01`, `STX = 0x02`, origem padrão PC `0x50`, destino painel `0xAA` + `dest_id`).
- `TAM_DATA`: 2 bytes big-endian (limite configurado de 1024 bytes).
- `CRC16`: CRC-16-CCITT (polinômio `0x1021`, valor inicial `0xFFFF`, sem XOR final). O CRC calculado sobre o quadro completo incluindo os 2 bytes finais de CRC resulta em `0x0000`.
- **Resposta obrigatória (17 bytes)**: quadro CRC16 invertendo origem (painel) e destino (PC), com 1 byte de dados (`ACK = 0x06` ou `NAK = 0x15`).
- **Formatação no payload**: comandos precedidos pelo byte de escape `0xAA`:
  - Posicionamento fixo (`0x01`..`0x04`), `ClrTela` (`0x0B`), rolagem (`0x23`..`0x28`).
  - Fontes (`0x10`..`0x17`: `4x7`, `5x7`, `6x7`, `5x16`, `8x16`, `10x16`, `12x16`, `14x16`, além de `0x05`/`0x06`/`0x09`).
  - Cores RGY (`0x70`..`0x79`: Vermelho 1/2, Verde 1/2, Amarelo 1–4, MultiColor, Gray).
  - Funções 2B/3B: Pausa (`0x0F <seg>`), Gráfico 16×16 (`0x18 <pos>`), Relógio (`0x1D`), Data (`0x1E`), Temperatura (`0x1F`), Pisca (`0x22 <n>`), Pisca Invertido (`0x26 <n>`), TTL QuickMessage (`0x39 <n>`), Velocidade (`0x40 <vel>`).
  - Efeitos de saída (`0x31`..`0x36`, `0x3A`..`0x3F`) e entrada (`0x41`..`0x43`).

### 2. Protocolo BCC legado (`spider-lib` / manual serial)

```text
SOH STX DEST CMD NCHAR DADOS ETX BCC
```

- `DEST`: `0x01` a `0x20` (1 a 32); `NCHAR`: até 240 bytes.
- `BCC`: XOR acumulador + shift-left 1 bit em 8 bits de `STX` até `ETX` inclusive.
- **Resposta**: byte único `ACK = 0x06` ou `NAK = 0x15`.
- Primeiro byte de `QuickMessage`: `0x30` permanente, `0x31..` duração aproximada em segundos.
- Comandos inline: fontes (`0x00..0x0B`), acentos (`0x80..0x99`), relógio (`0x9A`), calendário (`0x9B`), pausa (`0x9C`), pisca (`0x9D`), efeitos (`0x9F..0xA6`), relé (`0xA2` liga / `0x83` desliga), temperatura (`0xAD`), cores RGY (`0xAF..0xC0`), velocidade (`0xC1..0xC4`), cursor (`0xC5..0xC9`) e gráficos (`0xCA..0xD3`).

### Comandos implementados

| CMD | Nome | Ação no emulador |
|---|---|---|
| `0x52` | `FullMessage` | Decodifica header de 9 bytes do slot e exibe mensagem completa |
| `0x67` | `UploadGraphic` | Grava gráfico 16×16 bicolor (32B Red + 32B Green) nos slots `0x31..0x3A` |
| `0x82` | `QuickMessage` | Exibe mensagem rápida (CRC16 ou BCC) |
| `0x83` | `OutQuickMessage` | Encerra mensagem rápida e limpa o painel |
| `0x84` | `ClearSlots` | Apaga exibição / slots |
| `0x88` | `SetClock` | Sincroniza o relógio interno do painel (`PanelClock`) |
| `0x92` | `InstantQuickMessageRestart` | Mensagem rápida instantânea do Editor (com reinício) |
| `0xA2` | `InstantQuickMessage` | Mensagem rápida instantânea do Editor (sem reinício) |

## Arquitetura do código

- `src/main.rs`: inicialização da janela `eframe/egui`.
- `src/app.rs`: interface alinhada em cards/grids, framebuffer dinâmico (`16/32 × 64/96/128`), sequenciador de páginas, rolagem, pausa, pisca/invertido, efeitos de entrada/saída, cores RGY e log monospace.
- `src/protocol.rs`: `FrameDecoder` (CRC16 + BCC), cálculo CRC16/BCC, geração de respostas ACK/NAK (1B e 17B), parser de comandos, tabela de acentos Spider (`0x80..0x99`) e modelo `DisplayMessage` / `DisplayPage`.
- `src/transport.rs`: workers `TcpListener` e `serialport`, validação de endereço, despacho de comandos e log RX hex.
- `src/font.rs`: rasterização das fontes Spider (`4x7`..`14x16`), ASCII completo + acentos PT-BR e bitmaps 16×16 (fixos de fábrica e customizados R+G).
- `src/clock.rs`: `PanelClock` com suporte a `GetLocalTime` (Windows) e sincronização via `CMD 0x88`.

Bibliotecas Rust: `eframe/egui`, `serialport`, `serde`, `serde_json` e `std::net`.

## Configuração persistida (`spider-emulator.json`)

Salva no diretório atual de execução via botão **Salvar configuração** ou ao iniciar o transporte:

```json
{
  "transport": "Tcp",
  "panel_address": 1,
  "serial_port": "COM1",
  "baud_rate": 4800,
  "data_bits": "Eight",
  "parity": "None",
  "stop_bits": "One",
  "tcp_bind_ip": "127.0.0.1",
  "tcp_port": 2101,
  "panel_color": "Tricolor (RGY)",
  "simulated_temp_c": 25,
  "panel_lines": 1,
  "panel_columns": 64
}
```

- `panel_lines`: `1` (16 LEDs de altura) ou `2` (32 LEDs de altura — 16 LEDs por linha).
- `panel_columns`: `64`, `96` ou `128` colunas de LEDs.

## Executar e testar

```bash
cargo run
cargo test
```

### Teste via Python com `spider-lib`

O utilitário [`tools/test_tcp.py`](../tools/test_tcp.py) utiliza a biblioteca externa [`spider-lib`](https://github.com/jbarros-gfvc/spider-lib):

```bash
pip install git+https://github.com/jbarros-gfvc/spider-lib.git

python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 "Teste Spider"
python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 --duration 5 "Alerta"
python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 --relay on
python tools/test_tcp.py --host 127.0.0.1 --port 2101 --address 1 --out
```

## Limites atuais e pendências

- **Transferência de arquivo completo legado (`XmitFile`)**: comandos BCC `0x02` (`StartSending`), `0x80` (`SendChar`) e `0x04` (`StopSending`) ainda retornam `NAK`.
- **Memória persistente de programação residente**: ao receber `OutQuickMessage (0x83)`, o painel fica limpo em vez de retomar múltiplos slots gravados em memória não volátil.
- **Porta serial virtual**: para testes seriais na mesma máquina, utilize um par de portas COM virtuais (uma ponta no emulador, outra no controlador).
