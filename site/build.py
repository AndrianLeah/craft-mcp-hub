"""Builds the landing site: a page for each of the app's languages, the page for a wrong address, and the assets.

Standard library only. Run `python -I site/build.py --out target/site`. README.md says how the pieces fit.
"""

import argparse
import hashlib
import html
import json
import posixpath
import re
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import facts  # noqa: E402

SITE = Path(__file__).resolve().parent
BASE_PATH = "/craft-mcp-hub/"
BASE_URL = "https://andrianleah.github.io" + BASE_PATH

ASSET_SUFFIXES = {".css", ".js", ".svg", ".webp", ".jpg", ".png", ".woff2"}

EACH = re.compile(r"\{\{each ([\w.]+)\}\}(.*?)\{\{end\}\}", re.S)
PART = re.compile(r"\{\{(@{0,2})([\w./{}-]+?)\}\}")
LINK = re.compile(r"\[([^\]]+)\]\(([\w-]+)\)")
CSS_URL = re.compile(r"""(url\(\s*["']?)([^)"']+)(["']?\s*\))""")
JS_IMPORT = re.compile(r"""((?:\bfrom|\bimport)\s*\(?\s*["'])(\./[^"']+)(["'])""")


class Raw(str):
    """Text that is HTML already."""


class Assets:
    """The site's assets. Each is named after what is in it, so a browser keeps it until it changes."""

    def __init__(self, site: Path):
        self.site = site
        self.names: dict[str, str] = {}
        self.content: dict[str, bytes] = {}

    def path(self, name: str) -> str:
        """Where the asset `name` is in the built site."""
        if name not in self.names:
            file = self.site / name
            if file.suffix not in ASSET_SUFFIXES or not file.is_file():
                raise ValueError(f"no asset {name}")
            data = self.linked(name, file.read_bytes())
            digest = hashlib.sha256(data).hexdigest()[:10]
            self.names[name] = f"assets/{posixpath.splitext(name)[0]}.{digest}{file.suffix}"
            self.content[name] = data
        return self.names[name]

    def linked(self, name: str, data: bytes) -> bytes:
        """What a style or a script points at gets its built name too."""
        pattern = {".css": CSS_URL, ".js": JS_IMPORT}.get(posixpath.splitext(name)[1])
        if pattern is None:
            return data
        folder = posixpath.dirname(name)

        def replace(match: re.Match) -> str:
            url = match[2]
            if re.match(r"[a-z]+:|#", url):
                return match[0]
            path = self.path(posixpath.normpath(posixpath.join(folder, url)))
            new = posixpath.relpath(path, posixpath.join("assets", folder))
            return match[1] + ("./" if pattern is JS_IMPORT else "") + new + match[3]

        return pattern.sub(replace, data.decode("utf-8").replace("\r\n", "\n")).encode("utf-8")


class Page:
    """A template filled in: `{{key}}`, `{{list.0}}`, `{{each list}}…{{.name}}…{{n}}…{{end}}`, `{{@asset}}` and `{{@@asset}}` (whole address)."""

    def __init__(self, language: str, words: dict, assets: Assets, root: str):
        self.language, self.words, self.assets, self.root = language, words, assets, root

    def asset(self, name: str, whole: bool = False) -> str:
        return (BASE_URL if whole else self.root) + self.assets.path(name.replace("{lang}", self.language))

    def value(self, path: str, item=None):
        value = self.words if not path.startswith(".") else item
        for key in path.strip(".").split("."):
            try:
                value = value[int(key)] if isinstance(value, list) else value[key]
            except (KeyError, IndexError, TypeError, ValueError):
                raise KeyError(f"{self.language}: nothing called {path}") from None
        return value

    def text(self, value, links: dict) -> str:
        """Words as HTML: `[words](name)` is a link to one of the page's addresses."""
        if isinstance(value, Raw):
            return value
        if not isinstance(value, (str, int)):
            raise TypeError(f"{value!r} is not text")
        return LINK.sub(lambda m: f'<a href="{html.escape(links[m[2]])}">{m[1]}</a>', html.escape(str(value)))

    def fill(self, template: str, item=None, n: int = 0) -> str:
        links = {**facts.LINKS, **(item.get("links", {}) if isinstance(item, dict) else {})}

        def part(match: re.Match) -> str:
            at, name = match[1], match[2]
            if at:
                return self.asset(name, whole=at == "@@")
            return str(n) if name == "n" else self.text(self.value(name, item), links)

        def each(match: re.Match) -> str:
            return "".join(self.fill(match[2], one, i + 1) for i, one in enumerate(self.value(match[1], item)))

        return PART.sub(part, EACH.sub(each, template))


def folder(language: str) -> str:
    return "" if language == "en" else language + "/"


def strings(site: Path, language: str) -> dict:
    file = site / "i18n" / f"{language}.json"
    if not file.is_file():
        raise FileNotFoundError(f"the control panel speaks {language}, the page doesn't yet: translate site/i18n/en.json into site/i18n/{language}.json")
    return json.loads(file.read_text(encoding="utf-8"))


def words(site: Path, language: str, languages: dict, assets: Assets, root: str) -> dict:
    """All a page in `language` can say: its strings, the facts, and what the head needs."""
    said = strings(site, language)
    apps, assistants = facts.apps(language), facts.assistants()
    count = {key: said["numbers"].get(str(len(listed)), str(len(listed))) for key, listed in (("apps", apps), ("assistants", assistants))}
    systems = [
        {"id": name.lower(), "name": name, "open": first, "where": where, "there": there, "tried": tried,
         "line": Raw(re.sub(r"(?<=[^/])/(?=[^/])", "/<wbr>", html.escape(facts.LINES[name]))),  # on a phone it breaks after a slash
         "checked": Raw(" checked") if i == 0 else "", "links": {"script": facts.LINKS[f"script-{name.lower()}"]}}
        for i, (name, (first, where, there, tried)) in enumerate(said["systems"].items())
    ]
    asset = lambda name: root + assets.path(name)  # noqa: E731
    works = ("badge", "photos", "letter", "pdf")
    art = {"head": asset("img/head.webp"), "tools": [asset(f"img/tool-{tool}.svg") for tool in ("nib", "camera", "typewriter", "clip")],
           "sheets": [asset(f"img/sheet-{work}-{language}.webp") for work in works]}
    data = {"asks": [ask[1:] for ask in said["asks"]], **{key: said[key] for key in ("you", "sleep", "wake", "copy", "copied")}, "art": art}
    few = [one for one in assistants if one["id"] in ("claude-code", "codex", "cursor")]  # those in the pictures
    data["pair"] = [[one["name"], one["colour"]] for one in few if one["id"] != "cursor"]
    alternates = [(code, BASE_URL + folder(code)) for code in languages] + [("x-default", BASE_URL)]
    return {
        **said, "apps": said["apps"].format(**count), "who": said["who"].format(**count),
        "app_list": apps, "assistant_list": assistants, "few_apps": apps[:4], "few_assistants": few, "system_list": systems, "lang": language, "root": root, "address": BASE_URL + folder(language), "link": facts.LINKS,
        "question_list": [{"question": question, "answer": answer, "open": Raw(" open") if i == 0 else ""} for i, (question, answer) in enumerate(said["question"])],
        "others": [{"code": code, "name": name, "href": (root + folder(code)) or "./"} for code, name in languages.items() if code != language],
        "alternates": Raw("\n".join(f'<link rel="alternate" hreflang="{code}" href="{url}">' for code, url in alternates)),
        "data": Raw(json.dumps(data, ensure_ascii=False).replace("<", "\\u003c")),
    }


def sitemap(languages: dict) -> str:
    links = "".join(f'<xhtml:link rel="alternate" hreflang="{code}" href="{BASE_URL + folder(code)}"/>' for code in languages)
    urls = "\n".join(f"<url><loc>{BASE_URL + folder(code)}</loc>{links}</url>" for code in languages)
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n'
            f"{urls}\n</urlset>\n")


def write(path: Path, content: str | bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content.encode("utf-8") if isinstance(content, str) else content)


def check_out(site: Path, out: Path) -> None:
    """The build empties `out` first, so it must be a folder of its own: new, empty, or built by it."""
    site, out = site.resolve(), out.resolve()
    if site.is_relative_to(out) or out.is_relative_to(site) or (out.exists() and any(out.iterdir()) and not (out / "sitemap.xml").is_file()):
        raise ValueError(f"refusing to build into {out}: it holds something else")


def build(out: Path, site: Path = SITE) -> dict[str, str]:
    """Builds the site into `out`, and says where each asset went."""
    check_out(site, out)
    languages, assets, pages = facts.languages(), Assets(site), {}
    template = (site / "index.html").read_text(encoding="utf-8")
    for language in languages:
        root = "../" if folder(language) else ""
        pages[folder(language) + "index.html"] = Page(language, words(site, language, languages, assets, root), assets, root).fill(template)
    # Shown at any wrong address, however deep, so its links start from the site's own; the script puts it in the reader's language.
    said = words(site, "en", languages, assets, "")
    missing = {code: {"missing": strings(site, code)["missing"], "page": strings(site, code)["page"], "home": folder(code) or "./"} for code in languages}
    said["data"] = Raw(json.dumps({**json.loads(said["data"]), "missing": missing}, ensure_ascii=False).replace("<", "\\u003c"))
    said["base"] = BASE_PATH
    pages["404.html"] = Page("en", said, assets, "").fill((site / "404.html").read_text(encoding="utf-8"))

    if out.exists():
        shutil.rmtree(out)
    for name, page in {**pages, "sitemap.xml": sitemap(languages)}.items():
        write(out / name, page)
    for name, data in assets.content.items():
        write(out / assets.names[name], data)
    return assets.names


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="target/site", type=Path)
    out = parser.parse_args().out
    print(f"built {len(facts.languages())} languages and {len(build(out))} assets into {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
