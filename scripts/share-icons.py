#!/usr/bin/env python3
"""Copies the icons of the Mac app into the apps for phones, so that all draw the same."""
import pathlib
import re

root = pathlib.Path(__file__).parent.parent
source = (root / "crates/tive-desktop/src/ui.rs").read_text()
start = source.index("const ICONS")
block = source[start : source.index("\n];", start)]
icons = re.findall(r'\(\s*"([a-z-]+)",\s*"([^"]+)",?\s*\)', block)
twice = {name for name, _ in icons if [other for other, _ in icons].count(name) > 1}
assert not twice, f"icons with the same name, which Swift does not start with: {twice}"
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

source = (root / "crates/tive-core/src/kind.rs").read_text()
kinds = re.findall(r'^    \("([^"]+)", "([a-z-]+)", "([a-z]+)"\),$', source, re.M)
tints = re.findall(r'^    \("([a-z]+)", 0x([0-9a-f]{6}), 0x([0-9a-f]{6})\),$', source, re.M)
missing = {icon for _, icon, _ in kinds} - {name for name, _ in icons}
assert kinds and tints and not missing, f"no such icons: {missing}"
note = "Kinds of files by name or ending, their icon and color. Written by `scripts/share-icons.py` from `tive_core::kind`."
each = [(name, icon, tint) for names, icon, tint in kinds for name in names.split()]
lines = "".join(f'    "{name}" to ("{icon}" to "{tint}"),\n' for name, icon, tint in each)
colors = "".join(f'    "{name}" to (0xFF{dark.upper()} to 0xFF{light.upper()}),\n' for name, dark, light in tints)
(root / "apps/android/app/src/main/java/app/tive/Kinds.kt").write_text(
    f"package app.tive\n\n/** {note} */\nval FILE_KINDS: Map<String, Pair<String, String>> = mapOf(\n{lines})\n\n"
    f"/** In the dark, and in the light. */\nval TINTS: Map<String, Pair<Long, Long>> = mapOf(\n{colors})\n"
)
seen = {}
for name, icon, tint in each:
    seen.setdefault(name, (icon, tint))
lines = "".join(f'    "{name}": ("{icon}", "{tint}"),\n' for name, (icon, tint) in seen.items())
colors = "".join(f'    "{name}": (0x{dark.upper()}, 0x{light.upper()}),\n' for name, dark, light in tints)
(root / "apps/ios/Sources/Kinds.swift").write_text(
    f"/// {note}\nlet fileKinds: [String: (icon: String, tint: String)] = [\n{lines}]\n\n"
    f"/// In the dark, and in the light.\nlet tints: [String: (UInt32, UInt32)] = [\n{colors}]\n"
)
