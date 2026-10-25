#!/usr/bin/env python3
"""Compatibility launcher for existing Codex hook registrations."""

from pathlib import Path
import sys

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from frontend.adapters.codex.word_refiner import cli, main

if __name__ == "__main__":
    cli()
