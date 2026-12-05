#!/usr/bin/env python3
"""Write THIRD-PARTY-NOTICES.md: the licenses of the Rust crates and npm
packages that ship in Tokushi.

Rust: normal (not dev or build) dependencies of the workspace on Linux
and Windows, from `cargo metadata`.  npm: the non-dev packages in package-lock.json.
Where a package offers a choice ("MIT OR Apache-2.0") one license is
picked (see PREFERENCE).  Each license text is taken from the package's
own files; identical texts are listed once with every package using them.

Also code copied into the repo (VENDORED), with the license file kept
next to it.

Run from the repo root:  python3 scripts/third_party_notices.py
Exits non-zero if a package's license can't be found or isn't on ALLOWED.
"""

import hashlib
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES.md"

# Licenses allowed in an AGPL-3.0-or-later program (all GPLv3-compatible).
ALLOWED = {
    "MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD",
    "MPL-2.0", "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "CC0-1.0",
    "BSL-1.0", "CDLA-Permissive-2.0",
}
# First match wins when a package offers several.
PREFERENCE = ["MIT", "Apache-2.0", "BSD-3-Clause", "BSD-2-Clause", "ISC", "Zlib", "0BSD",
              "Unlicense", "CC0-1.0", "BSL-1.0", "MPL-2.0"]

# Code copied into the repo: name, version, license, its license file.
VENDORED = [
    {"name": "bergamot-translator.js (Firefox's glue for the Bergamot translation engine)",
     "version": "v0.6.0+eea6e5a8", "license": "MPL-2.0", "file": "public/bergamot/LICENSE"},
]

# How to recognise a license file's text.
SIGNATURES = {
    "MIT": ["permission is hereby granted, free of charge"],
    "Apache-2.0": ["apache license", "version 2.0"],
    "BSD-3-Clause": ["redistribution and use in source and binary forms", "neither the name"],
    "BSD-2-Clause": ["redistribution and use in source and binary forms"],
    "ISC": ["permission to use, copy, modify, and/or distribute this software for any purpose"],
    "0BSD": ["permission to use, copy, modify, and/or distribute this software for any purpose"],
    "Zlib": ["this software is provided 'as-is'"],
    "MPL-2.0": ["mozilla public license", "2.0"],
    "Unicode-3.0": ["unicode"],
    "Unicode-DFS-2016": ["unicode"],
    "Unlicense": ["this is free and unencumbered software"],
    "CC0-1.0": ["cc0"],
    "BSL-1.0": ["boost software license"],
    "CDLA-Permissive-2.0": ["community data license agreement"],
}

MIT_BODY = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""

BSD_CONDITIONS = """Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.
"""

BSD_3RD_CLAUSE = """
3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.
"""

BSD_DISCLAIMER = """
THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""

LICENSE_FILE = re.compile(r"^(licen[sc]e|copying|copyright|unlicense)", re.I)


def choose(expr: str) -> list[str]:
    """The licenses to comply with for an SPDX expression (one per OR group)."""
    expr = expr.replace("/", " OR ")
    chosen = []
    for part in re.split(r"\s+AND\s+", expr):
        options = [o.strip(" ()") for o in re.split(r"\s+OR\s+", part)]
        options = [o.split(" WITH ")[0].strip() for o in options if o]
        pick = next((p for p in PREFERENCE if p in options), options[0])
        chosen.append(pick)
    return chosen


def classify(text: str) -> set[str]:
    low = " ".join(text.lower().split())
    found = {lic for lic, needles in SIGNATURES.items() if all(n in low for n in needles)}
    if "BSD-3-Clause" in found:
        found.discard("BSD-2-Clause")
    return found


def license_texts(directory: Path, wanted: list[str], declared_file: str | None) -> dict[str, str]:
    files = [p for p in directory.iterdir() if p.is_file() and LICENSE_FILE.match(p.name)] if directory.is_dir() else []
    if declared_file:
        p = directory / declared_file
        if p.is_file() and p not in files:
            files.append(p)
    texts = {}
    for path in sorted(files, key=lambda p: len(p.name)):
        try:
            text = path.read_text(encoding="utf-8", errors="replace").strip()
        except OSError:
            continue
        kinds = classify(text)
        for lic in wanted:
            if lic not in texts and lic in kinds:
                texts[lic] = text
    # A single license file for a single license, whatever its wording.
    if len(wanted) == 1 and wanted[0] not in texts and len(files) == 1:
        texts[wanted[0]] = files[0].read_text(encoding="utf-8", errors="replace").strip()
    return texts


def fallback(lic: str, name: str, authors: list[str]) -> str | None:
    """Standard text for a package that ships no license file, with its
    authors as the copyright holders."""
    holders = ", ".join(a.split("<")[0].strip() for a in authors) or f"the {name} authors"
    note = f"(Standard {lic} text: {name} ships no license file.)\n\n"
    if lic == "MIT":
        return f"{note}MIT License\n\nCopyright (c) {holders}\n\n{MIT_BODY}"
    if lic in ("BSD-2-Clause", "BSD-3-Clause"):
        third = BSD_3RD_CLAUSE if lic == "BSD-3-Clause" else ""
        return f"{note}Copyright (c) {holders}\n\n{BSD_CONDITIONS}{third}{BSD_DISCLAIMER}"
    # Kept in the repo (Debian's copies) so this works on Windows too.
    common = ROOT / "scripts" / "licenses" / lic
    if common.is_file():
        return common.read_text(encoding="utf-8").strip()
    return None


def rust_packages():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked",
         "--filter-platform", "x86_64-unknown-linux-gnu", "--filter-platform", "x86_64-pc-windows-msvc"],
        cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    members = set(meta["workspace_members"])
    seen, stack = set(), list(members)
    while stack:
        node = nodes[stack.pop()]
        for dep in node["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]) and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                stack.append(dep["pkg"])
    for pid in sorted(seen - members, key=lambda i: (packages[i]["name"], packages[i]["version"])):
        p = packages[pid]
        yield {
            "name": p["name"], "version": p["version"], "license": p.get("license") or "",
            "dir": Path(p["manifest_path"]).parent, "license_file": p.get("license_file"),
            "authors": p.get("authors") or [], "url": p.get("repository") or "",
        }


def npm_packages():
    lock = json.loads((ROOT / "package-lock.json").read_text(encoding="utf-8"))
    for path, p in sorted(lock["packages"].items()):
        if not path or p.get("dev") or p.get("devOptional"):
            continue
        directory = ROOT / path
        manifest = json.loads((directory / "package.json").read_text(encoding="utf-8")) if (directory / "package.json").is_file() else {}
        lic = p.get("license") or manifest.get("license") or ""
        if isinstance(lic, dict):
            lic = lic.get("type", "")
        author = manifest.get("author")
        if isinstance(author, dict):
            author = author.get("name")
        repo = manifest.get("repository")
        if isinstance(repo, dict):
            repo = repo.get("url")
        yield {
            "name": path.split("node_modules/")[-1], "version": p.get("version", ""), "license": lic,
            "dir": directory, "license_file": None, "authors": [author] if author else [],
            "url": repo or manifest.get("homepage") or "",
        }


def collect(packages, problems):
    groups = defaultdict(list)  # (license, text hash) -> [package]
    texts = {}
    for pkg in packages:
        expr = pkg["license"]
        if not expr:
            # No metadata: go by the license file.
            found = license_texts(pkg["dir"], list(SIGNATURES), None)
            expr = next((lic for lic in PREFERENCE if lic in found), "")
            if not expr:
                problems.append(f"{pkg['name']} {pkg['version']}: no license metadata or file")
                continue
        wanted = choose(expr)
        found = license_texts(pkg["dir"], wanted, pkg["license_file"])
        for lic in wanted:
            if lic not in ALLOWED:
                problems.append(f"{pkg['name']} {pkg['version']}: {lic} isn't on the allowed list")
                continue
            text = found.get(lic) or fallback(lic, pkg["name"], pkg["authors"])
            if text is None:
                problems.append(f"{pkg['name']} {pkg['version']}: no {lic} text found")
                continue
            key = (lic, hashlib.sha256(" ".join(text.split()).encode()).hexdigest())
            texts[key] = text
            groups[key].append(pkg)
    return groups, texts


def render(title, groups, texts) -> list[str]:
    out = [f"## {title}", ""]
    for key in sorted(groups, key=lambda k: (k[0], groups[k][0]["name"])):
        lic = key[0]
        names = ", ".join(f"{p['name']} {p['version']}" for p in groups[key])
        out += [f"### {lic}", "", f"Used by: {names}", "", "```", texts[key].replace("```", "'''"), "```", ""]
    return out


def vendored_packages():
    for v in VENDORED:
        path = ROOT / v["file"]
        yield {"name": v["name"], "version": v["version"], "license": v["license"], "dir": path.parent,
               "license_file": str(path), "authors": [], "url": ""}


def main() -> int:
    problems: list[str] = []
    rust_groups, rust_texts = collect(rust_packages(), problems)
    npm_groups, npm_texts = collect(npm_packages(), problems)
    vendored_groups, vendored_texts = collect(vendored_packages(), problems)
    if problems:
        print("License problems:", *problems, sep="\n  ", file=sys.stderr)
        return 1
    count = lambda groups: len({(p["name"], p["version"]) for ps in groups.values() for p in ps})
    lines = [
        "# Third-party notices",
        "",
        "Tokushi is licensed under the GNU Affero General Public License v3.0 or later (see LICENSE).",
        "It includes the third-party software listed below, under their own licenses. Where a",
        "package is offered under a choice of licenses, Tokushi uses the one shown.",
        "",
        f"Generated by `scripts/third_party_notices.py`: {count(rust_groups)} Rust crates, "
        f"{count(npm_groups)} npm packages.",
        "",
    ]
    lines += render("Rust crates", rust_groups, rust_texts)
    lines += render("npm packages", npm_groups, npm_texts)
    lines += render("Other included code", vendored_groups, vendored_texts)
    OUT.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print(f"Wrote {OUT.relative_to(ROOT)} ({count(rust_groups)} crates, {count(npm_groups)} npm packages)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
