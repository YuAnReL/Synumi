"""Provider failures with safe user-facing messages."""


class RefinementError(Exception):
    """A model request failed; its raw logs must not leak into the chat hook."""

    def __init__(self, message, *, reason="model_request_failed"):
        super().__init__(message)
        self.reason = reason
