#!/usr/bin/env python3
"""Package a Synumi workflow directory without executing its scripts."""

from __future__ import annotations

import argparse
import io
import json
import re
import zipfile
from pathlib import Path

MAX_DEFINITION = 1024 * 1024
MAX_SCRIPT = 64 * 1024
MAX_PACKAGE = 8 * 1024 * 1024
MAX_MANIFEST = 64 * 1024
MAX_LOCK = 512 * 1024
SCRIPT_PATH = re.compile(r"scripts/[a-zA-Z0-9_-]{1,64}\.js")
IDENTIFIER = re.compile(r"[a-zA-Z0-9_-]{1,64}")
CAPABILITIES = json.loads(
    (Path(__file__).resolve().parents[1] / "references/input-capabilities.json").read_text(encoding="utf-8")
)
ENTRY_TYPES = tuple(entry["kind"] for entry in CAPABILITIES["entries"])
FORMS = {form["modality"]: form for form in CAPABILITIES["forms"]}
MODALITIES = tuple(mode for mode, form in FORMS.items() if "attachment_version" not in form)
ATTACHMENTS = {form["attachment_version"]: mode for mode, form in FORMS.items() if "attachment_version" in form}


def distinct_fields(modes: list[str]) -> bool:
    return len({FORMS[mode]["field"] for mode in modes}) == len(modes)


def check_document_conditions(value):
    if isinstance(value, dict):
        if value.get("op") == "present" and value.get("field") == "document":
            raise ValueError("Branch conditions cannot inspect document")
        for child in value.values():
            check_document_conditions(child)
    elif isinstance(value, list):
        for child in value:
            check_document_conditions(child)


def input_script(node: dict, version: int = 5) -> str:
    allowed_fields = {"id", "name", "description", "type", "script", "sources", "modalities", "requires"}
    if node.keys() - allowed_fields:
        raise ValueError("Scripted Input must contain portable node fields and entry types")
    sources = node.get("sources")
    if not isinstance(sources, dict) or not 1 <= len(sources) <= 16 or any(
        not IDENTIFIER.fullmatch(alias) or kind not in ENTRY_TYPES for alias, kind in sources.items()
    ):
        raise ValueError("Scripted Input must declare its entry aliases and types")
    allowed = node.get("modalities")
    required = node.get("requires")
    attachment = ATTACHMENTS.get(version)
    supported = MODALITIES + (attachment,) if attachment else MODALITIES
    if attachment and ("file" not in sources.values() or not isinstance(allowed, list) or attachment not in allowed):
        raise ValueError(f"Version {version} requires a file entry and the {attachment} modality")
    for modes in (allowed, required):
        if not isinstance(modes, list) or any(mode not in supported for mode in modes) or len(set(modes)) != len(modes):
            raise ValueError("Scripted Input must declare valid, unique modalities")
    if "microphone" in sources.values() and "audio" not in allowed:
        raise ValueError("Microphone requires the audio modality")
    if not allowed or any(mode not in allowed for mode in required) or not distinct_fields(required):
        raise ValueError("Required modalities must fit the declared Input")
    script = node.get("script")
    if not isinstance(script, str) or not SCRIPT_PATH.fullmatch(script):
        raise ValueError("Input must reference a scripts/<name>.js file")
    return script


def valid_label(value: object) -> bool:
    def plain(label: object) -> bool:
        return isinstance(label, str) and bool(label.strip()) and "\0" not in label and len(label.encode("utf-8")) <= 512

    return plain(value) or (
        isinstance(value, dict) and "en" in value and len(value) <= 16
        and all(IDENTIFIER.fullmatch(locale) and plain(label) for locale, label in value.items())
    )


def interactive_script(node: dict) -> str | None:
    allowed_fields = {"id", "name", "description", "type", "mode", "modalities", "fields", "script"}
    if node.get("mode") != "interactive" or node.keys() - allowed_fields:
        raise ValueError("Version 6 must use a portable interactive Input")
    modalities = node.get("modalities")
    fields = node.get("fields")
    if not isinstance(modalities, list) or not modalities or any(mode not in MODALITIES for mode in modalities):
        raise ValueError("Interactive Input requires supported modalities")
    if not distinct_fields(modalities):
        raise ValueError("Interactive Input must declare one field for each data slot")
    if not isinstance(fields, list) or len(fields) != len(modalities):
        raise ValueError("Interactive Input must declare one field for each modality")
    unseen = set(modalities)
    for field in fields:
        if not isinstance(field, dict) or field.keys() - {"modality", "label", "hint", "required", "methods"}:
            raise ValueError("Interactive field contains unsupported properties")
        modality = field.get("modality")
        if modality not in modalities or modality not in unseen:
            raise ValueError("Interactive field modality must match exactly one declared modality")
        unseen.remove(modality)
        if not valid_label(field.get("label")) or (field.get("hint") is not None and not valid_label(field["hint"])):
            raise ValueError("Interactive field requires a valid label and optional hint")
        if type(field.get("required")) is not bool:
            raise ValueError("Interactive field must declare whether it is required")
        methods = field.get("methods", [])
        if (not isinstance(methods, list) or (not methods and modality != "image")
                or any(method not in FORMS[modality]["methods"] for method in methods)
                or len(set(methods)) != len(methods)):
            raise ValueError("Interactive field methods must be valid and unique for its modality")
    script = node.get("script")
    if script is not None and (not isinstance(script, str) or not SCRIPT_PATH.fullmatch(script)):
        raise ValueError("Input must reference a scripts/<name>.js file")
    return script


def read_source(root: Path, name: str, limit: int) -> str:
    source = (root / name).resolve()
    if not source.is_relative_to(root) or not source.is_file():
        raise ValueError(f"{name} must be a file inside the draft directory")
    with source.open("rb") as file:
        content = file.read(limit + 1)
    if len(content) > limit:
        raise ValueError(f"{name} exceeds {limit} bytes")
    return content.decode("utf-8")


def create_package(draft: Path) -> bytes:
    root = draft.resolve(strict=True)
    definition = read_source(root, "workflow.json", MAX_DEFINITION)
    document = json.loads(definition)
    if not isinstance(document, dict) or type(document.get("version")) is not int or document["version"] not in (3, 4, 5, 6, 7, 8):
        raise ValueError("workflow.json must be a version 3, 4, 5, 6, 7, or 8 workflow")
    version = document["version"]
    if "scripts" in document or "dependencies" in document:
        raise ValueError("Put scripts and dependency metadata in their separate files")
    for key in ("nodes", "routes", "wires"):
        if not isinstance(document.get(key), list):
            raise ValueError(f"workflow.json must have a {key} array")
    nodes = document["nodes"]
    if not 2 <= len(nodes) <= 64 or not all(isinstance(node, dict) for node in nodes):
        raise ValueError("The workflow must have 2–64 node objects")

    programs = set()
    inputs = []
    for node in nodes:
        if node.get("type") == "program":
            path = node.get("script")
            if not isinstance(path, str) or not SCRIPT_PATH.fullmatch(path):
                raise ValueError("Each program script must use a scripts/<name>.js path")
            programs.add(path)
        if node.get("type") == "input":
            inputs.append(node)
    if any(not isinstance(node.get("id"), str) for node in nodes):
        raise ValueError("Each node needs an id")
    kinds = {node["id"]: node.get("type") for node in nodes}
    if len(kinds) != len(nodes):
        raise ValueError("Node ids must be unique")
    document_targets = set()
    for node in nodes:
        if node.get("type") == "branch":
            check_document_conditions(node.get("cases"))
        if not isinstance(node.get("modalities", []), list):
            raise ValueError("Node modalities must be an array")
        if "file" in node.get("modalities", []) and (version != 7 or node.get("type") != "input"):
            raise ValueError("Only a version 7 Input can declare file")
        if "document" in node.get("modalities", []):
            if version != 8 or node.get("type") not in ("input", "llm"):
                raise ValueError("Only version 8 Input and LLM nodes can declare document")
            if node["type"] == "llm":
                modes = node["modalities"]
                if any(mode not in MODALITIES + ("document",) for mode in modes) or len(set(modes)) != len(modes):
                    raise ValueError("Invalid or duplicate document LLM modality")
                document_targets.add(node["id"])
    if document_targets:
        outgoing = {node_id: [] for node_id in kinds}
        for route in document["routes"]:
            if not isinstance(route, dict) or not all(
                isinstance(route.get(k), str) and route[k] in kinds for k in ("from", "to")
            ):
                raise ValueError("Invalid workflow route")
            outgoing[route["from"]].append(route["to"])
        pending = [node["id"] for node in inputs]
        reachable = set()
        while pending:
            node_id = pending.pop()
            if node_id not in reachable:
                reachable.add(node_id)
                pending.extend(outgoing[node_id])
        if not document_targets <= reachable:
            raise ValueError("Document LLM is unreachable from Input")
    for wire in document["wires"]:
        if not isinstance(wire, dict) or not all(isinstance(wire.get(key), str) for key in ("from", "to", "field")):
            raise ValueError("Invalid workflow wire")
        if wire.get("field") == "document":
            if kinds.get(wire["from"]) != "input" or wire["to"] not in document_targets:
                raise ValueError("Document must flow once from Input to a document LLM")
            document_targets.remove(wire["to"])
        if wire.get("field") == "file" and (
            version != 7 or kinds.get(wire.get("from")) not in ("input", "branch")
            or kinds.get(wire.get("to")) not in ("program", "branch")
        ):
            raise ValueError("Files must flow from Input or Branch to Program or Branch")
    if document_targets:
        raise ValueError("Missing document wire to LLM")
    scripts = programs.copy()
    if version in (5, 6, 7, 8):
        if len(inputs) != 1:
            raise ValueError("The workflow needs one Input")
        script = interactive_script(inputs[0]) if version == 6 else input_script(inputs[0], version)
        if version == 6:
            for field in inputs[0]["fields"]:
                if field["modality"] == "image" and field.get("methods") != FORMS["image"]["methods"]:
                    field["methods"] = FORMS["image"]["methods"]
                    definition = json.dumps(document, ensure_ascii=False, allow_nan=False).encode("utf-8")
                    if len(definition) > MAX_DEFINITION:
                        raise ValueError("workflow.json exceeds the size limit after expanding image methods")
        if script:
            if script in programs:
                raise ValueError("Input must use its own script")
            scripts.add(script)
        if version in (6, 7, 8) and any(node.get("type") == "output" and node.get("action") == "write_back" for node in nodes):
            raise ValueError("Form and file workflows cannot authorize editor writeback")
    elif any({"script", "requires", "sources", "mode", "fields"}.intersection(node) for node in inputs):
        raise ValueError("Use version 5, 7 or 8 for scripted Input or version 6 for interactive Input")
    if len({path.casefold() for path in scripts}) != len(scripts):
        raise ValueError("Script paths must be distinct on case-insensitive file systems")

    dependency_files = {}
    if version == 4 or (version in (5, 6, 7, 8) and (root / "dependencies").exists()):
        if not programs:
            raise ValueError("An npm workflow needs at least one ESM program")
        for path, limit in (
            ("dependencies/package.json", MAX_MANIFEST),
            ("dependencies/package-lock.json", MAX_LOCK),
        ):
            dependency_files[path] = read_source(root, path, limit)
        manifest = json.loads(dependency_files["dependencies/package.json"])
        lock = json.loads(dependency_files["dependencies/package-lock.json"])
        direct = manifest.get("dependencies") if isinstance(manifest, dict) else None
        packages = lock.get("packages") if isinstance(lock, dict) and lock.get("lockfileVersion") == 3 else None
        root_entry = packages.get("") if isinstance(packages, dict) else None
        if not isinstance(direct, dict) or not direct or not isinstance(root_entry, dict) or root_entry.get("dependencies") != direct:
            raise ValueError("The npm manifest must match the root of its version 3 lockfile")

    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("workflow.json", definition)
        for path in sorted(scripts):
            source = read_source(root, path, MAX_SCRIPT)
            if not source.strip() or "\0" in source:
                raise ValueError(f"{path} must contain non-empty JavaScript source")
            archive.writestr(path, source)
        for path, source in dependency_files.items():
            archive.writestr(path, source)
    package = buffer.getvalue()
    if len(package) > MAX_PACKAGE:
        raise ValueError("The package exceeds 8 MiB")
    return package


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("draft", type=Path, help="directory containing workflow.json")
    parser.add_argument("output", type=Path, help="new .synumi file")
    args = parser.parse_args()
    try:
        if args.output.suffix.lower() != ".synumi":
            raise ValueError("Output must have a .synumi extension")
        package = create_package(args.draft)
        with args.output.open("xb") as output:
            output.write(package)
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    print(args.output)


if __name__ == "__main__":
    main()
