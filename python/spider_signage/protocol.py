"""Codificação do subconjunto de quadros Spider implementado."""

SOH = 0x01
STX = 0x02
ETX = 0x03
ACK = 0x06
NAK = 0x15
CMD_QUICK_MESSAGE = 0x82
CMD_OUT_QUICK_MESSAGE = 0x83
MAX_DATA_LENGTH = 240


def calculate_bcc(data: bytes) -> int:
    """Calcula o BCC: XOR por byte seguido de shift-left em 8 bits."""
    result = 0
    for byte in data:
        result = ((result ^ byte) << 1) & 0xFF
    return result


def build_frame(destination: int, command: int, data: bytes = b"") -> bytes:
    """Codifica SOH STX DEST CMD NCHAR DATA ETX BCC."""
    if not 1 <= destination <= 0x20:
        raise ValueError("destination deve estar entre 1 e 32")
    if not 0 <= command <= 0xFF:
        raise ValueError("command deve ser um byte")
    data = bytes(data)
    if len(data) > MAX_DATA_LENGTH:
        raise ValueError("NCHAR não pode passar de 240 bytes")

    body = bytes((STX, destination, command, len(data))) + data + bytes((ETX,))
    return bytes((SOH,)) + body + bytes((calculate_bcc(body),))


def encode_quick_message(message: str | bytes, repetitions: int = 0x30) -> bytes:
    """Codifica dados de QuickMessage; texto str usa Latin-1.

    O byte de repetição 0x30 representa apresentação permanente. Valores
    seguintes indicam aproximadamente um segundo adicional por incremento.
    Passe bytes para enviar diretamente caracteres/comandos Spider.
    """
    if not 0x30 <= repetitions <= 0xFF:
        raise ValueError("repetitions deve estar entre 0x30 e 0xFF")
    if isinstance(message, str):
        try:
            text = message.encode("latin-1")
        except UnicodeEncodeError as error:
            raise ValueError("texto str deve ser representável em Latin-1; use bytes para dados Spider") from error
    else:
        text = bytes(message)

    data = bytes((repetitions,)) + text
    if len(data) > MAX_DATA_LENGTH:
        raise ValueError("duração e mensagem juntas não podem passar de 240 bytes")
    return data
