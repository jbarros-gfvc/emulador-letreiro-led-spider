"""API de alto nível para controlar um painel Spider."""

from __future__ import annotations

from . import protocol
from .transports import SerialTransport, TcpTransport, Transport


class SpiderError(Exception):
    """Erro de comunicação ou resposta do painel."""


class NegativeAcknowledgment(SpiderError):
    """O painel rejeitou o quadro e respondeu NAK."""

    def __init__(self, command: int) -> None:
        self.command = command
        super().__init__(f"painel respondeu NAK para o comando 0x{command:02X}")


class InvalidResponse(SpiderError):
    """Resposta ausente ou diferente de ACK/NAK."""


class SpiderClient:
    """Cliente com conexão serial ou TCP persistente.

    Use como context manager para abrir/fechar automaticamente. Métodos de
    envio também conectam automaticamente na primeira chamada.
    """

    def __init__(self, transport: Transport, address: int = 1, retries: int = 1) -> None:
        if not 1 <= address <= 0x20:
            raise ValueError("address deve estar entre 1 e 32")
        if retries < 0:
            raise ValueError("retries não pode ser negativo")
        self.transport = transport
        self.address = address
        self.retries = retries
        self.last_frame: bytes | None = None

    @classmethod
    def tcp(
        cls, host: str, port: int, address: int = 1, timeout: float = 3.0, retries: int = 1
    ) -> SpiderClient:
        return cls(TcpTransport(host, port, timeout), address, retries)

    @classmethod
    def serial(
        cls,
        port: str,
        address: int = 1,
        baudrate: int = 4800,
        bytesize: int = 8,
        parity: str = "N",
        stopbits: float = 1,
        timeout: float = 3.0,
        retries: int = 1,
    ) -> SpiderClient:
        return cls(SerialTransport(port, baudrate, bytesize, parity, stopbits, timeout), address, retries)

    def connect(self) -> SpiderClient:
        self.transport.open()
        return self

    def close(self) -> None:
        self.transport.close()

    def __enter__(self) -> SpiderClient:
        return self.connect()

    def __exit__(self, _exc_type, _exc_value, _traceback) -> None:
        self.close()

    def send_command(self, command: int, data: bytes = b"") -> bytes:
        frame = protocol.build_frame(self.address, command, data)
        self.connect()
        self.last_frame = frame
        for attempt in range(self.retries + 1):
            response = self.transport.exchange(frame)
            if response == bytes((protocol.ACK,)):
                return response
            if response == bytes((protocol.NAK,)):
                if attempt < self.retries:
                    continue
                raise NegativeAcknowledgment(command)
            if not response:
                raise InvalidResponse("conexão encerrada sem resposta ACK/NAK")
            raise InvalidResponse(f"resposta inesperada: {response.hex(' ').upper()}")
        raise NegativeAcknowledgment(command)

    def quick_message(self, message: str | bytes, repetitions: int = 0x30) -> bytes:
        """Envia CMD 82h; texto str usa Latin-1, bytes são transmitidos sem conversão."""
        data = protocol.encode_quick_message(message, repetitions)
        return self.send_command(protocol.CMD_QUICK_MESSAGE, data)

    def out_quick_message(self) -> bytes:
        """Envia CMD 83h e solicita retorno à programação residente do painel."""
        return self.send_command(protocol.CMD_OUT_QUICK_MESSAGE)
