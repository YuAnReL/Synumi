"""Transactional local draft history and review decisions."""

from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path
import sqlite3

from .debug_snapshot import save_debug_prompt


def capture_message(payload, database, review=False, settings_file=None):
    """Persist an exact draft and routing metadata in a transaction."""
    database = Path(database)
    database.parent.mkdir(parents=True, exist_ok=True)
    # Independent hook processes can arrive together from multiple conversations.
    # SQLite serializes their transactions; each submission keeps its own row.
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute("BEGIN IMMEDIATE")
            connection.execute(
                """CREATE TABLE IF NOT EXISTS messages (
                    id INTEGER PRIMARY KEY,
                    captured_at TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    turn_id TEXT NOT NULL,
                    cwd TEXT NOT NULL,
                    prompt TEXT NOT NULL,
                    review_decision TEXT NOT NULL DEFAULT 'captured',
                    reviewed_at TEXT,
                    refined_prompt TEXT,
                    refinement_status TEXT NOT NULL DEFAULT 'not_requested',
                    refinement_error TEXT
                )"""
            )
            # Upgrade databases created by the original capture-only version.
            columns = {row[1] for row in connection.execute("PRAGMA table_info(messages)")}
            if "review_decision" not in columns:
                connection.execute("ALTER TABLE messages ADD COLUMN review_decision TEXT NOT NULL DEFAULT 'captured'")
            if "reviewed_at" not in columns:
                connection.execute("ALTER TABLE messages ADD COLUMN reviewed_at TEXT")
            for name, definition in (
                ("refined_prompt", "TEXT"),
                ("refinement_status", "TEXT NOT NULL DEFAULT 'not_requested'"),
                ("refinement_error", "TEXT"),
            ):
                if name not in columns:
                    connection.execute(f"ALTER TABLE messages ADD COLUMN {name} {definition}")
            cursor = connection.execute(
                """INSERT INTO messages
                    (captured_at, session_id, turn_id, cwd, prompt, review_decision)
                    VALUES (?, ?, ?, ?, ?, ?)""",
                (
                    datetime.now(timezone.utc).isoformat(),
                    payload["session_id"],
                    payload["turn_id"],
                    payload["cwd"],
                    payload["prompt"],
                    "pending" if review else "captured",
                ),
            )
            message_id = cursor.lastrowid
    save_debug_prompt(database, "original", payload["prompt"], settings_file)
    return message_id



def record_review(database, message_id, decision):
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute(
                "UPDATE messages SET review_decision = ?, reviewed_at = ? WHERE id = ?",
                (decision, datetime.now(timezone.utc).isoformat(), message_id),
            )



def read_messages(database, limit=20, session_id=None):
    """Return the latest messages in capture order without creating a database."""
    database = Path(database)
    if not database.exists():
        return []
    query = "SELECT * FROM messages"
    parameters = []
    if session_id is not None:
        query += " WHERE session_id = ?"
        parameters.append(session_id)
    query += " ORDER BY id DESC LIMIT ?"
    parameters.append(limit)
    with closing(sqlite3.connect(database.resolve().as_uri() + "?mode=ro", uri=True)) as connection:
        connection.row_factory = sqlite3.Row
        rows = connection.execute(query, parameters).fetchall()
    return [dict(row) for row in reversed(rows)]
