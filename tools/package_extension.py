#!/usr/bin/env python3
"""Build the dependency-free companion as a local-install VSIX package."""

import json
from pathlib import Path
import xml.etree.ElementTree as ET
import zipfile


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "vscode-extension"


def package_extension():
    metadata = json.loads((SOURCE / "package.json").read_text(encoding="utf-8"))
    namespace = "http://schemas.microsoft.com/developer/vsx-schema/2011"
    ET.register_namespace("", namespace)

    def child(parent, name, text=None, **attributes):
        element = ET.SubElement(parent, f"{{{namespace}}}{name}", attributes)
        element.text = text
        return element

    manifest = ET.Element(f"{{{namespace}}}PackageManifest", {"Version": "2.0.0"})
    info = child(manifest, "Metadata")
    child(info, "Identity", Language="en-US", Id=metadata["name"], Version=metadata["version"], Publisher=metadata["publisher"])
    child(info, "DisplayName", metadata["displayName"])
    child(info, "Description", metadata["description"])
    child(info, "Categories", ",".join(metadata["categories"]))
    properties = child(info, "Properties")
    for key, value in {
        "Microsoft.VisualStudio.Code.Engine": metadata["engines"]["vscode"],
        "Microsoft.VisualStudio.Code.ExtensionKind": ",".join(metadata["extensionKind"]),
        "Microsoft.VisualStudio.Code.ExecutesCode": "true",
        "Microsoft.VisualStudio.Services.GitHubFlavoredMarkdown": "true",
    }.items():
        child(properties, "Property", Id=key, Value=value)
    installation = child(manifest, "Installation")
    child(installation, "InstallationTarget", Id="Microsoft.VisualStudio.Code")
    child(manifest, "Dependencies")
    assets = child(manifest, "Assets")
    child(assets, "Asset", Type="Microsoft.VisualStudio.Code.Manifest", Path="extension/package.json", Addressable="true")
    child(assets, "Asset", Type="Microsoft.VisualStudio.Services.Content.Details", Path="extension/README.md", Addressable="true")

    types_namespace = "http://schemas.openxmlformats.org/package/2006/content-types"
    types = ET.Element(f"{{{types_namespace}}}Types")
    for extension, mime_type in {"json": "application/json", "js": "application/javascript", "md": "text/markdown", "vsixmanifest": "text/xml"}.items():
        ET.SubElement(types, f"{{{types_namespace}}}Default", Extension=extension, ContentType=mime_type)

    destination = ROOT / "dist" / f"{metadata['name']}-{metadata['version']}.vsix"
    destination.parent.mkdir(exist_ok=True)
    with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("extension.vsixmanifest", ET.tostring(manifest, encoding="utf-8", xml_declaration=True))
        archive.writestr("[Content_Types].xml", ET.tostring(types, encoding="utf-8", xml_declaration=True))
        for filename in ("package.json", "extension.js", "review-server.js", "review-dialog.js", "README.md"):
            archive.write(SOURCE / filename, "extension/" + filename)
    with zipfile.ZipFile(destination) as archive:
        assert archive.testzip() is None
        for filename in ("extension.vsixmanifest", "[Content_Types].xml"):
            ET.fromstring(archive.read(filename))
    return destination


if __name__ == "__main__":
    print(package_extension())
