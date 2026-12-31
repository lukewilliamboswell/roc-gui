#!/usr/bin/env python3
"""Check the published manual's links, source text and API handoff."""

from __future__ import annotations

import argparse
from collections import Counter
from html.parser import HTMLParser
import hashlib
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
SOURCES = re.compile(
    r"(?:^\[(?P<kind>source(?:,(?P<lang>[^\]\n]+))?|mermaid)\]\n)?"
    r"^(?P<fence>----|\.\.\.\.)\n(?P<body>.*?)^(?P=fence)[ \t]*$",
    re.MULTILINE | re.DOTALL,
)

MOST_FILM = 1_000_000
MOST_GALLERY = 8_000_000


class Page(HTMLParser):
    def __init__(self, source: str) -> None:
        super().__init__(convert_charrefs=True)
        self.ids: list[str] = []
        self.links: list[str] = []
        self.listings: list[tuple[str, str]] = []
        self._language: str | None = None
        self._text: list[str] = []
        self.feed(source)

    def handle_starttag(self, tag: str, attributes: list[tuple[str, str | None]]) -> None:
        attrs = dict(attributes)
        if attrs.get("id"):
            self.ids.append(attrs["id"])
        for name in ("href", "src"):
            if attrs.get(name):
                self.links.append(attrs[name])
        if tag == "code" and "data-lang" in attrs:
            self._language = attrs["data-lang"]
            self._text = []

    def handle_data(self, text: str) -> None:
        if self._language is not None:
            self._text.append(text)

    def handle_endtag(self, tag: str) -> None:
        if tag == "code" and self._language is not None:
            self.listings.append((self._language, "".join(self._text)))
            self._language = None


def check_gallery(output: Path) -> None:
    """Every film that the README shows is on the site, moves and loads fast."""
    films = re.findall(r"https://lukewilliamboswell\.github\.io/roc-gui/gallery/([\w-]+\.png)", (ROOT / "README.md").read_text())
    assert films, "the README shows no films"
    sizes = {}
    for name in films:
        path = output / "site/gallery" / name
        assert path.is_file(), f"the README shows {name}, which was not filmed"
        data = path.read_bytes()
        assert data.startswith(b"\x89PNG\r\n\x1a\n") and b"acTL" in data[:64], f"{name} is not an animated PNG"
        assert len(data) <= MOST_FILM, f"{name} has {len(data)} bytes, more than {MOST_FILM}"
        sizes[name] = len(data)
    assert sum(sizes.values()) <= MOST_GALLERY, f"the films have {sum(sizes.values())} bytes together, more than {MOST_GALLERY}"
    print(f"Checked {len(sizes)} films of {sum(sizes.values())} bytes")


def check(output: Path) -> None:
    site = output / "site"
    pages = {p.name: Page(p.read_text()) for p in site.glob("*.html")}
    links = 0
    for route, page in pages.items():
        assert len(page.ids) == len(set(page.ids)), f"duplicate IDs: {route}"
        for href in page.links:
            url = urlsplit(href)
            if url.scheme or url.netloc:
                continue
            target = (site / unquote(url.path or route)).resolve()
            assert target.is_relative_to(site.resolve()), f"link leaves site: {route}: {href}"
            assert target.exists(), f"missing target: {route}: {href}"
            if url.fragment and target.name in pages:
                assert unquote(url.fragment) in pages[target.name].ids, f"missing fragment: {route}: {href}"
            links += 1
    expected = Counter(
        (match.group("lang") or "", match.group("body"))
        for source in (ROOT / "docs").rglob("*.adoc")
        if "releases" not in source.relative_to(ROOT / "docs").parts
        for match in SOURCES.finditer(source.read_text())
        if match.group("kind") != "mermaid"
    )
    assert Counter(pages["index.html"].listings) == expected, "manual source listing bytes changed"
    assert (site / "api/index.html").stat().st_size > 0, "compiler API reference missing"
    assert (site / "index.md").is_file() and (site / "llms.txt").is_file(), "Markdown discovery missing"
    pdf = (output / "roc-gui.pdf").read_bytes()
    assert pdf.startswith(b"%PDF-") and (site / "roc-gui.pdf").read_bytes() == pdf, "PDF handoff differs"
    diagrams = [
        match.group("body")
        for source in (ROOT / "docs").rglob("*.adoc")
        if "releases" not in source.relative_to(ROOT / "docs").parts
        for match in SOURCES.finditer(source.read_text())
        if match.group("kind") == "mermaid"
    ]
    for source in diagrams:
        digest = hashlib.sha256(source.encode()).hexdigest()
        asset = site / f"images/diagram-{digest}.svg"
        assert asset.is_file() and b"<svg" in asset.read_bytes(), f"diagram output missing: {asset}"
    print(f"Checked {len(pages)} pages, {links} local links, {sum(expected.values())} source listings, API and PDF")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / ".docs-out")
    parser.add_argument("--gallery", action="store_true", help="also check the films of `blueprint run gallery`")
    arguments = parser.parse_args()
    check(arguments.output)
    if arguments.gallery:
        check_gallery(arguments.output)
