"""Cliente Python para painéis eletrônicos Spider."""

from .client import InvalidResponse, NegativeAcknowledgment, SpiderClient, SpiderError
from .protocol import (
    ACK,
    CMD_OUT_QUICK_MESSAGE,
    CMD_QUICK_MESSAGE,
    MAX_DATA_LENGTH,
    NAK,
    build_frame,
    calculate_bcc,
    encode_quick_message,
)

__all__ = [
    "ACK",
    "CMD_OUT_QUICK_MESSAGE",
    "CMD_QUICK_MESSAGE",
    "InvalidResponse",
    "MAX_DATA_LENGTH",
    "NAK",
    "NegativeAcknowledgment",
    "SpiderClient",
    "SpiderError",
    "build_frame",
    "calculate_bcc",
    "encode_quick_message",
]
