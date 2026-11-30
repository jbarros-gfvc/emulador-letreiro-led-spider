"""Transportes TCP e serial para a biblioteca Spider."""

from __future__ import annotations

import socket
from typing import Protocol


class Transport(Protocol):
    def open(self) -> None: ...
    def close(self) -> None: ...
    def exchange(self, frame: bytes) -> bytes: ...


class TcpTransport:
    """Conexão TCP persistente como cliente do painel/controlador de rede."""

    def __init__(self, host: str, port: int, timeout: float = 3.0) -> None:
        if not host:
            raise ValueError("host não pode ficar vazio")
        if not 1 <= port <= 65535:
            raise ValueError("port deve estar entre 1 e 65535")
        if timeout <= 0:
            raise ValueError("timeout deve ser maior que zero")
        self.host = host
        self.port = port
        self.timeout = timeout
        self._socket: socket.socket | None = None

    def open(self) -> None:
        if self._socket is None:
            self._socket = socket.create_connection((self.host, self.port), timeout=self.timeout)
            self._socket.settimeout(self.timeout)

    def close(self) -> None:
        if self._socket is not None:
            self._socket.close()
            self._socket = None

    def exchange(self, frame: bytes) -> bytes:
        if self._socket is None:
            raise RuntimeError("transporte TCP não está conectado")
        self._socket.sendall(frame)
        return self._socket.recv(1)


class SerialTransport:
    """Porta serial; requer a dependência opcional pyserial."""

    def __init__(
        self,
        port: str,
        baudrate: int = 4800,
        bytesize: int = 8,
        parity: str = "N",
        stopbits: float = 1,
        timeout: float = 3.0,
    ) -> None:
        if not port:
            raise ValueError("port serial não pode ficar vazio")
        if baudrate <= 0:
            raise ValueError("baudrate deve ser maior que zero")
        if timeout <= 0:
            raise ValueError("timeout deve ser maior que zero")
        self.port = port
        self.baudrate = baudrate
        self.bytesize = bytesize
        self.parity = parity
        self.stopbits = stopbits
        self.timeout = timeout
        self._serial = None

    def open(self) -> None:
        if self._serial is not None:
            return
        try:
            import serial
        except ImportError as error:
            raise RuntimeError("serial requer pyserial; instale com pip install '.[serial]'") from error
        self._serial = serial.Serial(
            port=self.port,
            baudrate=self.baudrate,
            bytesize=self.bytesize,
            parity=self.parity,
            stopbits=self.stopbits,
            timeout=self.timeout,
            write_timeout=self.timeout,
        )

    def close(self) -> None:
        if self._serial is not None:
            self._serial.close()
            self._serial = None

    def exchange(self, frame: bytes) -> bytes:
        if self._serial is None:
            raise RuntimeError("porta serial não está aberta")
        self._serial.write(frame)
        return self._serial.read(1)
