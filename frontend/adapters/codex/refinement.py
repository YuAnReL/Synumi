"""Map Codex's wrapped prompt to the shared editing service."""

from backend.refinement.core import Refinement, refine_text
from backend.reviews.service import prepare_refinement as prepare_text_refinement
from .prompt import split_prompt


def refine_prompt(prompt, generate):
    prefix, body = split_prompt(prompt)
    result = refine_text(body, generate)
    return Refinement(result.original_text, result.refined_text, prefix + result.refined_text)


def prepare_refinement(prompt, database, message_id, settings_file, include_ide_context=True):
    prefix, body = split_prompt(prompt)
    return prepare_text_refinement(
        body, database, message_id, settings_file,
        prompt_prefix=prefix if include_ide_context else "",
    )
