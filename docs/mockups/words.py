"""What the landing page says, in each language of the app, for the mockup and the moving sketch.

The apps, their descriptions and the assistants come from the repository: assets/catalog.toml and
extra-apps.toml, assets/lang/<language>.toml and src/clients/table.rs.
"""

import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOON = {"loopcraft", "boxcraft"}  # in the launcher's list, but with test versions only so far
LANGUAGES = {"en": "English", **{f.stem: tomllib.loads(f.read_text(encoding="utf-8"))["name"] for f in sorted((ROOT / "assets/lang").glob("*.toml"))}}

RAW = "https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/"
LINES = {"Windows": f"irm {RAW}install.ps1 | iex", "Mac": f"curl -fsSL {RAW}install.sh | sh", "Linux": f"curl -fsSL {RAW}install.sh | sh"}

NUMBERS = {
    "en": {12: "Twelve", 13: "Thirteen", 20: "Twenty", 21: "Twenty-one", 22: "Twenty-two", 23: "Twenty-three", 24: "Twenty-four"},
    "it": {12: "Dodici", 13: "Tredici", 20: "Venti", 21: "Ventuno", 22: "Ventidue", 23: "Ventitré", 24: "Ventiquattro"},
}

WORDS = {
    "en": {
        "nav": ["The apps", "The panel", "Install", "Questions"],
        "title": "Ask your AI. It reaches for the right app.",
        "lead": "Craft MCP Hub connects PhotoCraft, VectorCraft and the other ArtCraft apps to the AI assistant on your computer. Say what you need: up it comes, with the tool and the work done.",
        "go": "Install it free", "how": "See how it works",
        "free": "For Windows, Mac and Linux. Free and open source.",
        "unofficial": "Unofficial: not made or endorsed by the ArtCraft team.",
        "sleep": "Let it sleep", "wake": "Wake it", "theme": "Light or dark",
        "try": "Try asking:", "you": "You", "assistant": "Your assistant",
        "asks": [
            ["Draw a badge", "In VectorCraft, make a round badge that says “Open Saturday”, in our green, and save it on my Desktop.",
             "Done: badge.svg is on your Desktop. Shall I make a version for print too?"],
            ["Brighten photos", "In PhotoCraft, brighten the photos in my Holidays folder and save copies as JPG.",
             "Done: four brighter copies are in Holidays. The originals are as they were."],
            ["Update an invite", "In WordCraft, put the new date and the new address in the invitation.",
             "Done: both are in invitation.docx. Would you like it as a PDF too?"],
            ["Join PDFs", "In PdfCraft, join the three contracts into one PDF.",
             "Done: contracts.pdf has all three, one after the other."],
        ],
        "sheets": {"files": ["badge.svg", "Holidays", "invitation.docx", "contracts.pdf"], "badge": ["Open", "Saturday"],
                   "letter": ["You’re invited", "Saturday 9 January, 7 pm", "12 Harbour Street"], "contract": "Contract"},
        "apps": "{apps} apps within its reach.",
        "apps_lead": "Point at one, or tap it. One button adds them all to your assistants.",
        "who": "{assistants} assistants can call on it.",
        "who_note": "The assistant has to run on your computer. One that only runs in a web browser, like ChatGPT on the web, can’t reach your apps.",
        "steps": "What happens when you ask",
        "step": [
            ["You ask", "In any chat, name the app and say what you need."],
            ["The app wakes, out of sight", "It works without a window. Nothing pops up, and nothing has to be open."],
            ["The work is saved", "It goes where you said. Open it, or ask for changes."],
            ["The app goes back to sleep", "Ten minutes after the last chat that used it has gone, so it takes up no memory."],
        ],
        "panel": "See who is working on what.",
        "panel_lead": "The control panel shows your assistants, the apps they work in, and what needs you.",
        "points": [
            ["Your assistants", "Each has its own colour, with a line for each chat."],
            ["The apps in use", "A thick line is at work now. The bars show how busy each app was in the last hour."],
            ["What needs you", "A problem comes with the button that fixes it."],
            ["The other apps", "Ready for when a chat needs them, or off until you turn them on."],
        ],
        "facts": "You decide how far it goes.",
        "fact": [
            ["Choose the files", "An app can open any file you can, until you keep it to the folders you pick. A few apps can’t be kept to folders."],
            ["Watch it work", "Most apps can also work in their own window, open on your screen, so you can follow along and correct things by hand."],
            ["Share, or work apart", "Your chats share the same open documents. Ask one to work apart, and it gets a copy of the app of its own."],
            ["It stays on your computer", "The hub goes online only to check for a new version, to download what you install, and to refresh the list of apps when you ask."],
            ["Only your assistants get in", "Reaching the apps takes a private key kept on your computer, so a web page can’t drive them."],
            ["Easy to take away", "Your assistants’ settings are backed up before they change. Uninstalling leaves your apps and your files as they are."],
        ],
        "install": "Install it in four steps.",
        "systems": {
            "Windows": ["Open PowerShell", "Type PowerShell in the Start menu and open it.", "It’s in the Start menu.", "Tried on Windows with the real apps."],
            "Mac": ["Open Terminal", "Search for Terminal with Spotlight and open it.", "It’s in Applications.",
                    "On a Mac it passes its automatic tests, but it hasn’t been tried with the real apps yet. If you try it, tell us how it went."],
            "Linux": ["Open a terminal", "It’s in your app menu.", "It’s in your app menu.",
                      "On Linux it passes its automatic tests, but it hasn’t been tried with the real apps yet. If you try it, tell us how it went."],
        },
        "paste": ["Paste this line and press Enter", "It downloads the latest version, checks it, and puts it in your own folder."],
        "setup": ["Open Craft MCP Hub and press Set up everything", "The button adds every ArtCraft app it finds to your assistants."],
        "chat": ["Start a new chat in your assistant", "The apps are there. Name one, and ask."],
        "copy": "Copy", "copied": "Copied",
        "need": ["What you need", "Windows 10 or 11, a Mac, or Linux, at least one ArtCraft app, and an AI assistant on your computer. No administrator rights."],
        "tried": "Has it been tried?",
        "read": ["Rather read it first?", "The installer is a short script. Read it on GitHub, or see the other ways to install."],
        "questions": "Questions", "questions_lead": "Something else? Ask on GitHub.",
        "question": [
            ["Is it made by ArtCraft?", "No. Craft MCP Hub is an independent project. It isn’t made or endorsed by the ArtCraft team."],
            ["What does it cost?", "Nothing. It’s free and open source, under the MIT license."],
            ["Does it work with ChatGPT in the browser?", "No: a web page can’t reach the programs on your computer. It works with assistants that run on it, such as Claude Desktop, Codex, Cursor and VS Code."],
            ["Has it been tried on Mac and Linux?", "Not with the real apps yet. Its automatic tests pass on both."],
            ["Can I lose work?", "If a chat asks an app for nothing for 30 minutes, the app stops, and what wasn’t saved is lost. Ask your assistant to save as it goes."],
            ["What is MCP?", "The standard way AI assistants reach other programs. You don’t need to know anything about it."],
            ["Something isn’t working. What now?", "In the panel, open the app’s menu in Details and choose Diagnose. It checks each step and says how to fix what is wrong."],
        ],
        "footer": ["Craft MCP Hub is unofficial.", "It isn’t made or endorsed by the ArtCraft team. ArtCraft and the names of the apps belong to their owners, and are used here only to say what this tool works with."],
        "links": ["GitHub", "Technical details", "What’s new", "Security", "MIT license", "Report a problem"],
        "made": "Made by Andrian Leah. The octopus is by Roccobot.",
        "missing": ["There’s no page here.", "The address may be old, or mistyped.", "Go to the start page"],
        "card": "Free and open source, for Windows, Mac and Linux. Unofficial.",
    },
    "it": {
        "nav": ["Le app", "Il pannello", "Installazione", "Domande"],
        "title": "Chiedi all’AI. L’app giusta viene a galla.",
        "lead": "Craft MCP Hub collega PhotoCraft, VectorCraft e le altre app ArtCraft all’assistente AI sul tuo computer. Di’ cosa ti serve: dal fondo arrivano lo strumento e il lavoro finito.",
        "go": "Installalo gratis", "how": "Come funziona",
        "free": "Per Windows, Mac e Linux. Gratuito e open source.",
        "unofficial": "Non ufficiale: non è fatto né approvato dal team di ArtCraft.",
        "sleep": "Fallo dormire", "wake": "Sveglialo", "theme": "Chiaro o scuro",
        "try": "Prova a chiedere:", "you": "Tu", "assistant": "Il tuo assistente",
        "asks": [
            ["Disegna una spilla", "In VectorCraft, crea una spilla rotonda con scritto “Aperto sabato”, nel nostro verde, e salvala sul Desktop.",
             "Fatto: spilla.svg è sul tuo Desktop. Ne preparo anche una versione per la stampa?"],
            ["Schiarisci le foto", "In PhotoCraft, schiarisci le foto della cartella Vacanze e salvane una copia in JPG.",
             "Fatto: in Vacanze ci sono quattro copie più luminose. Gli originali sono rimasti com’erano."],
            ["Aggiorna un invito", "In WordCraft, metti nell’invito la nuova data e il nuovo indirizzo.",
             "Fatto: sono tutti e due in invito.docx. Lo vuoi anche in PDF?"],
            ["Unisci i PDF", "In PdfCraft, unisci i tre contratti in un solo PDF.",
             "Fatto: contratti.pdf li contiene tutti e tre, uno dopo l’altro."],
        ],
        "sheets": {"files": ["spilla.svg", "Vacanze", "invito.docx", "contratti.pdf"], "badge": ["Aperto", "sabato"],
                   "letter": ["Sei dei nostri?", "Sabato 9 gennaio, ore 19", "Via del Porto 12"], "contract": "Contratto"},
        "apps": "{apps} app a portata di tentacolo.",
        "apps_lead": "Passa il mouse su una, o toccala. Un solo pulsante le aggiunge tutte ai tuoi assistenti.",
        "who": "{assistants} assistenti possono chiamarlo.",
        "who_note": "L’assistente deve girare sul tuo computer. Uno che gira solo nel browser, come ChatGPT sul web, non può raggiungere le tue app.",
        "steps": "Cosa succede quando chiedi",
        "step": [
            ["Tu chiedi", "In una chat qualsiasi, di’ quale app usare e cosa ti serve."],
            ["L’app si sveglia, senza farsi vedere", "Lavora senza finestra. Non compare niente, e non devi tenere aperto niente."],
            ["Il lavoro è salvato", "È dove hai detto tu. Aprilo, o chiedi delle modifiche."],
            ["L’app torna a dormire", "Dieci minuti dopo che se n’è andata l’ultima chat che la usava, così non occupa memoria."],
        ],
        "panel": "Guarda chi lavora a cosa.",
        "panel_lead": "Il pannello di controllo mostra i tuoi assistenti, le app in cui lavorano e quello che ha bisogno di te.",
        "points": [
            ["I tuoi assistenti", "Ognuno ha il suo colore, con una linea per ogni chat."],
            ["Le app in uso", "Una linea spessa sta lavorando adesso. Le barre dicono quanto ha lavorato ogni app nell’ultima ora."],
            ["Cosa ha bisogno di te", "Ogni problema arriva con il pulsante che lo risolve."],
            ["Le altre app", "Pronte per quando servono a una chat, o spente finché non le accendi."],
        ],
        "facts": "Decidi tu fin dove arriva.",
        "fact": [
            ["Scegli i file", "Un’app può aprire qualsiasi file a cui hai accesso, finché non la limiti alle cartelle che scegli. Alcune app non si possono limitare."],
            ["Guardala lavorare", "La maggior parte delle app può lavorare anche nella sua finestra, aperta sul tuo schermo: segui il lavoro e correggi a mano."],
            ["Insieme, o per conto suo", "Le tue chat condividono gli stessi documenti aperti. Chiedi a una di lavorare per conto suo, e avrà una copia dell’app tutta per sé."],
            ["Resta sul tuo computer", "L’hub va online solo per vedere se c’è una nuova versione, per scaricare quello che installi e per aggiornare l’elenco delle app quando lo chiedi."],
            ["Entrano solo i tuoi assistenti", "Per raggiungere le app serve una chiave privata che resta sul tuo computer, quindi una pagina web non può comandarle."],
            ["Facile da togliere", "Prima di cambiare le impostazioni dei tuoi assistenti ne fa una copia. Se lo disinstalli, le tue app e i tuoi file restano come sono."],
        ],
        "install": "Installalo in quattro passi.",
        "systems": {
            "Windows": ["Apri PowerShell", "Scrivi PowerShell nel menu Start e aprilo.", "Lo trovi nel menu Start.", "Provato su Windows con le app vere."],
            "Mac": ["Apri Terminale", "Cerca Terminale con Spotlight e aprilo.", "Lo trovi in Applicazioni.",
                    "Su Mac supera i test automatici, ma non è ancora stato provato con le app vere. Se lo provi, raccontaci com’è andata."],
            "Linux": ["Apri un terminale", "È nel menu delle applicazioni.", "Lo trovi nel menu delle applicazioni.",
                      "Su Linux supera i test automatici, ma non è ancora stato provato con le app vere. Se lo provi, raccontaci com’è andata."],
        },
        "paste": ["Incolla questa riga e premi Invio", "Scarica l’ultima versione, la controlla e la mette nella tua cartella personale."],
        "setup": ["Apri Craft MCP Hub e premi Configura tutto", "Il pulsante aggiunge ai tuoi assistenti tutte le app ArtCraft che trova."],
        "chat": ["Inizia una nuova chat con il tuo assistente", "Le app sono lì. Nominane una, e chiedi."],
        "copy": "Copia", "copied": "Copiato",
        "need": ["Cosa ti serve", "Windows 10 o 11, un Mac o Linux, almeno un’app ArtCraft e un assistente AI sul tuo computer. Non servono permessi di amministratore."],
        "tried": "È stato provato?",
        "read": ["Vuoi leggerlo prima?", "L’installazione è un breve script. Leggilo su GitHub, o guarda gli altri modi per installare."],
        "questions": "Domande", "questions_lead": "Vuoi sapere altro? Chiedi su GitHub.",
        "question": [
            ["È fatto da ArtCraft?", "No. Craft MCP Hub è un progetto indipendente. Non è fatto né approvato dal team di ArtCraft."],
            ["Quanto costa?", "Niente. È gratuito e open source, con licenza MIT."],
            ["Funziona con ChatGPT nel browser?", "No: una pagina web non può raggiungere i programmi sul tuo computer. Funziona con gli assistenti che girano sul computer, come Claude Desktop, Codex, Cursor e VS Code."],
            ["È stato provato su Mac e Linux?", "Non ancora con le app vere. I test automatici passano su tutti e due."],
            ["Posso perdere del lavoro?", "Se per 30 minuti una chat non chiede niente a un’app, l’app si ferma, e quello che non era salvato va perso. Chiedi al tuo assistente di salvare man mano."],
            ["Cos’è MCP?", "Il modo standard in cui gli assistenti AI raggiungono gli altri programmi. Non ti serve saperne niente."],
            ["Qualcosa non funziona. E adesso?", "Nel pannello, apri il menu dell’app in Dettagli e scegli Diagnosi. Controlla ogni passaggio e dice come sistemare quello che non va."],
        ],
        "footer": ["Craft MCP Hub non è ufficiale.", "Non è fatto né approvato dal team di ArtCraft. ArtCraft e i nomi delle app appartengono ai loro proprietari, e sono usati qui solo per dire con cosa funziona questo strumento."],
        "links": ["GitHub", "Dettagli tecnici", "Novità", "Sicurezza", "Licenza MIT", "Segnala un problema"],
        "made": "Fatto da Andrian Leah. Il polpo è di Roccobot.",
        "missing": ["Qui non c’è nessuna pagina.", "L’indirizzo potrebbe essere vecchio, o scritto male.", "Vai alla pagina iniziale"],
        "card": "Gratuito e open source, per Windows, Mac e Linux. Non ufficiale.",
    },
}


def apps():
    """(id, name, colour, {language: description}) of each app with a stable release, in the launcher's order."""
    said = {code: tomllib.loads((ROOT / f"assets/lang/{code}.toml").read_text(encoding="utf-8"))["text"] for code in LANGUAGES if code != "en"}
    found = []
    for name in ("catalog.toml", "extra-apps.toml"):
        for app in tomllib.loads((ROOT / "assets" / name).read_text(encoding="utf-8"))["apps"]:
            if app["id"] not in SOON:
                found.append((app["id"], app["name"], "#%02X%02X%02X" % tuple(app["color"]), {"en": app["tagline"], **{c: t[app["tagline"]] for c, t in said.items()}}))
    return found


def assistants():
    table = (ROOT / "src/clients/table.rs").read_text(encoding="utf-8")
    found = re.findall(r'id: (?:"([^"]+)"|\w+),\s*name: "([^"]+)",.*?color: \[0x(\w\w), 0x(\w\w), 0x(\w\w)\]', table, re.S)
    return [(name.lower().replace(" ", "-"), name, f"#{r}{g}{b}") for _, name, r, g, b in found]


def words(code):
    """The page's words in a language, with today's numbers in them."""
    numbers = {"apps": NUMBERS[code][len(apps())], "assistants": NUMBERS[code][len(assistants())]}
    said = dict(WORDS[code])
    for key in ("apps", "who"):
        said[key] = said[key].format(**numbers)
    return said


def shape(value):
    """What a language must have like the others: the keys, and how many of each."""
    if isinstance(value, dict):
        return {k: shape(v) for k, v in value.items()}
    return [shape(v) for v in value] if isinstance(value, list) else "text"


assert set(WORDS) == set(LANGUAGES), f"the page's languages must be the app's: {sorted(LANGUAGES)}"
assert all(shape(WORDS[code]) == shape(WORDS["en"]) for code in WORDS), "a language says more or less than English"
