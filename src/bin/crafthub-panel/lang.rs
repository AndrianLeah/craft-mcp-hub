//! The control panel's languages: English as the code writes it, Italian built in, and any
//! language whose file is put in the hub's `lang` folder.
//!
//! A language file is TOML: the language's `name` as its speakers write it, and under `[text]`
//! each English text with its translation. Words in braces, such as `{name}`, are filled in by
//! the panel: they stay in the translation, wherever its sentence puts them. Text a file doesn't
//! translate is shown in English, so a file can be partial.
//!
//! The panel's own text is looked up as written (`tr!`). Text that comes from the hub itself, such
//! as an app's state or an error, is matched against the file's texts with words in braces too:
//! `"registered by {what}"` translates "registered by crafthub.exe".

use crafthub::config::Config;
use crafthub::{paths, sync};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

/// The languages that come with the panel, by code. English is the code's own.
const BUILT_IN: &[(&str, &str)] = &[("it", include_str!("../../../assets/lang/it.toml"))];

/// A language file.
#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    name: String,
    #[serde(default)]
    text: HashMap<String, String>,
}

/// A language the panel can be in: its code (`it`, the file's name) and its name (`Italiano`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    pub name: String,
    /// What is wrong with its file, when it can't be read, and on which line.
    pub broken: Option<Broken>,
}

impl Language {
    /// Whether the panel can be put in it: a broken file of one's own leaves the built-in one.
    pub fn usable(&self) -> bool {
        self.broken.is_none() || BUILT_IN.iter().any(|(code, _)| *code == self.code)
    }
}

/// What is wrong with a language file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub line: usize,
    pub why: String,
}

/// A part of a text with words to fill in.
#[derive(Debug, PartialEq)]
enum Part {
    Text(String),
    /// Words to fill in, by name.
    Words(String),
}

/// A translation with words to fill in, for matching text from the hub.
struct Pattern {
    english: Vec<Part>,
    translation: String,
    /// How much of the English is fixed: the more, the surer a match.
    fixed: usize,
}

/// The language the panel is in, unless it is English.
struct Catalog {
    code: String,
    text: HashMap<String, String>,
    /// The texts with words to fill in, surest first.
    patterns: Vec<Pattern>,
    /// What matching has translated already.
    matched: Mutex<HashMap<String, String>>,
}

static CURRENT: RwLock<Option<Catalog>> = RwLock::new(None);

/// The folder where people put language files of their own: `<code>.toml`.
pub fn folder() -> PathBuf {
    paths::lang_dir()
}

/// The language files in this folder, by code. A language is told by its code however the file's
/// name is written (`pt-BR.toml` is `pt-br`), which on some disks isn't the file's name.
fn files_in(folder: &Path) -> Vec<(String, PathBuf)> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut files: Vec<(String, PathBuf)> = files
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .filter_map(|path| Some((code_of(&path.file_stem()?.to_string_lossy()), path)))
        .collect();
    files.sort();
    files.dedup_by(|(code, _), (kept, _)| code == kept);
    files
}

/// A language file of one's own.
fn read_own(file: &Path) -> Result<File, Broken> {
    let text = fs::read_to_string(file).map_err(|error| Broken { line: 1, why: error.to_string() })?;
    toml::from_str(&text).map_err(|error| {
        let at = error.span().map_or(0, |span| span.start);
        Broken { line: text.bytes().take(at).filter(|byte| *byte == b'\n').count() + 1, why: error.message().to_string() }
    })
}

/// The language with this code, and what is wrong with a file of one's own for it.
fn read(code: &str, folder: &Path) -> (Option<File>, Option<Broken>) {
    let built_in = BUILT_IN.iter().find(|(known, _)| *known == code).and_then(|(_, text)| toml::from_str::<File>(text).ok());
    let own = files_in(folder).into_iter().find(|(own, _)| own == code).map(|(_, file)| read_own(&file));
    match (built_in, own) {
        // A file of one's own adds to the built-in one, or puts its own words in place of them.
        (Some(mut file), Some(Ok(own))) => {
            file.text.extend(own.text);
            if !own.name.is_empty() {
                file.name = own.name;
            }
            (Some(file), None)
        }
        (file, Some(Err(broken))) => (file, Some(broken)),
        (None, Some(Ok(own))) => (Some(own), None),
        (file, None) => (file, None),
    }
}

/// The languages there are: English, the built-in ones, and the files in [`folder`]; those that
/// can't be read too, with what is wrong.
pub fn available() -> Vec<Language> {
    available_in(&folder())
}

fn available_in(folder: &Path) -> Vec<Language> {
    let mut codes: Vec<String> = BUILT_IN.iter().map(|(code, _)| code.to_string()).collect();
    for (code, _) in files_in(folder) {
        if code != "en" && !codes.contains(&code) {
            codes.push(code);
        }
    }
    let mut languages: Vec<Language> = codes
        .into_iter()
        .map(|code| {
            let (file, broken) = read(&code, folder);
            let name = file.map(|file| file.name).filter(|name| !name.is_empty()).unwrap_or_else(|| code.clone());
            Language { code, name, broken }
        })
        .collect();
    languages.sort_by_key(|language| language.name.to_lowercase());
    languages.insert(0, Language { code: "en".to_string(), name: "English".to_string(), broken: None });
    languages
}

/// The language to start in: `CRAFTHUB_LANG`, else the one chosen in the panel (`language` in the
/// hub's settings), else the system's first language there is a translation for, else English.
pub fn initial() -> String {
    let chosen = std::env::var("CRAFTHUB_LANG").ok().filter(|code| !code.is_empty()).or_else(|| Config::load().language);
    let there: Vec<String> = available().into_iter().filter(Language::usable).map(|language| language.code).collect();
    match chosen {
        Some(code) => closest(&code, &there),
        None => sys_locale::get_locales().find_map(|locale| closest(&locale, &there)),
    }
    .unwrap_or_else(|| "en".to_string())
}

/// A language's code, as the panel tells languages apart: `pt-br` for `pt-BR` and `pt_BR`.
fn code_of(name: &str) -> String {
    name.replace('_', "-").to_lowercase()
}

/// The language to use for a code or a system's locale (`it-IT`, `it_IT.UTF-8`), of those there
/// are: that very one, else the language without its region.
fn closest(locale: &str, there: &[String]) -> Option<String> {
    let mut code = code_of(locale.split('.').next().unwrap_or_default());
    while !there.contains(&code) {
        code.truncate(code.rfind('-')?);
    }
    Some(code)
}

/// Puts the panel in the language with this code; English when there is no such language.
pub fn choose(code: &str) {
    let catalog = read(code, &folder()).0.filter(|_| code != "en").map(|file| Catalog::new(code, file));
    *sync::write(&CURRENT) = catalog;
}

/// The code of the language the panel is in.
pub fn current() -> String {
    sync::read(&CURRENT).as_ref().map_or_else(|| "en".to_string(), |catalog| catalog.code.clone())
}

/// The panel's own text, in its language.
pub fn text(english: &str) -> String {
    let current = sync::read(&CURRENT);
    match current.as_ref().and_then(|catalog| catalog.text.get(english)) {
        Some(translation) if !translation.is_empty() => translation.clone(),
        _ => english.to_string(),
    }
}

/// Fills in the words in braces.
pub fn fill(text: &str, words: &[(&str, &dyn Display)]) -> String {
    let mut filled = text.to_string();
    for (name, value) in words {
        filled = filled.replace(&format!("{{{name}}}"), &value.to_string());
    }
    filled
}

/// Text from the hub, in the panel's language: each line translated as it is, or by a translation
/// with words to fill in that it matches. As it was when there is none.
pub fn any(english: &str) -> String {
    let current = sync::read(&CURRENT);
    match current.as_ref() {
        Some(catalog) => catalog.lines(english),
        None => english.to_string(),
    }
}

impl Catalog {
    fn new(code: &str, file: File) -> Catalog {
        let mut patterns: Vec<Pattern> = file
            .text
            .iter()
            .filter(|(english, _)| english.contains('{'))
            .map(|(english, translation)| {
                let english = parts(english);
                let fixed = english.iter().map(|part| if let Part::Text(text) = part { text.chars().count() } else { 0 }).sum();
                Pattern { english, translation: translation.clone(), fixed }
            })
            // A text that is only words to fill in would match anything.
            .filter(|pattern| pattern.fixed >= 2)
            .collect();
        patterns.sort_by_key(|pattern| std::cmp::Reverse(pattern.fixed));
        Catalog { code: code.to_string(), text: file.text, patterns, matched: Mutex::new(HashMap::new()) }
    }

    fn lines(&self, english: &str) -> String {
        english.split('\n').map(|line| self.any(line, 0)).collect::<Vec<_>>().join("\n")
    }

    fn any(&self, english: &str, depth: usize) -> String {
        if let Some(translation) = self.text.get(english).filter(|translation| !translation.is_empty()) {
            return translation.clone();
        }
        if english.is_empty() || depth > 2 {
            return english.to_string();
        }
        if let Some(done) = sync::lock(&self.matched).get(english) {
            return done.clone();
        }
        let translated = self
            .patterns
            .iter()
            .find_map(|pattern| {
                let words = capture(&pattern.english, english)?;
                // What fills the words may have a translation of its own: "used by another program".
                let words: Vec<(&str, String)> = words.into_iter().map(|(name, value)| (name, self.any(value, depth + 1))).collect();
                let words: Vec<(&str, &dyn Display)> = words.iter().map(|(name, value)| (*name, value as &dyn Display)).collect();
                Some(fill(&pattern.translation, &words))
            })
            .unwrap_or_else(|| english.to_string());
        let mut matched = sync::lock(&self.matched);
        // Text with numbers in it is endless: start over now and then.
        if matched.len() > 4096 {
            matched.clear();
        }
        matched.insert(english.to_string(), translated.clone());
        translated
    }
}

/// A text cut into what is fixed and the words to fill in.
fn parts(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|close| open + close) else { break };
        if open > 0 {
            parts.push(Part::Text(rest[..open].to_string()));
        }
        parts.push(Part::Words(rest[open + 1..close].to_string()));
        rest = &rest[close + 1..];
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest.to_string()));
    }
    parts
}

/// What fills each word of `parts` in `text`, if `text` reads like it.
fn capture<'a, 'p>(parts: &'p [Part], text: &'a str) -> Option<Vec<(&'p str, &'a str)>> {
    let mut rest = text;
    let mut words = Vec::new();
    let mut open: Option<&str> = None;
    for part in parts {
        match part {
            Part::Text(fixed) => match open.take() {
                None => rest = rest.strip_prefix(fixed.as_str())?,
                Some(name) => {
                    let at = rest.find(fixed.as_str()).filter(|at| *at > 0)?;
                    words.push((name, &rest[..at]));
                    rest = &rest[at + fixed.len()..];
                }
            },
            // Two words in a row can't be told apart.
            Part::Words(_) if open.is_some() => return None,
            Part::Words(name) => open = Some(name),
        }
    }
    match open {
        Some(name) if !rest.is_empty() => words.push((name, rest)),
        Some(_) => return None,
        None if !rest.is_empty() => return None,
        None => {}
    }
    Some(words)
}

/// The words in braces in a text, sorted.
#[cfg(test)]
fn words_in(text: &str) -> Vec<String> {
    let mut words: Vec<String> = parts(text).into_iter().filter_map(|part| if let Part::Words(name) = part { Some(name) } else { None }).collect();
    words.sort();
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn italian() -> File {
        toml::from_str(BUILT_IN[0].1).expect("assets/lang/it.toml is valid TOML")
    }

    #[test]
    fn matches_text_with_words_in_it() {
        let parts = parts("registered by {what}");
        assert_eq!(capture(&parts, "registered by crafthub.exe"), Some(vec![("what", "crafthub.exe")]));
        assert_eq!(capture(&parts, "registered by "), None);
        assert_eq!(capture(&parts, "registered"), None);
        let parts = super::parts("Port {port} is already used by {who}.");
        assert_eq!(capture(&parts, "Port 7801 is already used by another program."), Some(vec![("port", "7801"), ("who", "another program")]));
        assert_eq!(capture(&parts, "Port 7801 is free."), None);
        assert_eq!(fill("{name} è accesa.", &[("name", &"PhotoCraft")]), "PhotoCraft è accesa.");
    }

    /// An app that couldn't be turned on may have failed in several ways, each said on its own line:
    /// the words that fill in one line don't run on into the next.
    #[test]
    fn each_line_from_the_hub_is_translated_by_itself() {
        let catalog = Catalog::new("it", italian());
        let any = |english: &str| catalog.lines(english);
        let two = "The server is up, but the PhotoCraft engine does not start: it broke\nIt could not be registered everywhere either.\nCodex: C:/x is odd";
        assert_eq!(
            any(two),
            "Il server è attivo, ma il motore di PhotoCraft non parte: it broke\nInoltre non è stato possibile registrarla ovunque.\nCodex: C:/x is odd"
        );
        assert_eq!(any("PhotoCraft is on, but could not be registered everywhere.\n"), "PhotoCraft è accesa, ma non è stato possibile registrarla ovunque.\n");
        assert_eq!(any("used by another program"), "usata da un altro programma");
    }

    #[test]
    fn a_language_is_found_with_its_region_first() {
        let there = ["en", "it", "pt-br", "zh"].map(str::to_string);
        for (locale, language) in [
            ("it-IT", Some("it")),
            ("it_IT.UTF-8", Some("it")),
            ("EN", Some("en")),
            ("pt-br", Some("pt-br")),
            ("pt_BR.UTF-8", Some("pt-br")),
            ("zh-Hant-TW", Some("zh")),
            ("pt-PT", None),
            ("", None),
        ] {
            assert_eq!(closest(locale, &there).as_deref(), language, "{locale}");
        }
    }

    /// A folder of language files, for a test.
    fn a_folder_with(name: &str, files: &[(&str, &str)]) -> Folder {
        let folder = Folder::new(name);
        for (file, text) in files {
            fs::write(folder.join(file), text).unwrap();
        }
        folder
    }

    /// However a file's name is written, its language is listed by a code it is then found by.
    #[test]
    fn a_language_with_a_region_is_listed_and_read() {
        let folder = a_folder_with("region", &[("pt-BR.toml", "name = \"Português do Brasil\"\n[text]\n\"Off\" = \"Desligado\"\n"), ("notes.txt", "")]);
        let languages: Vec<(String, String)> = available_in(&folder).into_iter().map(|language| (language.code, language.name)).collect();
        let expected = [("en", "English"), ("it", "Italiano"), ("pt-br", "Português do Brasil")];
        assert_eq!(languages, expected.map(|(code, name)| (code.to_string(), name.to_string())));
        assert_eq!(read("pt-br", &folder).0.expect("its file").text["Off"], "Desligado");
    }

    /// A file with a mistake in it is listed all the same, with what is wrong and where; one that
    /// adds to a language that comes with the panel leaves it as it comes.
    #[test]
    fn a_broken_language_file_says_what_is_wrong() {
        let broken = "name = \"Deutsch\"\n[text]\n\"Off\" = \"Aus\" \"\n";
        let folder = a_folder_with("broken", &[("de.toml", broken), ("it.toml", broken)]);
        let languages = available_in(&folder);
        for (code, name, usable) in [("de", "de", false), ("it", "Italiano", true)] {
            let language = languages.iter().find(|language| language.code == code).expect(code);
            assert_eq!((language.name.as_str(), language.usable()), (name, usable));
            assert!(language.broken.as_ref().is_some_and(|broken| broken.line == 3 && !broken.why.is_empty()), "{language:?}");
        }
        // Mended, and one more added: both are found the next time.
        fs::write(folder.join("de.toml"), broken.replace(" \"\n", "\n")).unwrap();
        fs::write(folder.join("fr.toml"), "name = \"Français\"\n").unwrap();
        let languages = available_in(&folder);
        for (code, name) in [("de", "Deutsch"), ("fr", "Français")] {
            assert!(languages.contains(&Language { code: code.into(), name: name.into(), broken: None }), "{languages:?}");
        }
    }

    #[test]
    fn italian_fills_in_the_same_words() {
        let file = italian();
        assert_eq!(file.name, "Italiano");
        for (english, translation) in &file.text {
            assert!(!translation.is_empty(), "no Italian for {english:?}");
            assert_eq!(words_in(english), words_in(translation), "the words in braces differ: {english:?} and {translation:?}");
        }
    }

    /// A state and the link that brings it about read differently, not only by a capital: in the
    /// files an app may use, the folder it saves into and the link that makes another one it.
    #[test]
    fn italian_tells_a_state_from_the_link_that_makes_it() {
        let file = italian();
        let (state, action) = (&file.text["saves here"], &file.text["Save here"]);
        assert_ne!(state.to_lowercase(), action.to_lowercase(), "{state:?} and {action:?}");
    }

    /// Every app the hub knows is described in Italian too: the taglines come from the apps'
    /// lists, not from the panel's code.
    #[test]
    fn italian_describes_every_app() {
        let file = italian();
        let lists = [include_str!("../../../assets/catalog.toml"), include_str!("../../../assets/extra-apps.toml")];
        let mut missing = Vec::new();
        for list in lists {
            let list: toml::Table = toml::from_str(list).expect("an apps' list is valid TOML");
            let apps = list.get("apps").and_then(|apps| apps.as_array()).expect("[[apps]]");
            for tagline in apps.iter().filter_map(|app| app.get("tagline")?.as_str()) {
                if !file.text.contains_key(tagline) {
                    missing.push(tagline.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "assets/lang/it.toml doesn't describe:\n{}", missing.join("\n"));
    }

    /// The panel's own text, `tr!` by `tr!`, from every file of the panel as it is on disk, so a
    /// file split off later is in too.
    fn panel_texts() -> Vec<String> {
        let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bin/crafthub-panel")];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for path in fs::read_dir(&folder).expect("a folder of the panel's").flatten().map(|entry| entry.path()) {
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        let sources: Vec<String> = files
            .iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs") && !path.ends_with("ui_tests.rs") && !path.ends_with("tests.rs"))
            .map(|path| fs::read_to_string(path).expect("a source file"))
            .collect();
        assert!(sources.len() >= 20, "the panel's files: {files:?}");
        let mut texts = Vec::new();
        // Each `tr!` as a whole word, not the end of `include_str!`.
        let pieces = sources.iter().flat_map(|source| {
            source
                .match_indices("tr!(\"")
                .filter(|(at, _)| !source[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
                .map(|(at, _)| &source[at + 5..])
        });
        for piece in pieces {
            // The text runs to the first quote that isn't escaped.
            let Some(end) = piece.char_indices().find(|&(at, c)| c == '"' && !piece[..at].ends_with('\\')).map(|(at, _)| at) else { continue };
            let english = piece[..end].replace("\\\"", "\"");
            if !texts.contains(&english) {
                texts.push(english);
            }
        }
        texts
    }

    #[test]
    fn italian_has_every_text_of_the_panel() {
        let file = italian();
        let missing: Vec<String> = panel_texts().into_iter().filter(|english| !file.text.contains_key(english)).collect();
        assert!(missing.is_empty(), "assets/lang/it.toml has no translation for:\n{}", missing.join("\n"));
    }

    /// One name for each thing the person knows: an assistant (not an AI client) and a chat (not
    /// a session), in the panel's English and in every Italian line. Words in braces are filled
    /// in, and stay.
    #[test]
    fn the_panel_says_assistant_and_chat() {
        let words = |text: &str| {
            let mut plain = String::new();
            let mut braces = 0;
            for c in text.chars() {
                match c {
                    '{' => braces += 1,
                    '}' => braces -= 1,
                    _ if braces == 0 => plain.push(c),
                    _ => {}
                }
            }
            plain.to_lowercase()
        };
        let english: Vec<String> = panel_texts().into_iter().filter(|text| ["client", "session"].iter().any(|word| words(text).contains(word))).collect();
        assert!(english.is_empty(), "the panel's text says client or session:\n{}", english.join("\n"));
        let italian: Vec<String> =
            italian().text.into_values().filter(|text| ["client", "sessione", "sessioni"].iter().any(|word| words(text).contains(word))).collect();
        assert!(italian.is_empty(), "assets/lang/it.toml says client or sessione:\n{}", italian.join("\n"));
    }
}
