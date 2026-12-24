"""Checks a built landing site, and lists what is wrong with it.

Standard library only. Run `python -I site/check.py target/site`; it exits 1 when there is anything to fix.
"""

import json
import posixpath
import re
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

SITE = Path(__file__).resolve().parent
FIRST_SCREEN = 400_000  # bytes, before anyone scrolls
WHOLE_PAGE = 700_000


class Reader(HTMLParser):
    """What a page links to and loads, the places it can be linked at, and its pictures without words."""

    def __init__(self):
        super().__init__()
        self.links, self.loaded, self.lazy, self.ids, self.problems = [], [], [], set(), []
        self.base, self.still, self.data, self.reading = "", False, "", False

    def handle_starttag(self, tag, pairs):
        attrs = dict(pairs)
        if tag == "noscript":
            self.still = True
        if tag == "base":
            self.base = attrs["href"]
        if "id" in attrs:
            if attrs["id"] in self.ids:
                self.problems.append(f"two things are called #{attrs['id']}")
            self.ids.add(attrs["id"])
        if tag == "img" and not attrs.get("alt") and not ("alt" in attrs and attrs.get("aria-hidden") == "true"):
            self.problems.append(f"nothing says what {attrs.get('src')} shows")
        self.reading = tag == "script" and attrs.get("id") == "data"
        found = [attrs[name] for name in ("href", "src") if attrs.get(name)] + [part.split()[0] for part in attrs.get("srcset", "").split(",") if part.strip()]
        if tag != "base":
            self.links += found
        loads = tag in ("img", "script", "source") or (tag == "link" and set(attrs.get("rel", "").split()) & {"stylesheet", "icon", "preload", "modulepreload"})
        if loads and not self.still:  # what stands in for the scripts isn't loaded with them
            (self.lazy if attrs.get("loading") == "lazy" or tag == "source" else self.loaded).extend(found)

    def handle_endtag(self, tag):
        if tag == "noscript":
            self.still = False

    def handle_data(self, data):
        if self.reading:
            self.data, self.reading = data, False

    def pictures(self) -> list[str]:
        """What the scripts load: the octopus, its tools and the sheets."""
        art = json.loads(self.data)["art"] if self.data else {}
        return [art["head"], *art["tools"], *art["sheets"]] if art else []


def read(file: Path) -> Reader:
    reader = Reader()
    reader.feed(file.read_text(encoding="utf-8"))
    reader.close()
    return reader


def target(out: Path, page: str, url: str) -> Path:
    """The file a link on `page` leads to: for a folder, its index.html."""
    path = out / posixpath.normpath(posixpath.join(posixpath.dirname(page), unquote(urlsplit(url).path)))
    return path / "index.html" if path.is_dir() else path


def check_page(out: Path, page: str) -> list[str]:
    reader = read(out / page)
    problems, pictures = list(reader.problems), reader.pictures()
    if "{{" in (out / page).read_text(encoding="utf-8"):
        problems.append("a {{part}} was not filled in")
    for url in dict.fromkeys(reader.links + pictures):
        if urlsplit(url).scheme:
            if url in reader.loaded + reader.lazy:
                problems.append(f"loads {url} from another site")
            continue
        if url.startswith("/"):
            problems.append(f"{url} starts at the address's root, and the site is in a folder")
            continue
        file = target(out, page, url)
        if not file.is_file():
            problems.append(f"leads to {url}, which isn't there")
        elif (name := urlsplit(url).fragment) and name not in (reader if file == out / page else read(file)).ids:
            problems.append(f"leads to {url}, and nothing there is called #{name}")

    files = {target(out, page, url) for url in reader.loaded + pictures if not urlsplit(url).scheme}
    for style in [file for file in files if file.suffix == ".css" and file.is_file()]:
        files |= {(style.parent / url).resolve() for url in re.findall(r"url\(([^)\"']+)\)", style.read_text(encoding="utf-8"))}
    size = lambda urls: sum(file.stat().st_size for file in {file.resolve() for file in urls} if file.is_file())  # noqa: E731
    first = (out / page).stat().st_size + size(files)
    whole = first + max([size([target(out, page, url)]) for url in reader.lazy], default=0)
    for what, weight, limit in (("the first screen", first, FIRST_SCREEN), ("the page", whole, WHOLE_PAGE)):
        if weight > limit:
            problems.append(f"{what} is {weight // 1000} KB, more than {limit // 1000}")
    return [f"{page}: {problem}" for problem in problems]


def shape(value):
    """What each language must have like the others: the keys, and how many of each."""
    if isinstance(value, dict):
        return {key: shape(one) for key, one in value.items()}
    return [shape(one) for one in value] if isinstance(value, list) else "words" if str(value).strip() else "nothing"


def links(value) -> list[str]:
    return re.findall(r"\]\(([\w-]+)\)", json.dumps(value, ensure_ascii=False))


def check_words(site: Path) -> list[str]:
    said = {file.stem: json.loads(file.read_text(encoding="utf-8")) for file in sorted((site / "i18n").glob("*.json"))}
    problems = []
    for code, table in said.items():
        for key in said["en"].keys() | table.keys():
            if key not in table or key not in said["en"] or shape(table[key]) != shape(said["en"][key]):
                problems.append(f"i18n/{code}.json: {key} isn't made as in English")
            elif links(table[key]) != links(said["en"][key]):
                problems.append(f"i18n/{code}.json: {key} doesn't have English's links")
    return sorted(problems)


def check(out: Path, site: Path = SITE) -> list[str]:
    pages = sorted(file.relative_to(out).as_posix() for file in out.rglob("*.html"))
    if not pages:
        return [f"{out}: no page here"]
    return check_words(site) + [problem for page in pages for problem in check_page(out, page)]


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: check.py <built site>", file=sys.stderr)
        return 2
    problems = check(Path(sys.argv[1]).resolve())
    print("\n".join(problems) or "nothing to fix")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
