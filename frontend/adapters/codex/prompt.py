"""Extract user text from the Codex VS Code IDE envelope."""


def split_prompt(prompt):
    """Keep the extension's IDE wrapper out of the editing request."""
    marker = "\n## My request:\n"
    if prompt.startswith("# Context from my IDE setup:") and marker in prompt:
        prefix, _, body = prompt.partition(marker)
        return prefix + marker, body
    return "", prompt
