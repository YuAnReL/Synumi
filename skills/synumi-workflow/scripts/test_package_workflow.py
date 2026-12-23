import io
import json
import shutil
import tempfile
import unittest
import zipfile
from pathlib import Path

from package_workflow import create_package


class ScriptedInputPackageTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / "scripts").mkdir()
        (self.root / "scripts/input.js").write_text(
            "async function run(input) { return {status:'ready',data:(await input.read('source')).data}; }",
            encoding="utf-8",
        )
        self.definition = {
            "version": 5,
            "name": "Image input",
            "nodes": [
                {
                    "id": "input", "type": "input", "name": "Image",
                    "script": "scripts/input.js", "sources": {"source": "file"},
                    "modalities": ["image"], "requires": ["image"],
                },
                {"id": "format", "type": "program", "name": "Format", "script": "scripts/format.js"},
                {"id": "output", "type": "output", "name": "Output", "action": "show"},
            ],
            "routes": [{"from": "input", "to": "format"}, {"from": "format", "to": "output"}],
            "wires": [
                {"from": "input", "to": "format", "field": "vision"},
                {"from": "format", "to": "output", "field": "text"},
            ],
        }
        (self.root / "scripts/format.js").write_text(
            "function run(input) { return {text: input.vision.path}; }", encoding="utf-8",
        )

    def package(self):
        (self.root / "workflow.json").write_text(json.dumps(self.definition), encoding="utf-8")
        with zipfile.ZipFile(io.BytesIO(create_package(self.root))) as archive:
            return set(archive.namelist())

    def test_packs_scripted_input_and_ignores_local_bindings(self):
        (self.root / "input-entries.json").write_text('{"local_file":"/tmp/example.png"}', encoding="utf-8")
        self.assertEqual(self.package(), {"workflow.json", "scripts/input.js", "scripts/format.js"})

    def test_packs_scripted_input_with_locked_program_dependencies(self):
        assets = Path(__file__).resolve().parents[1] / "assets" / "statistics"
        shutil.copytree(assets / "dependencies", self.root / "dependencies")
        self.assertIn("dependencies/package-lock.json", self.package())

    def test_rejects_nonportable_bindings_and_missing_script(self):
        self.definition["nodes"][0]["sources"]["source"] = {"path": "/tmp/example.png"}
        with self.assertRaisesRegex(ValueError, "entry aliases and types"):
            self.package()
        self.definition["nodes"][0]["sources"]["source"] = "file"
        (self.root / "scripts/input.js").unlink()
        with self.assertRaisesRegex(ValueError, "input.js must be a file"):
            self.package()

    def test_microphone_source_requires_audio(self):
        node = self.definition["nodes"][0]
        node["sources"]["source"] = "microphone"
        with self.assertRaisesRegex(ValueError, "requires the audio"):
            self.package()
        node.update(modalities=["audio"], requires=["audio"])
        self.definition["wires"][0]["field"] = "audio"
        self.assertIn("scripts/input.js", self.package())

    def test_document_uses_file_as_source_only(self):
        self.definition["version"] = 8
        source = self.definition["nodes"][0]
        source.update(modalities=["document", "text"], requires=["document"])
        self.definition["wires"][0]["field"] = "text"
        self.assertIn("scripts/input.js", self.package())
        self.definition["wires"][0]["field"] = "document"
        with self.assertRaisesRegex(ValueError, "from Input to a document LLM"):
            self.package()
        self.definition["wires"][0]["field"] = "text"
        source["sources"]["source"] = "clipboard"
        with self.assertRaisesRegex(ValueError, "requires a file entry"):
            self.package()
        source["sources"]["source"] = "file"
        source.update(modalities=["file"], requires=["file"])
        with self.assertRaisesRegex(ValueError, "version 7 Input"):
            self.package()

    def test_document_llm_package_and_invalid_document_routes(self):
        example = Path(__file__).resolve().parents[1] / "assets" / "document-llm"
        with zipfile.ZipFile(io.BytesIO(create_package(example))) as archive:
            self.definition = json.loads(archive.read("workflow.json"))
            self.assertEqual(set(archive.namelist()), {"workflow.json", "scripts/input.js"})
        (self.root / "scripts/format.js").unlink()
        wire = self.definition["wires"].pop(0)
        with self.assertRaisesRegex(ValueError, "Missing document wire"):
            self.package()
        self.definition["wires"].extend([wire, wire])
        with self.assertRaisesRegex(ValueError, "flow once"):
            self.package()
        self.definition["wires"].pop()
        self.definition["routes"].pop(0)
        with self.assertRaisesRegex(ValueError, "unreachable"):
            self.package()

    def test_branch_cannot_use_document_inside_a_condition(self):
        self.definition["nodes"].append({
            "id": "check", "type": "branch", "cases": [
                {"when": {"op": "not", "condition": {"op": "present", "field": "document"}}}
            ]
        })
        with self.assertRaisesRegex(ValueError, "cannot inspect document"):
            self.package()

    def test_interactive_package_keeps_fields_and_optional_check(self):
        self.definition["version"] = 6
        self.definition["nodes"][0] = {
            "id": "input", "type": "input", "name": "Image", "mode": "interactive",
            "modalities": ["image"], "fields": [{
                "modality": "image", "label": "Reference", "required": True, "methods": ["file", "paste", "screenshot"],
            }],
        }
        self.assertEqual(self.package(), {"workflow.json", "scripts/format.js"})
        self.definition["nodes"][0]["script"] = "scripts/input.js"
        self.assertEqual(self.package(), {"workflow.json", "scripts/input.js", "scripts/format.js"})
        self.definition["nodes"][0]["fields"][0]["path"] = "/tmp/local.png"
        with self.assertRaisesRegex(ValueError, "unsupported properties"):
            self.package()

    def test_screenshot_package_keeps_capture_distinct_from_entry_reads(self):
        example = Path(__file__).resolve().parents[1] / "assets" / "screenshot"
        with zipfile.ZipFile(io.BytesIO(create_package(example))) as archive:
            workflow = json.loads(archive.read("workflow.json"))
            self.assertEqual(workflow["nodes"][0]["fields"][0]["methods"], ["file", "paste", "screenshot"])
            self.assertEqual(set(archive.namelist()), {"workflow.json", "scripts/input.js"})
        self.definition["nodes"][0]["sources"] = {"capture": "screenshot"}
        with self.assertRaisesRegex(ValueError, "entry aliases"):
            self.package()
        self.definition["version"] = 6
        self.definition["nodes"][0] = workflow["nodes"][0]
        image = self.definition["nodes"][0]["fields"][0]
        image["methods"] = ["screenshot"]
        self.package()
        with zipfile.ZipFile(io.BytesIO(create_package(self.root))) as archive:
            packaged = json.loads(archive.read("workflow.json"))
            self.assertEqual(packaged["nodes"][0]["fields"][0]["methods"], ["file", "paste", "screenshot"])
        image["methods"] = ["file", "file"]
        with self.assertRaisesRegex(ValueError, "methods"):
            self.package()
        del image["methods"]
        self.package()
        self.definition["nodes"][0]["fields"][1]["methods"] = ["screenshot"]
        with self.assertRaisesRegex(ValueError, "methods"):
            self.package()

    def test_form_controls_cannot_collide_or_use_attachment_only_modalities(self):
        self.definition["version"] = 6
        source = self.definition["nodes"][0] = {
            "id": "input", "name": "Upload", "type": "input", "mode": "interactive",
        }
        for modes in (["image", "video"], ["document"], ["file"]):
            with self.subTest(modes=modes):
                source["modalities"] = modes
                source["fields"] = [
                    {"modality": mode, "label": mode, "required": True, "methods": ["file"]}
                    for mode in modes
                ]
                with self.assertRaises(ValueError):
                    self.package()


if __name__ == "__main__":
    unittest.main()
