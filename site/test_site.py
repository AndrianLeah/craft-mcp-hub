"""Tests for the landing site: what it says, how it is built, and what its checks catch.

Run `python -I -m unittest discover -s site`.
"""

import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build  # noqa: E402
import check  # noqa: E402
import facts  # noqa: E402

SITE = Path(__file__).resolve().parent
ROOT = SITE.parent


class Built(unittest.TestCase):
    """The site as it is, built once."""

    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        cls.out = Path(folder.name) / "site"
        cls.names = build.build(cls.out)
        cls.pages = {code: (cls.out / build.folder(code) / "index.html").read_text(encoding="utf-8") for code in facts.languages()}

    def test_nothing_to_fix(self):
        self.assertEqual([], check.check(self.out))

    def test_a_page_for_each_language_of_the_panel(self):
        ours = {file.stem for file in (SITE / "i18n").glob("*.json")}
        self.assertEqual({"en", *(file.stem for file in (ROOT / "assets/lang").glob("*.toml"))}, ours)
        for code, page in self.pages.items():
            self.assertIn(f'<html lang="{code}">', page)
            for other, name in facts.languages().items():
                self.assertIn(f'hreflang="{other}"', page)
                if other != code:
                    self.assertIn(f">{name}</a>", page)

    def test_every_app_and_assistant_is_named(self):
        for code, page in self.pages.items():
            listed = re.findall(r"<b>([^<]+)</b> <span>([^<]+)</span>", page)
            self.assertEqual([app["name"] for app in facts.apps(code)], [name for name, _ in listed])
            for one in facts.assistants():
                self.assertIn(f">{one['name']}</li>", page)

    def test_the_install_lines_are_the_readmes(self):
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        for system, line in facts.LINES.items():
            self.assertIn(line, readme)
            self.assertTrue((ROOT / facts.SCRIPTS[system]).is_file())
            for page in self.pages.values():
                self.assertIn(line, page.replace("<wbr>", ""))

    def test_the_links_into_the_documents_lead_somewhere(self):
        for name, url in facts.LINKS.items():
            path, _, place = url.removeprefix(facts.REPOSITORY).removeprefix("/blob/main/").partition("#")
            if path and path != "/issues":
                self.assertTrue((ROOT / path).is_file(), name)
            if place:
                titles = re.findall(r"^#+ (.+)$", (ROOT / path).read_text(encoding="utf-8"), re.M)
                self.assertIn(place, [re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-") for title in titles])

    def test_the_tangle_has_as_many_lines_as_it_says(self):
        for page in self.pages.values():
            tangle = re.search(r'<h3>([^<]*)</h3>\s*<div class="web tangle".*?</svg>', page, re.S)
            names = re.findall(r"<li style", tangle[0])  # the assistants' come before the picture, the apps' after
            self.assertEqual(int(re.search(r"\d+", tangle[1])[0]), tangle[0].count("<path"))
            self.assertEqual(tangle[0].count("<path"), len(names) * 4)

    def test_it_says_it_is_unofficial(self):
        for code, page in self.pages.items():
            said = json.loads((SITE / "i18n" / f"{code}.json").read_text(encoding="utf-8"))
            for words in (said["unofficial"], *said["footer"]):
                self.assertIn(build.html.escape(words), page)

    def test_an_asset_is_named_after_what_is_in_it(self):
        self.assertRegex(self.names["style.css"], r"^assets/style\.[0-9a-f]{10}\.css$")
        style = (self.out / self.names["style.css"]).read_text(encoding="utf-8")
        self.assertIn(self.names["fonts/ubuntu-light.woff2"].removeprefix("assets/"), style)
        script = (self.out / self.names["page.js"]).read_text(encoding="utf-8")
        self.assertIn(f'"./{self.names["scenes.js"].removeprefix("assets/")}"', script)


class Facts(unittest.TestCase):
    def test_every_assistant_is_found(self):
        table = (ROOT / "src/clients/table.rs").read_text(encoding="utf-8")
        self.assertEqual(len(re.findall(r"color: \[0x", table)), len(facts.assistants()))

    def test_an_app_left_out_is_one_the_launcher_lists(self):
        self.assertLessEqual(facts.SOON, {app["id"] for app in facts.toml("assets/catalog.toml")["apps"]})


class Build(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def page(self, words: dict) -> build.Page:
        return build.Page("en", words, build.Assets(self.folder), "")

    def test_a_template_is_filled_in(self):
        page = self.page({"a": "1 < 2", "list": [["x", "y"], ["z", "w"]], "apps": [{"name": "One"}]})
        self.assertEqual("1 &lt; 2 y", page.fill("{{a}} {{list.0.1}}"))
        self.assertEqual("1x 2z ", page.fill("{{each list}}{{n}}{{.0}} {{end}}"))
        self.assertEqual("One", page.fill("{{each apps}}{{.name}}{{end}}"))

    def test_a_link_goes_where_its_name_says(self):
        self.assertEqual(f'<a href="{facts.REPOSITORY}/issues">Ask</a>.', self.page({"a": "[Ask](issues)."}).fill("{{a}}"))

    def test_what_is_missing_is_named(self):
        with self.assertRaisesRegex(KeyError, "en: nothing called no.such"):
            self.page({}).fill("{{no.such}}")
        with self.assertRaisesRegex(ValueError, "no asset gone.css"):
            self.page({}).fill("{{@gone.css}}")

    def test_a_new_language_of_the_panel_asks_for_its_page(self):
        with mock.patch.object(facts, "languages", return_value={"en": "English", "pl": "Polski"}):
            with self.assertRaisesRegex(FileNotFoundError, "translate site/i18n/en.json into site/i18n/pl.json"):
                build.build(self.folder / "out")

    def test_it_empties_only_a_folder_it_built(self):
        (self.folder / "mine.txt").write_text("keep", encoding="utf-8")
        for out in (self.folder, ROOT, SITE, SITE / "out"):
            with self.assertRaisesRegex(ValueError, "refusing to build"):
                build.build(out)
        self.assertTrue((self.folder / "mine.txt").is_file())


class Checks(unittest.TestCase):
    """Each mistake is caught."""

    def problems(self, body: str, **files: bytes) -> str:
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            (out / "index.html").write_text(body, encoding="utf-8")
            for name, data in files.items():
                (out / name.replace("_", ".")).write_bytes(data)
            return "\n".join(check.check_page(out, "index.html"))

    def test_a_good_page_has_none(self):
        self.assertEqual("", self.problems('<h1 id="a">A</h1><a href="#a">A</a><img src="a.webp" alt="A">', a_webp=b"1"))

    def test_mistakes(self):
        for body, said in (
            ('<a href="gone.html">', "leads to gone.html, which isn't there"),
            ('<a href="#gone">', "nothing there is called #gone"),
            ('<a href="/style.css">', "starts at the address's root"),
            ('<script src="https://example.com/a.js"></script>', "loads https://example.com/a.js from another site"),
            ('<img src="index.html">', "nothing says what index.html shows"),
            ('<img src="index.html" alt="">', "nothing says what index.html shows"),
            ('<p id="a"></p><p id="a"></p>', "two things are called #a"),
            ("<p>{{title}}</p>", "was not filled in"),
        ):
            with self.subTest(body):
                self.assertIn(said, self.problems(body))

    def test_weight(self):
        self.assertIn("the first screen is 500 KB", self.problems('<img src="a.webp" alt="A">', a_webp=bytes(500_000)))
        self.assertNotIn("first screen", self.problems('<img src="a.webp" alt="A" loading="lazy">', a_webp=bytes(500_000)))
        self.assertIn("the page is 800 KB", self.problems('<img src="a.webp" alt="A" loading="lazy">', a_webp=bytes(800_000)))

    def test_words(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "i18n").mkdir()
            for code, table in (("en", {"a": ["1", "[2](issues)"], "b": "x"}), ("it", {"a": ["1", "2"], "b": " ", "c": "y"})):
                (Path(folder) / "i18n" / f"{code}.json").write_text(json.dumps(table), encoding="utf-8")
            self.assertEqual(["i18n/it.json: a doesn't have English's links", "i18n/it.json: b isn't made as in English", "i18n/it.json: c isn't made as in English"], check.check_words(Path(folder)))


class Style(unittest.TestCase):
    """The look's rules: flat, every colour named, and text that can be read by day and by night."""

    # What is written on what.
    PAIRS = [
        ("on-sky", "sky"), ("on-sky-soft", "sky"), ("on-go", "go"), ("on-go", "go-hover"), ("on-sea", "sea"), ("on-sea-soft", "sea"), ("on-sea-note", "sea"),
        ("on-sea", "bubble"), ("on-sea", "bubble-hover"), ("on-sea-note", "bubble"), ("on-sea", "answer"), ("on-sea-note", "answer"), ("ink", "ivory"),
        ("strong", "paper"), ("text", "paper"), ("muted", "paper"), ("ink", "jade"), ("on-jade-soft", "jade"), ("ink", "jade-deep"), ("strong", "field"), ("paper", "strong"), ("strong", "wash"),
    ]

    @classmethod
    def setUpClass(cls):
        cls.css = re.sub(r"/\*.*?\*/", "", (SITE / "style.css").read_text(encoding="utf-8"), flags=re.S)
        cls.colours = {name: (day, night or day) for name, day, night in re.findall(r"--([\w-]+): (?:light-dark\()?(#\w{6})(?:, (#\w{6})\))?;", cls.css)}

    def test_flat(self):
        self.assertNotIn("gradient", self.css)

    def test_every_name_used_has_a_value(self):
        self.assertEqual(set(), {name for name, default in re.findall(r"var\(--([\w-]+)(,)?", self.css) if not default and f"--{name}:" not in self.css} - {"c"})

    def test_text_can_be_read(self):
        def light(colour: str) -> float:
            parts = [int(colour[i:i + 2], 16) / 255 for i in (1, 3, 5)]
            return sum(w * (p / 12.92 if p <= 0.04045 else ((p + 0.055) / 1.055) ** 2.4) for w, p in zip((0.2126, 0.7152, 0.0722), parts))

        for text, ground in self.PAIRS:
            for i, theme in enumerate(("day", "night")):
                a, b = sorted((light(self.colours[text][i]), light(self.colours[ground][i])))
                self.assertGreaterEqual(round((b + 0.05) / (a + 0.05), 2), 4.5, f"{text} on {ground}, by {theme}")


if __name__ == "__main__":
    unittest.main()
