#!/usr/bin/env python3
"""Package a Synumi workflow directory without executing its scripts."""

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
MODALITIES = ("text", "audio", "image", "video")
ENTRY_TYPES = ("focused_text", "selected_text", "clipboard", "file")


def input_script(node: dict) -> str:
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
    for modes in (allowed, required):
        if not isinstance(modes, list) or any(mode not in MODALITIES for mode in modes) or len(set(modes)) != len(modes):
            raise ValueError("Scripted Input must declare valid, unique modalities")
    if not allowed or any(mode not in allowed for mode in required) or {"image", "video"}.issubset(required):
        raise ValueError("Required modalities must fit the declared Input")
    script = node.get("script")
    if not isinstance(script, str) or not SCRIPT_PATH.fullmatch(script):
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
    if not isinstance(document, dict) or type(document.get("version")) is not int or document["version"] not in (3, 4, 5):
        raise ValueError("workflow.json must be a version 3, 4, or 5 workflow")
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
    scripts = programs.copy()
    if version == 5:
        if len(inputs) != 1:
            raise ValueError("A version 5 workflow needs one scripted Input")
        script = input_script(inputs[0])
        if script in programs:
            raise ValueError("Input must use its own script")
        scripts.add(script)
    elif any({"script", "requires", "sources"}.intersection(node) for node in inputs):
        raise ValueError("Scripted Input requires workflow version 5")
    if len({path.casefold() for path in scripts}) != len(scripts):
        raise ValueError("Script paths must be distinct on case-insensitive file systems")

    dependency_files = {}
    if version == 4 or (version == 5 and (root / "dependencies").exists()):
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
