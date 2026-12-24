<p align="center">
  <img src="assets/icons/linux/hicolor/scalable/apps/craft-mcp-hub.svg" width="168" alt="Craft MCP Hub: an engraved octopus on jade green">
</p>

<h1 align="center">Craft MCP Hub</h1>

<p align="center">
  <strong>Ask your AI assistant to work in the <a href="https://getartcraft.com">ArtCraft</a> apps.</strong>
</p>

<p align="center">
  <a href="https://github.com/AndrianLeah/craft-mcp-hub/actions/workflows/ci.yml"><img src="https://github.com/AndrianLeah/craft-mcp-hub/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
</p>

<p align="center">
  <a href="https://andrianleah.github.io/craft-mcp-hub/">Website</a> · <a href="#is-it-for-you">Is it for you?</a> · <a href="#install">Install</a> · <a href="#use-it">Use it</a> · <a href="TECHNICAL.md">Technical details</a> · <a href="CHANGELOG.md">What's new</a>
</p>

<p align="center">
  <em>Unofficial. This project is not affiliated with ArtCraft or its apps.</em>
</p>

---

Craft MCP Hub connects the ArtCraft apps (PhotoCraft, VectorCraft, FigCraft, WordCraft, LightCraft and the others) to the AI assistants on your computer, such as Claude, Claude Code, Codex, Cursor and VS Code. Then you just ask, and the assistant does it in the app: it edits the photo, draws the logo, fills in the document. You set it up once, with one button, for every app and every assistant.

> **You:** In VectorCraft, make a round badge that says "Open Saturday", in our green, and save it on my Desktop.
>
> **Your assistant:** Done: badge.svg is on your Desktop. Shall I make a version for print too?

![The control panel: an octopus at the water line, one of its arms for each chat, from the assistants on the left to the apps they work in on the right](docs/panel.webp)

## Is it for you?

Yes, if you have at least one ArtCraft app and an AI assistant that runs on your computer. For example:

- **You make images, layouts or documents**, and would rather describe what you need than click through it.
- **You have many files to handle the same way**: resize, convert, rename, fill in.
- **You already work with an AI assistant** and want it to reach your design apps too.

**Probably not for you if** your assistant only runs in a web browser (ChatGPT on the web, for example): it can't reach the programs on your computer.

## Why it's useful

- **One button for everything.** It finds your ArtCraft apps, adds them to every assistant you use, and keeps them all in step when you add an app or an assistant.
- **No app needs to stay open.** Each app works in the background, without a window, only while an assistant is using it. When you want to watch, it can work in the app open on your screen instead.
- **Nothing left running.** An app nobody is using stops by itself after a while, so it doesn't take up memory or keep the app from updating.
- **Your assistants can share, or work apart.** All your chats work on the same documents; ask one to work apart, and it gets a copy of the app of its own.
- **You choose which files.** Each app can open any file you can, or only the folders you pick.
- **Problems come with their fix.** When something goes wrong, the panel says what, and offers a button that fixes it.

It works through MCP, the standard way AI assistants reach other programs, but you don't need to know anything about it.

## Install

You need Windows 10 or 11, a Mac, or Linux, at least one ArtCraft app, and an AI assistant on your computer. No administrator rights are needed.

1. **Run the installer.**
   - **Windows:** open **PowerShell** (type "PowerShell" in the Start menu), paste this line and press Enter:

     ```powershell
     irm https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/install.ps1 | iex
     ```

   - **Mac and Linux:** open **Terminal**, paste this line and press Enter:

     ```sh
     curl -fsSL https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/install.sh | sh
     ```

2. **Open Craft MCP Hub**: from the Start menu on Windows, Applications on a Mac, the app menu on Linux.
3. **Press Set up everything.** It adds every ArtCraft app it finds to your assistants.
4. **Start a new chat** in your assistant: the apps are there.

What the installer does, and other ways to install: [Technical details](TECHNICAL.md#install-in-detail).

## Use it

Ask your assistant as you would ask a person, and name the app: *"In PhotoCraft, brighten the photos in my Holidays folder and save copies as JPG."* The first time in a chat, your assistant may ask whether it may use the app.

### The control panel

At the top it says what is happening in words, for example *"3 assistants are working in 4 apps"*, and what needs you, if anything.

**Overview** shows who is using what. Your assistants are on the left, each in a colour of its own, and the apps they work in are on the right. The octopus between them is the hub, and each chat is one of its arms, on both sides: thick and moving while it works (a request under way or in the last two minutes), thin when it used the app recently (half an hour, or the `quiet_stop_minutes` you set), dashed when the app has a problem. When nobody uses the apps, the octopus sleeps; if your system is set to show fewer animations, nothing moves. Each app shows how busy it was in the last hour. An app with a problem is tinted, and its one button fixes it, for example **Restart** or **Add to Codex**. The apps nobody is using wait below, grouped by what they wait for, in alphabetical order: **Turn off** the ready ones you don't need, **Turn on** or **Add** the others.

**+ Add an assistant** adds the apps to another assistant; click an assistant to take them out of it.

**Details** shows what runs for each app, who uses it, for how long and how much memory it takes, with every program the hub started for it. Search for an app at the top, or show only the apps in some states (in use, needing you, on, off, not added yet) or used by some assistants. Each app's **···** menu has the rest: **Turn off**, **Restart**, **Diagnose**, **Also with the app open**, **Remove**. Click an app in Overview to open it there.

The **···** at the top right acts on every app at once, and holds the language, the theme (light, dark, or as your system) and **Uninstall…**. Closing the panel stops nothing.

Using portable apps, or apps installed somewhere else? Press **Look in a folder…** under the apps not installed, and add the folder they are in.

### Watch it work in the app

The apps normally work without a window, so you see the result once it is saved. To watch your assistant as it works, and correct things by hand, open the app's **···** menu in **Details** and choose **Also with the app open**. Then say which one you mean in the chat, for example *"in FigCraft Live"*. The app opens on your screen the first time it is needed, and stays open until you close it. [Which apps can do this](TECHNICAL.md#live-servers).

### Two assistants, separate work

All your chats share each app: the same open documents, the same undo. So when your assistant starts working in an app another chat is busy in, it first asks you whether to wait for that one or to work apart. Working apart, it gets a copy of the app of its own, and another chat can join it by its name. You can also ask for it yourself: *"work apart in FigCraft"*. To bring a document across, save it, then open it in the other one.

### Which files the apps may use

Each app can open and save any file you can, until you keep it to some folders: press **Change…** next to its folders in **Details**. A few apps can't be kept to folders, and a few need a folder to reach another drive: [the details](TECHNICAL.md#files-the-apps-may-use).

### When nothing uses an app

Apps don't run longer than they are used:

- **Your assistant is done:** it can free the app at once, unless another chat is still using it. Ask it to *"free the app when you're done"* if it doesn't.
- **No chat for 10 minutes:** the app stops, and starts again by itself when a chat needs it.
- **A chat left open that asks nothing for 30 minutes:** the app stops anyway, because some assistants keep their chats connected for as long as they run. Anything unsaved in it is lost, and your assistant is told; its next request starts the app again. **Ask your assistant to save as it goes.**

Both times can be changed: [how](TECHNICAL.md#when-nothing-uses-an-app).

## Updates

The panel tells you when a new version is out. To update, run the install line again. [What's new](CHANGELOG.md).

## Uninstall

Choose **Uninstall…** in the panel's **···** menu. It shows what it will do and asks first, then takes the apps out of your assistants and removes Craft MCP Hub. Your ArtCraft apps and your files aren't touched.

## Something not working?

In **Details**, open the app's **···** menu and choose **Diagnose**: it checks each step and says how to fix what is wrong. If that doesn't help, [open an issue](https://github.com/AndrianLeah/craft-mcp-hub/issues) and paste what Diagnose reports. Read it first: it lists folders on your computer.

## Safe by design

- **It stays on your computer.** It talks to the internet only to check for a new version, once a day, to download what you install, and to get the current list of apps when you ask for it.
- **Only your assistants get in.** Reaching the apps takes a private key kept on your computer, so a web page can't drive them.
- **Downloads are checked** before anything is installed.
- **Your assistants' settings are backed up** before they are changed, and only the hub's own entries are changed.

How each part is protected, and the limits: [Technical details](TECHNICAL.md#security).

## Languages

The panel is in English and Italian, and follows your system's language; its **···** menu changes it. To add a language: [Technical details](TECHNICAL.md#the-panels-language).

## More

- [Technical details](TECHNICAL.md): how it works inside, the command line, every setting, security, building it yourself.
- [Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md) · [MIT license](LICENSE)

The icon, an engraved octopus, was made by [Roccobot](https://github.com/Roccobot) with ChatGPT Astra 6.2 Max; its files and sources are in [`assets/icons`](assets/icons).

ArtCraft and the names of its apps belong to their owner, and are used here only to say what this tool works with. [`assets/catalog.toml`](assets/catalog.toml) is a trimmed snapshot of the app catalog the ArtCraft launcher publishes, and [`assets/launcher-catalog-public-key.pem`](assets/launcher-catalog-public-key.pem) the key it is signed with, from the [ArtCraft launcher](https://github.com/storytold/craft-launcher).
