#!/usr/bin/env python3
"""Atalho para a CLI da biblioteca spider-signage no checkout do repositório."""

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))

from spider_signage.cli import main


if __name__ == "__main__":
    raise SystemExit(main())
