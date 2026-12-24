"""The landing page's words, for its mockup: the page's own (site/i18n), and what it takes from the app (site/facts.py)."""

import json
import re
import sys
from pathlib import Path

SITE = Path(__file__).resolve().parents[2] / "site"
sys.path.insert(0, str(SITE))
import facts  # noqa: E402

LANGUAGES, LINES = facts.languages(), facts.LINES


def apps():
    """(id, name, colour, {language: description}) of each app on the page."""
    said = {code: {app["id"]: app["what"] for app in facts.apps(code)} for code in LANGUAGES}
    return [(app["id"], app["name"], app["colour"], {code: said[code][app["id"]] for code in LANGUAGES}) for app in facts.apps("en")]


def assistants():
    return [(one["id"], one["name"], one["colour"]) for one in facts.assistants()]


def words(code):
    """The page's words in a language, with today's numbers in them; its links are plain words here."""
    said = json.loads(re.sub(r"\[([^\]\"]+)\]\([\w-]+\)", r"\1", (SITE / "i18n" / f"{code}.json").read_text(encoding="utf-8")))
    numbers = {"apps": str(len(facts.apps(code))), "assistants": str(len(facts.assistants()))}
    numbers = {key: said["numbers"].get(number, number) for key, number in numbers.items()}
    return {**said, "apps": said["apps"].format(**numbers), "who": said["who"].format(**numbers)}
