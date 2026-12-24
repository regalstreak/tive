#!/usr/bin/env python3
"""Copies the icons of the Mac app into the apps for phones, so that all draw the same."""
import pathlib
import re

root = pathlib.Path(__file__).parent.parent
source = (root / "crates/tive-desktop/src/ui.rs").read_text()
start = source.index("const ICONS")
block = source[start : source.index("\n];", start)]
icons = re.findall(r'\(\s*"([a-z-]+)",\s*"([^"]+)",?\s*\)', block)
lines = "".join(f'    "{name}" to "{path}",\n' for name, path in icons)
(root / "apps/android/app/src/main/java/app/tive/Icons.kt").write_text(
    "package app.tive\n\n"
    "/** Outlines on a 24 point grid. Written by `scripts/share-icons.py` from the Mac app's. */\n"
    f"val ICONS: Map<String, String> = mapOf(\n{lines})\n"
)
lines = "".join(f'    "{name}": "{path}",\n' for name, path in icons)
(root / "apps/ios/Sources/Icons.swift").write_text(
    "/// Outlines on a 24 point grid. Written by `scripts/share-icons.py` from the Mac app's.\n"
    f"let icons: [String: String] = [\n{lines}]\n"
)
