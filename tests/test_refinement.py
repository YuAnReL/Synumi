import unittest

from backend.refinement.core import refine_text


class RefinementTests(unittest.TestCase):
    def test_code_urls_and_paths_are_preserved_exactly(self):
        original = "Can you checks `user_name` in example.py and /mnt/d/project/file?\nhttps://example.com/docs\n```python\nprint('dont correct this')\n```\n"
        def generate(instructions, draft, schema):
            for literal in ("user_name", "example.py", "/mnt/d/project/file", "https://example.com", "print("):
                self.assertNotIn(literal, draft)
            return {"refined_text": draft.replace("checks", "check")}
        self.assertEqual(refine_text(original, generate).refined_text, original.replace("checks", "check"))

    def test_unclosed_or_longer_fenced_code_is_unchanged(self):
        for code in ("```py\nbad english", "~~~~js\nbad english\n~~~~~\n"):
            with self.subTest(code=code):
                original = "Please checks this.\n" + code
                result = refine_text(original, lambda instructions, draft, schema: {"refined_text": draft.replace("checks", "check")})
                self.assertEqual(result.refined_text, original.replace("checks", "check"))

    def test_dropped_duplicated_or_reordered_code_is_rejected(self):
        original = "Check `first` and `second`."
        for transform in (lambda draft: "Check this.", lambda draft: draft + draft, lambda draft: " ".join(reversed(draft.split()))):
            with self.subTest(transform=transform):
                with self.assertRaises(ValueError):
                    refine_text(original, lambda instructions, draft, schema: {"refined_text": transform(draft)})

    def test_invalid_empty_and_extra_model_output_is_rejected(self):
        for output in ({"refined_text": ""}, {"refined_text": 42}, {}, {"refined_text": "Hello", "answer": "extra"}, []):
            with self.subTest(output=output), self.assertRaises(ValueError):
                refine_text("Hello", lambda instructions, draft, schema: output)

    def test_request_heading_inside_draft_stays_in_the_text(self):
        original = "Please explains this:\n## My request:\nexample"
        def generate(instructions, draft, schema):
            self.assertEqual(draft, original)
            return {"refined_text": draft.replace("explains", "explain")}
        self.assertEqual(refine_text(original, generate).refined_text, original.replace("explains", "explain"))


if __name__ == "__main__":
    unittest.main()
