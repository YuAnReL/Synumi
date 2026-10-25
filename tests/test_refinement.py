import unittest

from frontend.adapters.codex.refinement import refine_prompt, split_prompt


class RefinementTests(unittest.TestCase):
    def test_only_user_request_is_sent_to_the_model(self):
        prefix = "# Context from my IDE setup:\n\n## Active file: wrongs.py\n\n## My request:\n"
        def generate(instructions, draft, schema):
            self.assertEqual(draft, "Can you helps me?")
            self.assertNotIn("wrongs.py", draft)
            return {"refined_text": "Can you help me?"}
        result = refine_prompt(prefix + "  Can you helps me?\n", generate)
        self.assertEqual(result.original_text, "  Can you helps me?\n")
        self.assertEqual(result.refined_text, "  Can you help me?\n")
        self.assertEqual(result.refined_prompt, prefix + result.refined_text)

    def test_code_urls_and_paths_are_preserved_exactly(self):
        original = "Can you checks `user_name` in word_refiner.py and /mnt/d/project/file?\nhttps://example.com/docs\n```python\nprint('dont correct this')\n```\n"
        def generate(instructions, draft, schema):
            for literal in ("user_name", "hooks.word_refiner.py", "/mnt/d/project/file", "https://example.com", "print("):
                self.assertNotIn(literal, draft)
            return {"refined_text": draft.replace("checks", "check")}
        self.assertEqual(refine_prompt(original, generate).refined_text, original.replace("checks", "check"))

    def test_unclosed_or_longer_fenced_code_is_unchanged(self):
        for code in ("```py\nbad english", "~~~~js\nbad english\n~~~~~\n"):
            with self.subTest(code=code):
                original = "Please checks this.\n" + code
                result = refine_prompt(original, lambda instructions, draft, schema: {"refined_text": draft.replace("checks", "check")})
                self.assertEqual(result.refined_text, original.replace("checks", "check"))

    def test_dropped_duplicated_or_reordered_code_is_rejected(self):
        original = "Check `first` and `second`."
        for transform in (lambda draft: "Check this.", lambda draft: draft + draft, lambda draft: " ".join(reversed(draft.split()))):
            with self.subTest(transform=transform):
                with self.assertRaises(ValueError):
                    refine_prompt(original, lambda instructions, draft, schema: {"refined_text": transform(draft)})

    def test_invalid_empty_and_extra_model_output_is_rejected(self):
        for output in ({"refined_text": ""}, {"refined_text": 42}, {}, {"refined_text": "Hello", "answer": "extra"}, []):
            with self.subTest(output=output), self.assertRaises(ValueError):
                refine_prompt("Hello", lambda instructions, draft, schema: output)

    def test_plain_text_and_request_heading_inside_draft_are_not_mistaken_for_ide_context(self):
        prompt = "Please explain this:\n## My request:\nexample"
        self.assertEqual(split_prompt(prompt), ("", prompt))


if __name__ == "__main__":
    unittest.main()
