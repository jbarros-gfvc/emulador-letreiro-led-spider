# spider-signage

Biblioteca Python para enviar comandos Spider `QuickMessage` e `OutQuickMessage` por TCP ou serial.

Instalação para TCP:

```bash
python -m pip install .
```

Para usar porta serial, instale a dependência opcional:

```bash
python -m pip install ".[serial]"
```

Exemplo TCP:

```python
from spider_signage import SpiderClient

with SpiderClient.tcp("192.168.1.50", port=5000, address=1) as painel:
    painel.quick_message("Teste Spider")
    painel.out_quick_message()
```

Exemplo serial (manual: 4800 baud, 8N1):

```python
from spider_signage import SpiderClient

with SpiderClient.serial("COM3", address=1) as painel:
    painel.quick_message("Teste pela serial")
```

Veja `docs/` no repositório para protocolo, exceções e limitações conhecidas.

API principal:

- `SpiderClient.tcp(host, port, address=1, timeout=3.0, retries=1)` abre TCP como cliente.
- `SpiderClient.serial(port, address=1, baudrate=4800, bytesize=8, parity="N", stopbits=1)` abre serial; requer o extra `serial`.
- `quick_message(texto, repetitions=0x30)` envia `CMD 82h` e aguarda `ACK`.
- `out_quick_message()` envia `CMD 83h` e aguarda `ACK`.
- `send_command(command, data=b"")` envia comando de baixo nível e verifica `ACK`/`NAK`.

O cliente reenvia uma vez após `NAK` por padrão, conforme o manual. Ajuste `retries` ao criar o cliente; `retries=0` desativa reenvios.

`NegativeAcknowledgment` indica resposta `NAK`; `InvalidResponse` indica fechamento sem resposta ou byte de resposta inesperado. Erros do sistema de sockets/porta serial são propagados como `OSError` ou erros de `pyserial`.
