"""Resolve project resources independently of the process working directory."""

from pathlib import Path

PROJECT_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_DATABASE = PROJECT_ROOT / "data" / "messages.sqlite3"
SETTINGS_FILE = PROJECT_ROOT / "word-refiner-settings.json"
