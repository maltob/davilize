#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt: the licences of everything a Davilize download contains.

Run from anywhere after changing a dependency, with `npm ci` done in app/:

    python scripts/third-party-notices.py

It covers the Rust packages on every platform we build for, the npm packages that ship, and the
files listed in EXTRAS. Stops if a package has a licence that nobody has looked at yet (ALLOWED).
"""

import collections
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGETS = [
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "wasm32-unknown-unknown",
]
ALLOWED = {
    "0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0", "CC0-1.0",
    "CDLA-Permissive-2.0", "ISC", "LLVM-exception", "MIT", "MIT-0", "MPL-2.0", "Unicode-3.0",
    "Unlicense", "Zlib", "bzip2-1.0.6",
}
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense|copyright)", re.I)
SKIP = {"node_modules", "target", "tests", "test", "benches", "examples"}

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

BSD3 = """Redistribution and use in source and binary forms, with or without modification, are permitted
provided that the following conditions are met:

   * Redistributions of source code must retain the above copyright notice, this list of
     conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above copyright notice, this list of
     conditions and the following disclaimer in the documentation and/or other materials provided
     with the distribution.
   * The name of Microsoft Corporation, or the names of its contributors may not be used to
     endorse or promote products derived from this software without specific prior written
     permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""

# Things in a download that are not a package, or that a package contains without saying so.
EXTRAS = [
    (
        "DuckDB and its extensions (MIT)",
        "https://github.com/duckdb/duckdb and https://github.com/duckdb/duckdb-wasm\n"
        "The engine of every version of Davilize. The web version also serves the json, parquet,\n"
        "excel, icu, fts, spatial and inet extensions as DuckDB publishes them. DuckDB contains\n"
        "other software under its own permissive licences: see third_party in its repository.",
        "Copyright Stichting DuckDB Foundation\n\n" + MIT,
    ),
    (
        "DuckDB spatial extension, web version only (MIT, containing LGPL-2.1 software)",
        "https://github.com/duckdb/duckdb-spatial\n"
        "The unmodified build that DuckDB publishes. It contains GDAL (MIT), PROJ (MIT) and GEOS\n"
        "(GNU Lesser General Public License 2.1, https://github.com/libgeos/geos). The complete\n"
        "source and build scripts, which let you rebuild it with another version of GEOS, are in the\n"
        "repository above. The page loads the extension as a separate file, which can be replaced.\n"
        "The licence is at https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html.",
        None,
    ),
    (
        "Microsoft Edge WebView2 loader, desktop app on Windows only (BSD-3-Clause)",
        "https://www.nuget.org/packages/Microsoft.Web.WebView2",
        "Copyright (C) Microsoft Corporation. All rights reserved.\n\n" + BSD3,
    ),
    (
        "Liberation Sans fonts (SIL Open Font License 1.1)",
        "https://github.com/liberationfonts/liberation-fonts",
        ROOT / "app/public/fonts/LiberationSans-LICENSE.txt",
    ),
    (
        "World map outlines (ISC; Natural Earth data is in the public domain)",
        "https://github.com/topojson/world-atlas and https://www.naturalearthdata.com",
        ROOT / "crates/dv-render/assets/world/LICENSE-world-atlas",
    ),
]


def tidy(text):
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\f", "").split("\n")]
    return "\n".join(lines).strip("\n")


def check(name, licence):
    ids = set(re.split(r"[()\s/]+|\bOR\b|\bAND\b|\bWITH\b", licence or "")) - {""}
    if not ids or not ids <= ALLOWED:
        raise SystemExit(f"{name}: licence {licence!r} is not in ALLOWED. Is it compatible?")


def licence_texts(folder):
    """The package's licence files, and those of software it contains."""
    found = []
    for path in sorted(folder.rglob("*")):
        parts = path.relative_to(folder).parts
        if len(parts) > 5 or SKIP & set(parts[:-1]) or not path.is_file():
            continue
        if LICENCE_FILE.match(path.name) and path.suffix.lower() in {"", ".txt", ".md"} | {
            s for s in [path.suffix.lower()] if s.startswith((".mit", ".apache", ".bsd", ".isc"))
        }:
            found.append(tidy(path.read_text(encoding="utf-8", errors="replace")))
    return [text for text in found if text]


def rust_packages():
    found = {}
    for target in TARGETS:
        out = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=ROOT, check=True, stdout=subprocess.PIPE,
        ).stdout
        meta = json.loads(out)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo, seen = list(meta["workspace_members"]), set()
        while todo:
            at = todo.pop()
            if at in seen:
                continue
            seen.add(at)
            for dep in nodes[at]["deps"]:
                if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                    todo.append(dep["pkg"])
        for at in seen - set(meta["workspace_members"]):
            p = packages[at]
            found[(p["name"], p["version"])] = (
                p["license"],
                p["repository"] or f"https://crates.io/crates/{p['name']}",
                Path(p["manifest_path"]).parent,
                ", ".join(re.sub(r"\s*<.*", "", a) for a in p["authors"]),
            )
    return found


def npm_packages():
    found = {}
    lock = json.loads((ROOT / "app/package-lock.json").read_text(encoding="utf-8"))
    for where, entry in lock["packages"].items():
        if not where or entry.get("dev"):
            continue
        folder = ROOT / "app" / where
        if not folder.exists():
            if entry.get("optional"):
                continue
            raise SystemExit(f"{where} is missing: run npm ci in app/ first")
        name = where.split("node_modules/")[-1]
        info = json.loads((folder / "package.json").read_text(encoding="utf-8"))
        licence = info.get("license") or " OR ".join(x["type"] for x in info.get("licenses", []))
        author = info.get("author") or ""
        author = author.get("name", "") if isinstance(author, dict) else author
        found[(name, entry["version"])] = (
            licence,
            f"https://www.npmjs.com/package/{name}",
            folder,
            re.sub(r"\s*<.*?>", "", author),
        )
    return found


def main():
    out = [
        "THIRD-PARTY NOTICES",
        "",
        "Davilize is licensed under the Apache License 2.0 (see LICENSE). It contains the software",
        "and data below, under their own licences. Where a package offers a choice of licences,",
        "Davilize uses it under the first one that is MIT, Apache-2.0 or another permissive licence.",
        "So zstd is used under its BSD licence, AWS-LC under Apache-2.0 or ISC, and D-Bus (Linux)",
        "under the Academic Free License 2.1, not under the GPL that they also offer.",
        "Packages under MPL-2.0 are used unmodified; their source is at the address given.",
        "",
        "Written by scripts/third-party-notices.py. Not every download contains every item.",
    ]
    line = "=" * 98
    for title, about, text in EXTRAS:
        out += ["", line, title, about]
        if text is not None:
            body = text.read_text(encoding="utf-8") if isinstance(text, Path) else text
            out += ["", tidy(body)]

    # Copies of one licence often differ only in their line breaks: print those once.
    users = collections.defaultdict(list)
    printed = {}
    bare = []
    for kind, packages in (("Rust", rust_packages()), ("npm", npm_packages())):
        out += ["", line, f"{kind} packages ({len(packages)})", ""]
        for (name, version), (licence, url, folder, authors) in sorted(packages.items()):
            check(name, licence)
            out.append(f"{name} {version}  {licence}  {url}")
            texts = licence_texts(folder)
            for text in dict.fromkeys(printed.setdefault("".join(t.split()), t) for t in texts):
                users[text].append(f"{name} {version}")
            if not texts:
                bare.append(f"{name} {version}: {licence}. Copyright {authors or f'the {name} authors'}")

    out += [
        "", line,
        "These packages come without a licence file. Their licence is the standard text of the one",
        "named; the MIT text follows, Apache 2.0 is in LICENSE, and the others are below.", "",
        *bare, "", MIT,
    ]
    for text, names in sorted(users.items(), key=lambda item: item[1]):
        out += ["", line, "Licence of: " + ", ".join(names), "", text]
    path = ROOT / "THIRD-PARTY-NOTICES.txt"
    path.write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")
    print(f"{path.name}: {path.stat().st_size // 1024} KB, {len(bare)} packages without a licence file")


if __name__ == "__main__":
    main()
