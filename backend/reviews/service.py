"""Prepare and store suggestions independently of a coding client."""

from contextlib import closing
import sqlite3

from backend.refinement.core import refine_text


def prepare_refinement(prompt, database, message_id, settings_file, *, prompt_prefix=""):
    """Store the suggestion before review; never silently approve a failed edit."""
    from backend.providers import configured_generator, RefinementError
    original = prompt
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute("UPDATE messages SET refinement_status = 'pending' WHERE id = ?", (message_id,))
    try:
        generator = configured_generator(settings_file)
        result = refine_text(prompt, generator)
        review = {"status": "success", "original_text": original, "refined_text": result.refined_text}
        revised = prompt_prefix + result.refined_text
        status, error = "success", None
    except (RefinementError, ValueError, OSError):
        revised, status, error = None, "error", "Check Word Refiner's model settings and connection, then retry. You can also choose Send original."
        review = {"status": status, "original_text": original, "error": error}
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute(
                "UPDATE messages SET refined_prompt = ?, refinement_status = ?, refinement_error = ? WHERE id = ?",
                (revised, status, error, message_id),
            )
    return review
