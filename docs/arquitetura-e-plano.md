# Emulador de letreiro Spider

## Objetivo

Emular o comportamento do painel Spider como um dispositivo. Um programa externo conecta-se ao emulador pela interface serial ou TCP/IP e envia quadros do protocolo Spider. O emulador interpreta os comandos e apresenta a mensagem no letreiro virtual.

A interface do emulador oferece configuração e diagnóstico do dispositivo: modo de comunicação, parâmetros de conexão, endereço do painel e estado da conexão. Ela não será o editor usado para enviar mensagens; o envio virá de um software controlador externo, como ocorreria com o equipamento.

## Referência consultada

Fonte: `manual-letreiro-spider.pdf`, Manual do Usuário, especialmente páginas 4–6 e 19–26.

O manual descreve comunicação serial RS-232/RS-485 e TCP/IP. Para serial, informa 4.800 baud, 8 bits de dados, 1 stop bit e sem paridade (8N1). A seção TCP/IP remete a outro documento de configuração, ausente em `docs/`; portanto, endereço/porta, papel de cliente ou servidor e detalhes de conexão ainda precisam ser confirmados.

### Protocolo serial documentado

Quadro:

```text
SOH STX DEST CMD NCHAR DADOS ETX BCC
```

- `SOH = 0x01`: inicia comunicação; o BCC começa a partir de `STX`.
- `STX = 0x02`: início do conteúdo usado no cálculo do BCC.
- `DEST`: endereço de painel, de `0x01` a `0x20` (1 a 32).
- `CMD`: comando.
- `NCHAR`: quantidade de bytes no bloco de dados, limitada a 240.
- `ETX = 0x03`: fim do conteúdo usado no cálculo do BCC.
- `BCC`: verificação calculada de `STX` até `ETX`, inclusive. Para cada byte: XOR com o acumulador e deslocamento à esquerda de um bit, mantendo o resultado em 8 bits. O manual traz exemplos nas páginas 26.
- Resposta: `ACK = 0x06` para quadro aceito; `NAK = 0x15` para quadro rejeitado. O transmissor deve reenviar após `NAK`.

Comandos identificados:

- `0x82` (`QuickMessage`): substitui temporariamente a programação ativa por uma mensagem rápida. O primeiro byte dos dados define repetições/duração; `0x30` representa apresentação permanente. O quadro segue o limite de 240 bytes.
- `0x83` (`OutQuickMessage`): encerra a mensagem rápida e retoma a programação original; `NCHAR = 0`.
- `0x02` (`StartSending`): interrompe a apresentação e prepara recepção de programação completa; `NCHAR = 0`.
- `0x80` (`SendChar`): envia fragmentos do arquivo de comunicação.
- `0x04` (`StopSending`): conclui a transferência e inicia a programação recebida; `NCHAR = 0`.

O modo de programação completa usa arquivo binário com mensagens, gráficos, sequências e temporizadores. O manual descreve estruturas, ponteiros e limites. A implementação atual cobre `QuickMessage`, resposta `ACK`/`NAK` e encerramento via `OutQuickMessage`; transferência completa segue pendente.

### Limites do equipamento que orientam a simulação

O manual cita até 99 mensagens, 44 gráficos, 10 sequências/temporizadores e 60 KB de memória. Mensagens podem conter comandos de exibição, velocidade, efeitos, caracteres, acentos, cores e gráficos. Esses recursos serão implementados gradualmente conforme os comandos recebidos e as dimensões de painel selecionadas para a simulação.

## Desenho proposto

- Aplicação desktop em Rust, com uma janela contendo o letreiro virtual, configuração de conexão e estado/registro de comunicação.
- Camada de transporte separada: serial e TCP/IP. Cada transporte fornece bytes ao mesmo decodificador de quadros.
- Decodificador independente da interface: acumula bytes, valida estrutura, tamanho e BCC, interpreta endereço/comando e produz resposta `ACK`/`NAK`.
- Modelo do painel independente: mantém programação atual, mensagem rápida ativa e estado visual.
- Renderização do letreiro: matriz de LEDs monocromática ou RGY, conforme configuração do modelo. Efeitos e comandos especiais entram em incrementos posteriores.
- Persistência local das configurações do emulador, sem armazenar mensagens de forma implícita.

Bibliotecas usadas: `eframe/egui` para a janela, `serialport` para portas seriais e `serde`/`serde_json` para persistir configuração. A rede TCP usa `std::net`.

## Implementado

- Janela desktop com matriz visual de 64 × 16 LEDs, fonte bitmap simplificada, rolagem e seleção de cor.
- Endereço de painel configurável (1–32).
- Serial configurável: porta, baud, bits de dados, paridade e bits de parada. Valor inicial 4800 8N1, conforme manual. Listagem das portas seriais disponíveis.
- TCP configurável como **listener**: IP local e porta. Valor inicial `0.0.0.0:5000`; ambos editáveis. Porta 5000 é escolha do emulador, não informação do manual.
- Parser incremental de bytes; aceita quadros fragmentados ou concatenados, verifica delimitadores, `NCHAR`, destino e BCC.
- Respostas de um byte `ACK`/`NAK` e registro de estado e quadros na interface.
- `QuickMessage (0x82)`: exibe ASCII e bytes imprimíveis Latin-1. Primeiro byte define duração; `0x30` é permanente e os valores seguintes são simulados em segundos aproximados.
- `OutQuickMessage (0x83)`: encerra a mensagem rápida e limpa o painel.
- Configuração salva em `spider-emulator.json` no diretório de execução. O salvamento ocorre pelo botão ou ao iniciar o transporte.

### Arquivos do código

- `src/main.rs`: inicializa a janela desktop.
- `src/app.rs`: interface, configuração, persistência, matriz de LEDs e fonte bitmap.
- `src/protocol.rs`: parser incremental, BCC e decodificação básica de `QuickMessage`.
- `src/transport.rs`: leitura serial/TCP, validação do destino, aplicação dos comandos e resposta.

### Configuração persistida

O arquivo é JSON, relativo ao diretório atual do processo. Exemplo padrão:

```json
{
  "transport": "Serial",
  "panel_address": 1,
  "serial_port": "COM1",
  "baud_rate": 4800,
  "data_bits": "Eight",
  "parity": "None",
  "stop_bits": "One",
  "tcp_bind_ip": "0.0.0.0",
  "tcp_port": 5000,
  "panel_color": "Âmbar"
}
```

O painel recebe um fluxo de bytes por vez. O parser sincroniza em `SOH`, aguarda o tamanho declarado em `NCHAR`, valida `ETX` e BCC, confere o endereço e então aceita somente `0x82` ou `0x83`. Uma leitura pode conter parte de um quadro ou vários quadros. Cada resultado gera um byte `ACK` (`06h`) ou `NAK` (`15h`) no mesmo transporte.

## Limites atuais

- A topologia TCP como listener é uma escolha prática do emulador, pois o manual não informa se o painel real atua como cliente ou servidor, nem informa porta. A conexão precisa coincidir com o software controlador.
- O protocolo descrito não permite selecionar um nome de porta virtual a criar. Para testar serial no mesmo computador, criar um par de portas seriais virtuais (uma ponta no emulador, a outra no controlador).
- Só `0x82` e `0x83` são executados. Comandos de programação completa (`StartSending`, `SendChar`, `StopSending`) e quaisquer outros recebem `NAK`.
- Não há programação persistida no painel para retomar após `OutQuickMessage`; o painel fica sem mensagem. Sequências, temporizadores, gráficos e memória de programa ainda não foram implementados.
- A apresentação dos bytes de texto é aproximada: a fonte bitmap cobre letras latinas básicas e dígitos; caracteres de acento Spider, fontes selecionáveis, comandos de cor/efeito e gráficos não são renderizados segundo o hardware. A seleção `RGB` usa uma cor única aproximada, não reproduz os mapas de cor RGY do painel.
- As configurações seriais adicionais podem divergir do equipamento; usar os valores informados pelo manual para compatibilidade (`4800`, `8`, `Nenhuma`, `1`).
- A duração é simulada localmente; tempos exatos dependem do controlador/painel. `0x30` mantém a mensagem até `0x83` ou nova mensagem.

## Executar

```sh
cargo run
```

Na interface, selecione Serial ou TCP/IP, ajuste o endereço do painel e os parâmetros de conexão e clique **Iniciar emulador**. Configure o software controlador para se conectar à porta serial escolhida ou ao IP/porta de escuta. O modo TCP só funciona se o controlador suportar a conexão de entrada configurada.

### Biblioteca Python para controlador

O pacote em `python/` transforma o script TCP em uma API reutilizável. Instalar no ambiente de desenvolvimento:

```sh
python -m pip install -e ./python
```

Para usar serial, instalar o extra que inclui `pyserial`:

```sh
python -m pip install -e "./python[serial]"
```

Exemplo TCP, mantendo a conexão aberta durante as operações:

```python
from spider_signage import SpiderClient

with SpiderClient.tcp("192.168.1.50", port=5000, address=1) as painel:
    painel.quick_message("Teste Spider")
    painel.out_quick_message()
```

Exemplo serial (padrão do manual: 4800 baud, 8N1):

```python
from spider_signage import SpiderClient

with SpiderClient.serial("COM3", address=1) as painel:
    painel.quick_message("Teste pela serial")
```

`quick_message(texto, repetitions=0x30)` envia `CMD 82h`; `0x30` mantém a mensagem permanentemente. `out_quick_message()` envia `CMD 83h`. Texto `str` vira Latin-1; passe `bytes` para enviar bytes/comandos Spider sem conversão. O limite completo do bloco é 240 bytes, incluindo o byte de duração. O pacote aceita somente esses dois comandos de alto nível neste momento.

`NegativeAcknowledgment` sinaliza `NAK` após os reenvios; o cliente reenvia uma vez por padrão, conforme o manual. `InvalidResponse` sinaliza resposta ausente ou inesperada. Erros de conexão/porta são propagados ao chamador. O cliente mantém uma conexão TCP persistente enquanto o context manager estiver aberto. O parâmetro `retries` ajusta os reenvios (`0` desativa).

O utilitário [`tools/test_tcp.py`](../tools/test_tcp.py) agora é um atalho para a CLI da biblioteca; mantém os mesmos parâmetros:

```sh
python tools/test_tcp.py --host 127.0.0.1 --port 5000 --address 1 "Teste Spider"
python tools/test_tcp.py --host 127.0.0.1 --port 5000 --address 1 --out
```

O emulador funciona como listener TCP. `SpiderClient.tcp` funciona como cliente TCP; para o painel real, configure host/porta conforme a rede e o modo de conexão suportados pelo equipamento. O manual presente não especifica esses parâmetros.

## Plano restante

1. Confirmar o documento complementar de configuração TCP/IP (papel da conexão e porta).
2. Validar os quadros com o software controlador e, se possível, com painel/adaptador real.
3. Implementar o alfabeto Spider, comandos de tela, cores e efeitos conforme tabelas do manual.
4. Implementar a transferência do arquivo completo (`XmitFile`) para sequências, temporizadores, gráficos e programação residente.

## Critérios funcionais do primeiro incremento

As funcionalidades do MVP foram implementadas no recorte descrito acima. A compatibilidade com o controlador e a rede do painel precisa de validação no ambiente de uso.

## Pendências para ampliar fidelidade

1. Configuração TCP/IP do equipamento Spider: modo de conexão, porta padrão e formato de endereçamento. O manual aponta um documento separado que não está no repositório.
2. Modelo/dimensões do painel real a emular com precisão e se o objetivo inclui programação completa via `XmitFile`.

