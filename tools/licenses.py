"""Writes THIRD-PARTY-LICENSES.txt: the licenses of all libraries that end up in the program."""
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGETS = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-apple-darwin"]


# For libraries that name the MIT license but do not come with its text.
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def cargo(*args: str) -> str:
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout


NO_TEXT = "These libraries come without a license text of their own. Copyright: their authors, see the addresses above.\n\n" + MIT


def used() -> set[tuple[str, str]]:
    """Libraries that are linked, without tools that only help to build or test."""
    found = set()
    for target in TARGETS:
        tree = cargo("tree", "--locked", "--edges", "normal,no-proc-macro", "--target", target, "--prefix", "none", "--format", "{p}")
        found |= {(m[1], m[2]) for m in re.finditer(r"^(\S+) v(\S+)", tree, re.M) if m[1] != "diskcanopy"}
    return found


def main() -> None:
    wanted = used()
    packages = [p for p in json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"] if (p["name"], p["version"]) in wanted]
    texts: dict[str, list[str]] = {}
    for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
        name = f"{p['name']} {p['version']} ({p['license'] or 'see the text'}) {p['repository'] or ''}".strip()
        folder = Path(p["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and re.match(r"(licen[cs]e|copying|copyright|notice|unlicense)", f.name, re.I))
        text = "\n\n".join(f.read_text(encoding="utf-8", errors="replace").strip() for f in files)
        texts.setdefault(text or NO_TEXT, []).append(name)
    out = ["DiskCanopy uses these open-source libraries. Thank you to the people who made them.\n"]
    for text, names in texts.items():
        out += ["=" * 100, *names, "-" * 100, text, ""]
    (ROOT / "THIRD-PARTY-LICENSES.txt").write_text("\n".join(out), encoding="utf-8", newline="\n")
    print(len(packages), "libraries;", sorted({p["license"] or "?" for p in packages}))


if __name__ == "__main__":
    main()
