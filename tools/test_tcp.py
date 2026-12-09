#!/usr/bin/env python3
"""Utilitário de teste TCP para o emulador/painel Spider usando a biblioteca spider-lib.

Instalação da dependência:
    pip install git+https://github.com/jbarros-gfvc/spider-lib.git
"""

from __future__ import annotations

import argparse
import sys

try:
    from spider_lib import SpiderClient
except ImportError:
    print(
        "Erro: biblioteca 'spider-lib' não encontrada.\n"
        "Instale com: pip install git+https://github.com/jbarros-gfvc/spider-lib.git",
        file=sys.stderr,
    )
    raise SystemExit(1)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Envia mensagens rápidas ou comandos ao painel/emulador Spider via TCP usando spider-lib."
    )
    parser.add_argument("--host", default="127.0.0.1", help="IP ou hostname do painel/emulador (padrão: 127.0.0.1)")
    parser.add_argument("--port", type=int, default=5000, help="Porta TCP do painel/emulador (padrão: 5000)")
    parser.add_argument("--address", type=int, default=1, help="Endereço do painel de 1 a 32 (padrão: 1)")
    parser.add_argument(
        "--duration",
        type=int,
        default=0,
        help="Duração em segundos (0 = permanente, 1..207 = temporizada; padrão: 0)",
    )
    parser.add_argument("--timeout", type=float, default=3.0, help="Timeout de socket em segundos (padrão: 3.0)")
    parser.add_argument("--out", action="store_true", help="Cancela a mensagem rápida ativa (CMD 0x83)")
    parser.add_argument(
        "--relay",
        choices=("on", "off"),
        default=None,
        help="Aciona ou desliga o relé/bip do painel",
    )
    parser.add_argument("message", nargs="?", help="Texto da mensagem rápida (CMD 0x82)")
    args = parser.parse_args(argv)

    if not args.out and args.relay is None and not args.message:
        parser.error("Informe uma mensagem, --out ou --relay.")
    return args


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    with SpiderClient.tcp(
        host=args.host,
        port=args.port,
        default_dest=args.address,
        timeout=args.timeout,
    ) as client:
        if args.out:
            ack = client.cancel_quick_message()
            print(f"OutQuickMessage ACK: {ack}")
            return 0 if ack else 1

        if args.relay is not None:
            ack = client.set_relay(args.relay == "on")
            print(f"Relay ({args.relay}) ACK: {ack}")
            return 0 if ack else 1

        ack = client.send_quick_message(args.message, duration_seconds=args.duration)
        print(f"QuickMessage ACK: {ack}")
        return 0 if ack else 1


if __name__ == "__main__":
    raise SystemExit(main())
