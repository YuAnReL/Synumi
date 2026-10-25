"""Shared review contract metadata for Python and JavaScript integrations."""

import json
from pathlib import Path

REVIEW_PROTOCOL = json.loads((Path(__file__).parent / "review-protocol.json").read_text(encoding="utf-8"))
REVIEW_PROTOCOL_VERSION = REVIEW_PROTOCOL["x-protocol-version"]
