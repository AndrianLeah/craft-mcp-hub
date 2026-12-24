// What the visitor chose, and what can be guessed for them. Nothing here touches the page, so it can be tested alone.

// The system to show the installation for. A phone says nothing about the computer, so it gets the first.
export function systemOf(platform, agent = "") {
  if (/android|iphone|ipad|ipod/i.test(agent)) return "windows";
  if (/mac/i.test(platform)) return "mac";
  if (/linux|x11|cros|chrome ?os|bsd/i.test(platform)) return "linux";
  return "windows";
}

// Kept between visits where the browser allows it; the page works the same where it doesn't.
export function recall(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}
export function keep(key, value) {
  try { localStorage.setItem(key, value); } catch { /* a private window */ }
}

// A picture made for the dark, said by the system or chosen here: `media` as the page has it, `theme` as chosen (or nothing).
export function mediaFor(media, theme) {
  return theme ? media.replace("(prefers-color-scheme: dark)", theme === "dark" ? "(min-width: 0px)" : "(max-width: 0px)") : media;
}
