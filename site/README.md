# The landing page

<https://andrianleah.github.io/craft-mcp-hub/>, made from this folder and published by [`pages.yml`](../.github/workflows/pages.yml) when it changes on `main`. It needs no packages: Python 3.11 or later builds it, and Node 22 or later runs the scripts' tests.

```sh
python -I site/build.py                       # builds it into target/site
python -I site/check.py target/site           # links, words for pictures, weight, languages
python -I -m unittest discover -s site        # what it says, how it is built
node --test "site/tests/*.test.mjs"           # the scripts
```

To look at it, serve `target/site` (`python -m http.server -d target/site`): opened as a file, its scripts don't run.

## What is where

- **[`index.html`](index.html)** is the page, in no language: `{{title}}` is a line of its words, `{{each step}}…{{.0}}…{{end}}` repeats for each of a list, `{{@style.css}}` is a file of this folder. **[`404.html`](404.html)** is the page for a wrong address.
- **[`i18n/`](i18n)** has the words, a file for each language. `[Ask on GitHub](issues)` is a link; the addresses are in `facts.py`.
- **[`facts.py`](facts.py)** takes the apps, the assistants and the languages from the app's own files, so nobody has to copy them here. An app with test versions only is left out by name, in `SOON`.
- **[`style.css`](style.css)** has the look, by day and by night. **[`page.js`](page.js)** has the page's controls, **[`scenes.js`](scenes.js)** the octopus and its arms, **[`arm.js`](arm.js)** how one arm bends. The page says everything without them: `img/still-*.webp` stand in for the octopus where scripts don't run, and with "reduce motion" on it stands still.

## A new language

The page is in the languages of the control panel. When one is added to [`assets/lang`](../assets/lang), the build stops until its page is here:

1. Copy [`i18n/en.json`](i18n/en.json) to `i18n/<code>.json` and translate it, the number words too. Leave the names in round brackets after a link as they are.
2. Make its pictures: `panel-*` and `sheet-*` as below, then the stills (`python site/tools/stills.py`), then its social card, `card-<code>.jpg`.

## The pictures

The design is [`docs/mockups/landing.figcraft`](../docs/mockups/landing.figcraft), made by [`landing.py`](../docs/mockups/landing.py), which takes the words from here. Two parts came after it and are only in the page: why a hub, and the three ways to work. The panel's pictures are newer than the ones in it.

- `sheet-*` are the design's sheets, 720 × 800: `landing.py <work folder> sheets`.
- `card-*` are its social cards, 1280 × 640, from its page Screens.
- `panel-*` are the panel's own pictures of its `readme` scene: `CRAFTHUB_PANEL_DEMO=readme`, with `CRAFTHUB_PANEL_SCREENSHOT`, `CRAFTHUB_PANEL_THEME`, `CRAFTHUB_LANG` and `CRAFTHUB_PANEL_SIZE=480x900` for the narrow ones ([how](../CONTRIBUTING.md#trying-a-change-without-touching-your-own-setup)). The numbers on them are placed in `style.css` (`.spot-1` to `.spot-4`): move them when the panel's rows move.
- `head.webp` is the icon's octopus down to its eye, and `icon.webp`, `touch.png` and, for small sizes, `mark.svg` are the icon ([credits](../assets/icons/README.md)).
- The type is Ubuntu, the panel's own, with only the letters of Western languages ([license](fonts/UFL.txt)).
