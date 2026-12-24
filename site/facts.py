"""What the page takes from the repository, so it can't say something the app doesn't.

The languages are the control panel's (assets/lang), the apps and what they do are the launcher's and ours
(assets/catalog.toml, assets/extra-apps.toml), the assistants are src/clients/table.rs.
"""

import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = "https://github.com/AndrianLeah/craft-mcp-hub"
RAW = "https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/"

# In the launcher's list, but with test versions only so far: an app goes from here once it has a stable release.
SOON = {"loopcraft", "boxcraft"}

# What to paste on each system, and the script it runs.
LINES = {"Windows": f"irm {RAW}install.ps1 | iex", "Mac": f"curl -fsSL {RAW}install.sh | sh", "Linux": f"curl -fsSL {RAW}install.sh | sh"}
SCRIPTS = {"Windows": "install.ps1", "Mac": "install.sh", "Linux": "install.sh"}

# Where the page's links go, by the name the words use for them.
LINKS = {
    "github": REPOSITORY,
    "technical": f"{REPOSITORY}/blob/main/TECHNICAL.md",
    "fits": f"{REPOSITORY}/blob/main/TECHNICAL.md#how-it-fits-together",
    "ways": f"{REPOSITORY}/blob/main/TECHNICAL.md#install-in-detail",
    "assistants": f"{REPOSITORY}/blob/main/TECHNICAL.md#ai-clients",
    "news": f"{REPOSITORY}/blob/main/CHANGELOG.md",
    "security": f"{REPOSITORY}/blob/main/SECURITY.md",
    "license": f"{REPOSITORY}/blob/main/LICENSE",
    "issues": f"{REPOSITORY}/issues",
    **{f"script-{system.lower()}": f"{REPOSITORY}/blob/main/{script}" for system, script in SCRIPTS.items()},
}


def toml(path: str) -> dict:
    return tomllib.loads((ROOT / path).read_text(encoding="utf-8"))


def languages() -> dict[str, str]:
    """Each language's code and own name, English first."""
    return {"en": "English", **{file.stem: toml(f"assets/lang/{file.name}")["name"] for file in sorted((ROOT / "assets/lang").glob("*.toml"))}}


def apps(language: str) -> list[dict]:
    """Each app with a stable release, in the launcher's order, with what it is for in `language`."""
    said = {} if language == "en" else toml(f"assets/lang/{language}.toml")["text"]
    listed = toml("assets/catalog.toml")["apps"] + toml("assets/extra-apps.toml")["apps"]
    return [{"id": app["id"], "name": app["name"], "colour": "#%02X%02X%02X" % tuple(app["color"]), "what": said.get(app["tagline"], app["tagline"])}
            for app in listed if app["id"] not in SOON]


def assistants() -> list[dict]:
    table = (ROOT / "src/clients/table.rs").read_text(encoding="utf-8")
    found = re.findall(r'\bid: (?:"[^"]+"|\w+),\s*name: "([^"]+)",.*?color: \[0x(\w\w), 0x(\w\w), 0x(\w\w)\]', table, re.S)
    return [{"id": name.lower().replace(" ", "-"), "name": name, "colour": f"#{r}{g}{b}".upper()} for name, r, g, b in found]
