// The page for a wrong address, in the reader's language: the address's, else the browser's. The octopus sleeps, and brings nothing.
import { start } from "./scenes.js";

const $ = q => document.querySelector(q), root = document.documentElement, data = JSON.parse($("#data").textContent);
const said = code => Object.hasOwn(data.missing, code) && code;
const code = location.pathname.split("/").map(said).find(Boolean) || said(navigator.language.slice(0, 2)) || "en", { missing, page, home } = data.missing[code];
root.lang = code;
document.title = `${missing[0]} ${page}`;
[$("h1").textContent, $(".lead").textContent, $(".go").textContent] = missing;
$(".go").href = $(".brand").href = home;

const dark = matchMedia("(prefers-color-scheme: dark)");
const scenes = start(data, () => (root.dataset.theme ? root.dataset.theme === "dark" : dark.matches));
dark.addEventListener("change", scenes.paint);
