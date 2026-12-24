"""Takes the still pictures of the octopus, which stand in for the moving one where a browser runs no scripts.

    python site/tools/stills.py

It builds the site, opens it in Chrome without a window and with reduced motion, so the octopus is in its finished
pose, and saves what its canvas holds in site/img: wide and narrow, by day and by night, in each language. Run it
again when scenes.js, arm.js or a sheet changes. It needs Chrome and two packages: pip install websockets pillow.
"""

import asyncio
import base64
import functools
import http.server
import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import urllib.request
from pathlib import Path

import websockets
from PIL import Image

SITE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SITE))
import build  # noqa: E402
import facts  # noqa: E402

CHROME = os.environ.get("CHROME", r"C:\Program Files\Google\Chrome\Application\chrome.exe")
# name: (window, pixels for each of the page's, how much of the scene: above the water and below it)
SIZES = {"wide": ((1440, 900), 1, (760, 95)), "narrow": ((390, 844), 2, (400, 50))}

TAKE = """(async () => {
  await document.fonts.ready;
  await new Promise(done => setTimeout(done, 700));
  const from = document.querySelector(".hero canvas"), sea = document.querySelector(".sea").offsetTop, d = %d, [above, below] = %s;
  const to = Object.assign(document.createElement("canvas"), { width: from.width, height: (above + below) * d });
  to.getContext("2d").drawImage(from, 0, (above - sea) * d);
  return to.toDataURL("image/png");
})()"""


async def take(port: int, address: str) -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        chrome = subprocess.Popen([CHROME, "--headless=new", "--hide-scrollbars", f"--remote-debugging-port={port}", f"--user-data-dir={folder}", "about:blank"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(80):
                try:
                    tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json"))
                    break
                except OSError:
                    await asyncio.sleep(0.1)
            async with websockets.connect(next(tab["webSocketDebuggerUrl"] for tab in tabs if tab["type"] == "page"), max_size=None) as line:
                n = 0

                async def send(method: str, **params) -> dict:
                    nonlocal n
                    n += 1
                    await line.send(json.dumps({"id": n, "method": method, "params": params}))
                    while (answer := json.loads(await line.recv())).get("id") != n:
                        pass
                    return answer["result"]

                await send("Page.enable")
                for language in facts.languages():
                    for size, ((width, height), scale, parts) in SIZES.items():
                        await send("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=scale, mobile=False)
                        for theme in ("light", "dark"):
                            await send("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}, {"name": "prefers-color-scheme", "value": theme}])
                            await send("Page.navigate", url=address + build.folder(language))
                            await asyncio.sleep(0.6)
                            drawn = (await send("Runtime.evaluate", expression=TAKE % (scale, json.dumps(parts)), awaitPromise=True, returnByValue=True))["result"]["value"]
                            out = SITE / "img" / f"still-{size}-{theme}-{language}.webp"
                            Image.open(io.BytesIO(base64.b64decode(drawn.split(",")[1]))).save(out, lossless=True, quality=100, method=6)
                            print(out.name, out.stat().st_size // 1024, "KB")
        finally:
            chrome.kill()
            chrome.wait()


def main() -> None:
    with tempfile.TemporaryDirectory() as folder:
        for language in facts.languages():  # a new language has none yet, and the build wants them
            for size in SIZES:
                for theme in ("light", "dark"):
                    still = SITE / "img" / f"still-{size}-{theme}-{language}.webp"
                    if not still.exists():
                        Image.new("RGBA", (1, 1)).save(still)
        build.build(Path(folder) / "site")
        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(Path(folder) / "site"))
        handler.func.log_message = lambda *_: None
        handler.func.extensions_map[".js"] = "text/javascript"  # some Windows computers call it plain text
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        asyncio.run(take(9471, f"http://127.0.0.1:{server.server_port}/"))
        server.shutdown()


if __name__ == "__main__":
    main()
