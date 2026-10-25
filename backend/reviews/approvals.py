"""Single-use approvals bound to exact text, session, and workspace."""

from contextlib import closing
from pathlib import Path
import sqlite3
import time


def create_approval(database, message_id, session_id, cwd, text):
    with closing(sqlite3.connect(database, timeout=1)) as connection:
        with connection:
            connection.execute("CREATE TABLE IF NOT EXISTS direct_approvals (message_id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, cwd TEXT NOT NULL, text TEXT NOT NULL, expires_at REAL NOT NULL)")
            connection.execute("DELETE FROM direct_approvals WHERE expires_at < ?", (time.time(),))
            connection.execute("INSERT INTO direct_approvals VALUES (?, ?, ?, ?, ?)", (message_id, session_id, str(Path(cwd).resolve()), text, time.time() + 120))



def consume_approval(payload, database):
    """An approval permits exactly the selected text once, in its own thread."""
    if not all(isinstance(payload.get(field), str) for field in ("prompt", "cwd", "session_id", "turn_id")):
        return False
    try:
        # Checking background traffic must not create an empty capture database.
        with closing(sqlite3.connect(Path(database).resolve().as_uri() + "?mode=rw", uri=True, timeout=1)) as connection:
            with connection:
                connection.execute("BEGIN IMMEDIATE")
                row = connection.execute(
                    "SELECT message_id FROM direct_approvals WHERE session_id = ? AND cwd = ? AND text = ? AND expires_at >= ? ORDER BY message_id LIMIT 1",
                    (payload["session_id"], str(Path(payload["cwd"]).resolve()), payload["prompt"], time.time()),
                ).fetchone()
                if row is None:
                    return False
                connection.execute("DELETE FROM direct_approvals WHERE message_id = ?", row)
                connection.execute("UPDATE messages SET turn_id = ? WHERE id = ?", (payload["turn_id"], row[0]))
                return True
    except sqlite3.OperationalError:
        return False
