// The page's own controls: light or dark, the system to install on, copying the line. The octopus is in scenes.js.
import { keep, mediaFor, recall, systemOf } from "./choices.js";
import { start } from "./scenes.js";

const $ = (q, e = document) => e.querySelector(q), $$ = (q, e = document) => [...e.querySelectorAll(q)];
const root = document.documentElement, data = JSON.parse($("#data").textContent);
const dark = matchMedia("(prefers-color-scheme: dark)");
const isDark = () => (root.dataset.theme ? root.dataset.theme === "dark" : dark.matches);

const scenes = start(data, isDark, recall("asleep") === "yes");

// Light or dark: the system's, until one is chosen.
const themed = [...$$("source[media*=prefers-color-scheme]"), ...$$("meta[media]")].map(el => [el, el.media]);
function showTheme() {
  const theme = root.dataset.theme;
  for (const [el, media] of themed) {
    const day = el.tagName === "META" && media.includes("light"); // the day's colour of the browser's bar
    el.media = day && theme ? mediaFor("(prefers-color-scheme: dark)", theme === "dark" ? "light" : "dark") : mediaFor(media, theme);
  }
  scenes.paint();
}
$(".theme").addEventListener("click", () => {
  root.dataset.theme = isDark() ? "light" : "dark";
  keep("theme", root.dataset.theme);
  showTheme();
});
dark.addEventListener("change", scenes.paint);
if (root.dataset.theme) showTheme();

// Movement can be stopped, and stays so on the next visit.
const sleep = $(".sleep");
const label = () => { root.classList.toggle("asleep", scenes.asleep); sleep.textContent = data[scenes.asleep ? "wake" : "sleep"]; };
sleep.addEventListener("click", () => { scenes.rest(!scenes.asleep); keep("asleep", scenes.asleep ? "yes" : "no"); label(); });
label();

const mine = systemOf(navigator.userAgentData?.platform || navigator.platform || "", navigator.userAgent);
$(`#${mine}`).checked = true;

// Copying the line; where the browser doesn't allow it, the line is selected, ready for the keyboard.
for (const button of $$(".copy")) {
  let back;
  button.addEventListener("click", async () => {
    const code = $("code", button.parentElement);
    try {
      await navigator.clipboard.writeText(code.textContent);
    } catch {
      getSelection().selectAllChildren(code);
      return;
    }
    clearTimeout(back);
    button.textContent = $(".heard").textContent = data.copied;
    button.classList.add("done");
    back = setTimeout(() => { button.textContent = data.copy; $(".heard").textContent = ""; button.classList.remove("done"); }, 2500);
  });
}
