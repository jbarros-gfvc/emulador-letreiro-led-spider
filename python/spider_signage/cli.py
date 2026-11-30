"""CLI de diagnóstico TCP baseada na biblioteca Spider."""

import argparse
import sys

from .client import NegativeAcknowledgment, SpiderClient, SpiderError


def parse_byte(value: str) -> int:
    try:
        number = int(value, 0)
    except ValueError as error:
        raise argparse.ArgumentTypeError("use decimal ou hexadecimal, como 48 ou 0x30") from error
    if not 0 <= number <= 0xFF:
        raise argparse.ArgumentTypeError("o valor precisa ficar entre 0 e 255")
    return number


def main() -> int:
    parser = argparse.ArgumentParser(description="Envia comandos Spider ao painel/emulador por TCP.")
    parser.add_argument("message", nargs="?", default="Teste TCP/IP Spider", help="texto Latin-1 para QuickMessage")
    parser.add_argument("--host", default="127.0.0.1", help="IP do painel ou emulador")
    parser.add_argument("--port", type=int, default=5000, help="porta TCP configurada")
    parser.add_argument("--address", type=int, default=1, help="endereço do painel (1–32)")
    parser.add_argument("--repeat", type=parse_byte, default=0x30, help="0x30 permanente; cada valor seguinte ≈ 1 s")
    parser.add_argument("--out", action="store_true", help="encerrar QuickMessage com CMD 83h")
    parser.add_argument("--timeout", type=float, default=3.0, help="timeout em segundos")
    args = parser.parse_args()

    if not 1 <= args.port <= 65535:
        parser.error("--port precisa ficar entre 1 e 65535")
    if not 1 <= args.address <= 32:
        parser.error("--address precisa ficar entre 1 e 32")
    if not 0x30 <= args.repeat <= 0xFF:
        parser.error("--repeat precisa ficar entre 0x30 e 0xFF")
    if args.timeout <= 0:
        parser.error("--timeout precisa ser maior que zero")

    client = SpiderClient.tcp(args.host, args.port, args.address, args.timeout)
    try:
        with client:
            if args.out:
                client.out_quick_message()
            else:
                client.quick_message(args.message, args.repeat)
    except NegativeAcknowledgment as error:
        print(f"Resposta: NAK ({error})", file=sys.stderr)
        if client.last_frame:
            print(f"Quadro enviado: {client.last_frame.hex(' ').upper()}")
        return 1
    except (OSError, SpiderError, ValueError) as error:
        print(f"Falha no envio TCP: {error}", file=sys.stderr)
        return 1

    print(f"Quadro enviado: {client.last_frame.hex(' ').upper() if client.last_frame else '(nenhum)'}")
    print("Resposta: ACK (quadro aceito)")
    return 0
