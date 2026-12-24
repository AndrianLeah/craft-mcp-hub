//! The ArtCraft app catalog: which apps exist and what their programs are called on each system.
//!
//! It comes from the ArtCraft launcher's own catalog, so the hub knows a new app as soon as the
//! launcher does: the copy the launcher keeps on this computer or the one `crafthub catalog
//! --update` downloaded, whichever is newer, else the snapshot built into this program. The apps the
//! hub lists although the launcher doesn't have them yet (`assets/extra-apps.toml`) are added after it.
//!
//! ArtCraft signs the catalog, and a copy is used only when its signature checks out against the
//! key the launcher pins, checked as the launcher checks it. A copy that fails, or has none, is
//! passed over for the next one. The snapshot ships with the hub and the extra apps are the hub's
//! own, so neither has a signature.

use crate::config::{valid_id, LIVE_SUFFIX};
use crate::download::{self, DownloadError};
use crate::files::{self, WriteError};
use crate::{paths, sync};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const CATALOG_URL: &str = "https://getartcraft.com/launcher-catalog.toml";
const SIGNATURE_URL: &str = "https://getartcraft.com/launcher-catalog.toml.sig";
const SNAPSHOT: &str = include_str!("../assets/catalog.toml");
const EXTRA: &str = include_str!("../assets/extra-apps.toml");

/// The public key the launcher pins, the same file as its
/// `crates/core/assets/launcher-catalog-public-key.pem` (storytold/craft-launcher). There is one
/// key: a new one takes a new launcher, and a new hub.
const PUBLIC_KEY_PEM: &str = include_str!("../assets/launcher-catalog-public-key.pem");
/// The launcher's limits. A larger catalog or signature is refused before it is checked.
const MAX_CATALOG_BYTES: usize = 1 << 20;
const MAX_SIGNATURE_BYTES: usize = 128;

#[derive(Debug, Clone, Default)]
pub struct CatalogApp {
    pub id: String,
    pub name: String,
    /// The desktop app's program name; the command-line tool is `<binary>-cli`.
    pub binary: String,
    pub tagline: String,
    /// `official` or `community`.
    pub kind: String,
    pub publisher: String,
    pub mac_bundle_name: String,
    pub flatpak_id: String,
    /// The app's GitHub repository (`owner/name`), whose releases carry its command-line tool.
    pub repo: String,
    /// The Apple team that signs the app's macOS programs.
    pub mac_team: String,
    pub color: Option<[u8; 3]>,
    pub former_ids: Vec<String>,
    pub former_names: Vec<String>,
}

/// Whether the text can only name a file or a folder where it is looked for, and lead nowhere else.
fn path_part(text: &str) -> bool {
    !text.contains(['/', '\\', ':']) && text != ".."
}

impl CatalogApp {
    /// An app as the catalog has it, if its id is one the hub can use. Any other value it can't use
    /// counts as missing, so that one doesn't take the app away: a value of another type, or, where
    /// it becomes part of the path of a program, one that could lead out of the apps' folders.
    fn read(entry: &toml::Table) -> Option<CatalogApp> {
        let text = |key: &str| entry.get(key).and_then(toml::Value::as_str).unwrap_or_default().to_string();
        let name = |key: &str| Some(text(key)).filter(|name| path_part(name)).unwrap_or_default();
        let names = |key: &str| -> Vec<String> {
            let listed = entry.get(key).and_then(toml::Value::as_array).into_iter().flatten().filter_map(toml::Value::as_str);
            listed.filter(|name| path_part(name)).map(str::to_string).collect()
        };
        let id = text("id");
        (valid_id(&id) && !id.ends_with(LIVE_SUFFIX)).then(|| CatalogApp {
            id,
            name: name("name"),
            binary: name("binary"),
            tagline: text("tagline"),
            kind: text("kind"),
            publisher: text("publisher"),
            mac_bundle_name: name("mac_bundle_name"),
            flatpak_id: name("flatpak_id"),
            repo: text("repo"),
            mac_team: text("mac_team"),
            color: entry.get("color").and_then(|color| color.clone().try_into().ok()),
            former_ids: names("former_ids"),
            former_names: names("former_names"),
        })
    }

    /// The name its programs start with: the catalog's, or its id when that says none.
    pub fn binary_name(&self) -> &str {
        if self.binary.is_empty() {
            &self.id
        } else {
            &self.binary
        }
    }
}

#[derive(Deserialize)]
struct CatalogFile {
    #[serde(default)]
    apps: Vec<toml::Table>,
}

/// What a copy of the catalog lists.
#[derive(Debug, Clone, Default)]
struct Listed {
    apps: Vec<CatalogApp>,
    /// The ids the hub can't use, whose apps are left out.
    left_out: Vec<String>,
}

pub struct Catalog {
    pub apps: Vec<CatalogApp>,
    /// Where this copy came from, for `crafthub catalog` and `crafthub doctor`.
    pub source: String,
    /// Whether it is a copy whose signature checked out, rather than the built-in snapshot.
    pub signed: bool,
    /// The copies passed over for it and the apps left out of it, each a sentence that says why.
    pub skipped: Vec<String>,
}

impl Catalog {
    /// The app with this id, or that had it before ArtCraft renamed it.
    pub fn get(&self, id: &str) -> Option<&CatalogApp> {
        self.apps.iter().find(|app| app.id == id).or_else(|| self.apps.iter().find(|app| app.former_ids.iter().any(|former| former == id)))
    }
}

fn parse(toml_text: &str) -> Option<Listed> {
    let file: CatalogFile = toml::from_str(toml_text).ok()?;
    let mut listed = Listed::default();
    for entry in &file.apps {
        match CatalogApp::read(entry) {
            Some(app) => listed.apps.push(app),
            None => listed.left_out.push(entry.get("id").map_or_else(|| "none".to_string(), |id| id.to_string())),
        }
    }
    (!listed.apps.is_empty()).then_some(listed)
}

/// The launcher's key. The PEM file holds it as a SubjectPublicKeyInfo: a fixed header that says
/// "Ed25519 key", then the key's 32 bytes.
fn pinned_key() -> &'static VerifyingKey {
    const ED25519_HEADER: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
    static KEY: OnceLock<VerifyingKey> = OnceLock::new();
    KEY.get_or_init(|| {
        let base64: String = PUBLIC_KEY_PEM.lines().filter(|line| !line.starts_with("-----")).collect();
        let der = STANDARD.decode(base64.trim()).unwrap_or_default();
        let key = der.strip_prefix(&ED25519_HEADER[..]).and_then(|key| <[u8; 32]>::try_from(key).ok());
        key.and_then(|key| VerifyingKey::from_bytes(&key).ok()).expect("the launcher's key, built in, is an Ed25519 public key")
    })
}

/// Why a catalog isn't used: it doesn't check out, or lists nothing. As text these words go on what
/// says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    TooLarge,
    NoSignature,
    /// What came as its signature isn't one.
    NotASignature,
    /// It isn't what was signed, or not with the launcher's key.
    OtherSignature,
    NoApp,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Refusal::TooLarge => "it is larger than the 1 MiB a catalog may be",
            Refusal::NoSignature => "it has no signature",
            Refusal::NotASignature => "its signature is not an Ed25519 signature in base64",
            Refusal::OtherSignature => "its signature doesn't match the ArtCraft launcher's key",
            Refusal::NoApp => "it lists no app the hub can read",
        })
    }
}

impl From<Refusal> for String {
    fn from(why: Refusal) -> String {
        why.to_string()
    }
}

/// What a copy of the catalog on this computer gave: what it lists, or why it can't be used, which
/// only the command line says.
type Checked = Result<Listed, String>;

/// The apps in a signed catalog, if its signature checks out. As the launcher checks it: the
/// signature is an Ed25519 signature over the catalog's exact bytes, in base64 with any whitespace
/// around it, and it must pass the strict check (no weak keys, no malleable signatures).
fn verified(toml_text: &str, signature: &str, key: &VerifyingKey) -> Result<Listed, Refusal> {
    if toml_text.len() > MAX_CATALOG_BYTES {
        return Err(Refusal::TooLarge);
    }
    if signature.trim().is_empty() {
        return Err(Refusal::NoSignature);
    }
    let signature = Some(signature)
        .filter(|signature| signature.len() <= MAX_SIGNATURE_BYTES)
        .and_then(|signature| STANDARD.decode(signature.trim()).ok())
        .and_then(|bytes| Signature::from_slice(&bytes).ok())
        .ok_or(Refusal::NotASignature)?;
    key.verify_strict(toml_text.as_bytes(), &signature).map_err(|_| Refusal::OtherSignature)?;
    parse(toml_text).ok_or(Refusal::NoApp)
}

/// A file's text. One larger than `max` bytes is refused unread.
fn read_text(file: &Path, max: usize) -> Result<String, String> {
    let size = fs::metadata(file).map_err(|e| format!("it can't be read: {e}"))?.len();
    if size > max as u64 {
        return Err(format!("it is larger than the {max} bytes it may be"));
    }
    fs::read_to_string(file).map_err(|e| format!("it can't be read: {e}"))
}

/// Where the launcher may keep its copy of the catalog (a JSON file holding the TOML text).
fn launcher_copies() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for base in [paths::local_data_dir(), paths::cache_dir(), paths::app_config_dir()] {
        for folder in ["ArtCraft Launcher", "artcraft-launcher", "ai.storyteller.artcraft-launcher"] {
            let file = base.join(folder).join("launcher-catalog.json");
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    files
}

/// The apps in the launcher's copy: a JSON file holding the catalog's TOML text, `catalog`, and
/// the signature the launcher downloaded with it, `signature`.
fn from_launcher_copy(file: &Path, key: &VerifyingKey) -> Checked {
    // JSON escaping can turn one byte of the catalog into six.
    let json = read_text(file, MAX_CATALOG_BYTES * 6 + MAX_SIGNATURE_BYTES * 6 + 1024)?;
    let saved: serde_json::Value = serde_json::from_str(&json).map_err(|_| "it is not the launcher's catalog file")?;
    let text = |key: &str| saved.get(key).and_then(serde_json::Value::as_str);
    Ok(verified(text("catalog").ok_or("it holds no catalog")?, text("signature").unwrap_or_default(), key)?)
}

/// The downloaded copy's signature, kept next to it.
fn signature_file(catalog: &Path) -> PathBuf {
    let mut name = catalog.file_name().unwrap_or_default().to_os_string();
    name.push(".sig");
    catalog.with_file_name(name)
}

/// The apps in the copy `crafthub catalog --update` downloaded: the catalog as it was served,
/// and its signature in the file next to it.
fn from_download(file: &Path, key: &VerifyingKey) -> Checked {
    let catalog = read_text(file, MAX_CATALOG_BYTES)?;
    let signature = signature_file(file);
    if !signature.exists() {
        return Err(Refusal::NoSignature.into());
    }
    Ok(verified(&catalog, &read_text(&signature, MAX_SIGNATURE_BYTES)?, key)?)
}

/// A copy of the catalog as it was last checked.
struct Seen {
    file: PathBuf,
    /// When the copy and its signature file last changed, and their sizes.
    stamps: (paths::FileStamp, Option<paths::FileStamp>),
    key: [u8; 32],
    outcome: Checked,
}

/// Checks the copy of the catalog in `file`, with its signature in `signature` when it is kept
/// apart. `None` when there is no such copy. The panel loads the catalog every couple of seconds,
/// so a copy is read and checked again only when one of its files has changed.
fn checked(file: &Path, signature: Option<&Path>, key: &VerifyingKey, check: impl FnOnce() -> Checked) -> Option<Checked> {
    static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

    let stamps = (paths::file_stamp(file)?, signature.and_then(paths::file_stamp));
    let key = key.to_bytes();
    let mut seen = sync::lock(&SEEN);
    if let Some(copy) = seen.iter().find(|copy| copy.file == file && copy.stamps == stamps && copy.key == key) {
        return Some(copy.outcome.clone());
    }
    let outcome = check();
    seen.retain(|copy| copy.file != file);
    seen.push(Seen { file: file.to_path_buf(), stamps, key, outcome: outcome.clone() });
    Some(outcome)
}

fn built_in() -> &'static [CatalogApp] {
    static BUILT_IN: OnceLock<Vec<CatalogApp>> = OnceLock::new();
    BUILT_IN.get_or_init(|| parse(SNAPSHOT).unwrap_or_default().apps)
}

pub fn load() -> Catalog {
    with_extra_apps(load_signed(&launcher_copies(), &paths::catalog_cache(), pinned_key()))
}

/// The newest copy of the launcher's catalog whose signature checks out against `key`, else the
/// built-in snapshot; with the copies that failed and why. Copies that aren't there aren't mentioned.
fn load_signed(launcher_copies: &[PathBuf], downloaded: &Path, key: &VerifyingKey) -> Catalog {
    // Each with what it is called when it is used, and when it isn't.
    let launchers = launcher_copies.iter().map(|file| ("the ArtCraft launcher's copy", "The ArtCraft launcher's copy", file.as_path(), None));
    let copies = launchers.chain([("the copy downloaded from getartcraft.com", "The downloaded copy", downloaded, Some(signature_file(downloaded)))]);
    let mut skipped = Vec::new();
    let mut newest: Option<(SystemTime, String, Listed)> = None;
    for (used, unused, file, signature) in copies {
        let outcome = checked(file, signature.as_deref(), key, || match &signature {
            Some(_) => from_download(file, key),
            None => from_launcher_copy(file, key),
        });
        match outcome {
            Some(Ok(listed)) => {
                let written = paths::file_stamp(file).map_or(SystemTime::UNIX_EPOCH, |(written, _)| written);
                if newest.as_ref().is_none_or(|(at, ..)| written > *at) {
                    newest = Some((written, format!("{used} ({}), signature verified", file.display()), listed));
                }
            }
            Some(Err(why)) => skipped.push(format!("{unused} ({}) was not used: {why}.", file.display())),
            None => {}
        }
    }
    let Some((_, source, listed)) = newest else {
        return Catalog { apps: built_in().to_vec(), source: "the snapshot built into the hub".to_string(), signed: false, skipped };
    };
    skipped.extend(listed.left_out.iter().map(|id| format!("An app in it is left out: this version of the hub can't use its id ({id}).")));
    Catalog { apps: listed.apps, source, signed: true, skipped }
}

/// The apps the hub lists although the launcher's catalog doesn't have them yet.
fn extra_apps() -> &'static [CatalogApp] {
    static EXTRA_APPS: OnceLock<Vec<CatalogApp>> = OnceLock::new();
    EXTRA_APPS.get_or_init(|| parse(EXTRA).unwrap_or_default().apps)
}

/// Adds the extra apps the catalog doesn't have. One it has, under its id or a former id, is the
/// catalog's: the extra entry steps aside once its app joins the launcher.
fn with_extra_apps(mut catalog: Catalog) -> Catalog {
    let mut added = 0;
    for extra in extra_apps() {
        let known = catalog.apps.iter().any(|app| app.id == extra.id || app.former_ids.contains(&extra.id));
        if !known {
            catalog.apps.push(extra.clone());
            added += 1;
        }
    }
    if added > 0 {
        catalog.source = format!("{}, and {added} app(s) the launcher doesn't list yet", catalog.source);
    }
    catalog
}

/// Why there is no newer catalog than before. As text it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Download(DownloadError),
    /// It was downloaded, and isn't one to use.
    Refused(Refusal),
    /// It couldn't be kept in this file.
    NotWritten {
        file: PathBuf,
        why: WriteError,
    },
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            UpdateError::Download(why) => why.fmt(f),
            UpdateError::Refused(why) => write!(f, "The catalog from {CATALOG_URL} was not kept: {why}."),
            UpdateError::NotWritten { file, why } => write!(f, "could not write {}: {why}", file.display()),
        }
    }
}

/// Downloads the current catalog and its signature, and keeps them once the signature checks out.
/// It is the newest copy then, so the one in use. Returns how many apps it lists.
pub fn update() -> Result<usize, UpdateError> {
    let catalog = download::text(CATALOG_URL, MAX_CATALOG_BYTES).map_err(UpdateError::Download)?;
    let signature = download::text(SIGNATURE_URL, MAX_SIGNATURE_BYTES).map_err(UpdateError::Download)?;
    keep(&catalog, &signature, &paths::catalog_cache(), pinned_key())
}

/// Keeps a downloaded catalog in `file`, and its signature next to it, once that checks out.
fn keep(catalog: &str, signature: &str, file: &Path, key: &VerifyingKey) -> Result<usize, UpdateError> {
    let listed = verified(catalog, signature, key).map_err(UpdateError::Refused)?;
    let write = |file: &Path, text: &str| files::write_atomic(file, text.as_bytes()).map_err(|why| UpdateError::NotWritten { file: file.to_path_buf(), why });
    write(&signature_file(file), signature)?;
    write(file, catalog)?;
    Ok(listed.apps.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use ed25519_dalek::{Signer, SigningKey};

    /// One entry the hub can't use, or one value in it, doesn't take the others away.
    #[test]
    fn only_what_the_hub_cant_use_is_left_out() {
        let catalog = r##"
[[apps]]
id = "photocraft"
name = "PhotoCraft"
binary = "photocraft"
color = "#2f7bf5"
former_ids = "imagecraft"
tagline = 7

[[apps]]
id = "figcraft-live"
name = "Not an app"

[[apps]]
id = "Evil"
name = "Capitals"

[[apps]]
name = "No id"

[[apps]]
id = "sneaky"
name = "C:\\Users\\Public"
binary = "../../bin/sh"
mac_bundle_name = "../Sneaky"
flatpak_id = ".."
former_ids = ["../../Users/Public/x", "fine"]
former_names = ["D:Sneaky", "Fine"]
"##;
        let listed = parse(catalog).expect("two entries are usable");
        let ids: Vec<&str> = listed.apps.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(ids, ["photocraft", "sneaky"]);
        assert_eq!(listed.left_out, ["\"figcraft-live\"", "\"Evil\"", "none"]);
        let [photocraft, sneaky] = listed.apps.as_slice() else { panic!("two") };
        assert_eq!((photocraft.name.as_str(), photocraft.color, photocraft.tagline.as_str()), ("PhotoCraft", None, ""));
        // What becomes part of a path names a file, never a way elsewhere.
        assert!([&sneaky.name, &sneaky.binary, &sneaky.mac_bundle_name, &sneaky.flatpak_id].iter().all(|value| value.is_empty()), "{sneaky:?}");
        assert_eq!((sneaky.former_ids.as_slice(), sneaky.former_names.as_slice()), (&["fine".to_string()][..], &["Fine".to_string()][..]));
    }

    /// A key for the tests: the launcher's private key is ArtCraft's alone.
    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    /// A signature as the website serves it: base64, and a line end.
    fn sign(key: &SigningKey, text: &str) -> String {
        format!("{}\n", STANDARD.encode(key.sign(text.as_bytes()).to_bytes()))
    }

    fn launcher_copy(catalog: &str, signature: Option<&str>) -> String {
        let mut saved = serde_json::json!({ "catalog": catalog });
        if let Some(signature) = signature {
            saved["signature"] = signature.into();
        }
        saved.to_string()
    }

    #[test]
    fn snapshot_lists_the_suite() {
        let Listed { apps, left_out } = parse(SNAPSHOT).expect("the built-in snapshot parses");
        assert!(left_out.is_empty(), "{left_out:?}");
        let photocraft = apps.iter().find(|a| a.id == "photocraft").expect("photocraft is listed");
        assert_eq!(photocraft.binary, "photocraft");
        assert_eq!(photocraft.name, "PhotoCraft");
        assert!(photocraft.color.is_some());
        assert!(apps.iter().any(|a| a.id == "pdfcraft" && a.former_ids == ["printcraft"]));
    }

    #[test]
    fn the_pinned_key_is_the_launchers() {
        // MCowBQYDK2VwAyEArvYP9xTYyIXT+nJ3kRzhHtkTqbC1UnDCHPvO8iP/qRs= in the launcher's PEM file,
        // the key it signs with since 2026-11-23 (storytold/craft-launcher#1572).
        let hex: String = pinned_key().to_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, "aef60ff714d8c885d3fa7277911ce11ed913a9b0b55270c21cfbcef223ffa91b");
    }

    #[test]
    fn a_catalog_with_a_valid_signature_is_used() {
        let key = test_key();
        let listed = verified(SNAPSHOT, &sign(&key, SNAPSHOT), &key.verifying_key()).expect("it verifies");
        assert!(listed.apps.iter().any(|a| a.id == "photocraft"));

        // The same in the launcher's file, whose signature has the website's line end.
        let dir = Folder::new("catalog-valid");
        let file = dir.join("launcher-catalog.json");
        fs::write(&file, launcher_copy(SNAPSHOT, Some(&sign(&key, SNAPSHOT)))).unwrap();
        assert!(from_launcher_copy(&file, &key.verifying_key()).is_ok());
    }

    #[test]
    fn a_tampered_catalog_is_refused() {
        let key = test_key();
        let signature = sign(&key, SNAPSHOT);
        let tampered = SNAPSHOT.replacen("binary = \"photocraft\"", "binary = \"elsewhere\"", 1);
        assert_ne!(tampered, SNAPSHOT);
        assert_eq!(verified(&tampered, &signature, &key.verifying_key()).unwrap_err(), Refusal::OtherSignature);
        // The exact bytes are signed: other line ends are another catalog.
        assert!(verified(&SNAPSHOT.replace('\n', "\r\n"), &signature, &key.verifying_key()).is_err());
        let mut longer = SNAPSHOT.to_string();
        longer.push('\n');
        assert!(verified(&longer, &signature, &key.verifying_key()).is_err());
    }

    #[test]
    fn a_catalog_without_a_signature_is_refused() {
        let key = test_key().verifying_key();
        assert_eq!(verified(SNAPSHOT, "", &key).unwrap_err(), Refusal::NoSignature);
        assert_eq!(verified(SNAPSHOT, " \n", &key).unwrap_err(), Refusal::NoSignature);

        let dir = Folder::new("catalog-unsigned");
        let file = dir.join("launcher-catalog.json");
        fs::write(&file, launcher_copy(SNAPSHOT, None)).unwrap();
        assert_eq!(from_launcher_copy(&file, &key).unwrap_err(), "it has no signature");
        let downloaded = dir.join("catalog.toml");
        fs::write(&downloaded, SNAPSHOT).unwrap();
        assert_eq!(from_download(&downloaded, &key).unwrap_err(), "it has no signature");
    }

    #[test]
    fn a_catalog_signed_with_another_key_is_refused() {
        let signed_by_test_key = sign(&test_key(), SNAPSHOT);
        let other = SigningKey::from_bytes(&[8; 32]).verifying_key();
        assert_eq!(verified(SNAPSHOT, &signed_by_test_key, &other).unwrap_err(), Refusal::OtherSignature);
        // Above all, the launcher's own key refuses it.
        assert_eq!(verified(SNAPSHOT, &signed_by_test_key, pinned_key()).unwrap_err(), Refusal::OtherSignature);
    }

    #[test]
    fn a_signature_that_is_not_one_is_refused() {
        let key = test_key();
        let short = STANDARD.encode([1u8; 63]);
        for signature in ["not base64!", short.as_str(), &"A".repeat(MAX_SIGNATURE_BYTES + 1)] {
            assert_eq!(verified(SNAPSHOT, signature, &key.verifying_key()).unwrap_err(), Refusal::NotASignature, "{signature}");
        }
        let huge = "#".repeat(MAX_CATALOG_BYTES + 1);
        assert_eq!(verified(&huge, &sign(&key, &huge), &key.verifying_key()).unwrap_err(), Refusal::TooLarge);
        assert_eq!(verified("# none", &sign(&key, "# none"), &key.verifying_key()).unwrap_err(), Refusal::NoApp);
    }

    /// One that doesn't check out leaves the copy there was, and what couldn't be done is said as ever.
    #[test]
    fn a_downloaded_catalog_is_kept_only_when_it_checks_out() {
        let (key, dir) = (test_key(), Folder::new("catalog-kept"));
        let (file, public) = (dir.join("catalog.toml"), key.verifying_key());
        assert_eq!(keep(SNAPSHOT, &sign(&key, SNAPSHOT), &file, &public), Ok(built_in().len()));
        assert!(from_download(&file, &public).is_ok());

        let other = SNAPSHOT.replacen("PhotoCraft", "PhotoCraft 2", 1);
        let refused = keep(&other, &sign(&key, SNAPSHOT), &file, &public).unwrap_err();
        assert_eq!(refused, UpdateError::Refused(Refusal::OtherSignature));
        assert_eq!(fs::read_to_string(&file).unwrap(), SNAPSHOT);

        // A file is where its folder should be.
        let nowhere = file.join("catalog.toml");
        let UpdateError::NotWritten { file, why } = keep(SNAPSHOT, &sign(&key, SNAPSHOT), &nowhere, &public).unwrap_err() else { panic!("it was written") };
        assert_eq!(file, signature_file(&nowhere));
        let said = format!("could not write {}: {why}", file.display());
        assert_eq!(UpdateError::NotWritten { file, why }.to_string(), said);

        let said = |why: Refusal| UpdateError::Refused(why).to_string();
        let not_kept = |why: &str| format!("The catalog from https://getartcraft.com/launcher-catalog.toml was not kept: {why}.");
        assert_eq!(said(Refusal::TooLarge), not_kept("it is larger than the 1 MiB a catalog may be"));
        assert_eq!(said(Refusal::NoSignature), not_kept("it has no signature"));
        assert_eq!(said(Refusal::NotASignature), not_kept("its signature is not an Ed25519 signature in base64"));
        assert_eq!(said(Refusal::OtherSignature), not_kept("its signature doesn't match the ArtCraft launcher's key"));
        assert_eq!(said(Refusal::NoApp), not_kept("it lists no app the hub can read"));
        assert_eq!(UpdateError::Download(DownloadError::NoCurl).to_string(), "curl was not found on this computer");
    }

    #[test]
    fn a_copy_that_fails_gives_way_to_the_next_one() {
        let key = test_key();
        let dir = Folder::new("catalog-order");
        let missing = dir.join("no-launcher").join("launcher-catalog.json");
        let launcher = dir.join("launcher-catalog.json");
        let downloaded = dir.join("catalog.toml");
        let mut theirs = SNAPSHOT.replacen("name = \"PhotoCraft\"", "name = \"PhotoCraft (signed)\"", 1);
        assert_ne!(theirs, SNAPSHOT);

        // The launcher's copy is used.
        fs::write(&launcher, launcher_copy(&theirs, Some(&sign(&key, &theirs)))).unwrap();
        let catalog = load_signed(&[missing.clone(), launcher.clone()], &downloaded, &key.verifying_key());
        assert!(catalog.source.contains("launcher's copy") && catalog.source.contains("signature verified"), "{}", catalog.source);
        assert!(catalog.skipped.is_empty(), "a copy that isn't there isn't mentioned: {:?}", catalog.skipped);
        assert_eq!(catalog.get("photocraft").unwrap().name, "PhotoCraft (signed)");

        // Tampered with: the downloaded copy is used instead, and the launcher's is reported.
        let signature = sign(&key, &theirs);
        theirs = theirs.replacen("(signed)", "(changed)", 1);
        let launcher = dir.join("tampered.json");
        fs::write(&launcher, launcher_copy(&theirs, Some(&signature))).unwrap();
        fs::write(&downloaded, SNAPSHOT).unwrap();
        fs::write(signature_file(&downloaded), sign(&key, SNAPSHOT)).unwrap();
        let catalog = load_signed(std::slice::from_ref(&launcher), &downloaded, &key.verifying_key());
        assert!(catalog.source.contains("downloaded") && catalog.signed, "{}", catalog.source);
        assert_eq!(catalog.skipped.len(), 1);
        assert!(catalog.skipped[0].contains("tampered.json") && catalog.skipped[0].contains("doesn't match"), "{:?}", catalog.skipped);
        assert_eq!(catalog.get("photocraft").unwrap().name, "PhotoCraft");

        // The downloaded copy without its signature: the built-in snapshot, with both reasons.
        let downloaded = dir.join("unsigned.toml");
        fs::write(&downloaded, SNAPSHOT).unwrap();
        let catalog = load_signed(std::slice::from_ref(&launcher), &downloaded, &key.verifying_key());
        assert_eq!(catalog.source, "the snapshot built into the hub");
        assert!(!catalog.signed);
        assert_eq!(catalog.skipped.len(), 2);
        assert_eq!(catalog.skipped[1], format!("The downloaded copy ({}) was not used: it has no signature.", downloaded.display()));
        assert_eq!(catalog.apps.len(), built_in().len());

        // A signature added later is noticed.
        fs::write(signature_file(&downloaded), sign(&key, SNAPSHOT)).unwrap();
        let catalog = load_signed(std::slice::from_ref(&launcher), &downloaded, &key.verifying_key());
        assert!(catalog.source.contains("unsigned.toml"), "{}", catalog.source);

        // The same files are refused under the launcher's own key.
        let catalog = load_signed(std::slice::from_ref(&launcher), &downloaded, pinned_key());
        assert_eq!(catalog.source, "the snapshot built into the hub");
    }

    /// "Look again" downloads the list: an older copy of the launcher's must not hide what is new in it.
    #[test]
    fn of_the_copies_that_check_out_the_newest_is_used() {
        let key = test_key();
        let dir = Folder::new("catalog-newest");
        let (launcher, downloaded) = (dir.join("launcher-catalog.json"), dir.join("catalog.toml"));
        let new = format!("{SNAPSHOT}\n[[apps]]\nid = \"newcraft\"\n\n[[apps]]\nid = \"New Craft\"\n");
        fs::write(&launcher, launcher_copy(SNAPSHOT, Some(&sign(&key, SNAPSHOT)))).unwrap();
        fs::write(&downloaded, &new).unwrap();
        fs::write(signature_file(&downloaded), sign(&key, &new)).unwrap();
        let written = |file: &Path, minutes_ago: u64| {
            let at = SystemTime::now() - std::time::Duration::from_secs(60 * minutes_ago);
            fs::File::options().write(true).open(file).unwrap().set_modified(at).unwrap();
        };
        let load = || load_signed(std::slice::from_ref(&launcher), &downloaded, &key.verifying_key());
        written(&launcher, 60);
        written(&downloaded, 5);
        let catalog = load();
        assert!(catalog.get("newcraft").is_some() && catalog.source.starts_with("the copy downloaded from getartcraft.com ("), "{}", catalog.source);
        assert!(catalog.skipped.len() == 1 && catalog.skipped[0].contains("\"New Craft\""), "{:?}", catalog.skipped);
        // The launcher has refreshed its own since.
        written(&launcher, 1);
        let catalog = load();
        assert!(catalog.get("newcraft").is_none() && catalog.source.starts_with("the ArtCraft launcher's copy ("), "{}", catalog.source);
        assert!(catalog.skipped.is_empty());
    }

    #[test]
    #[ignore = "downloads the catalog from getartcraft.com"]
    fn the_published_catalog_verifies_with_the_launchers_key() {
        let catalog = download::text(CATALOG_URL, MAX_CATALOG_BYTES).unwrap();
        let signature = download::text(SIGNATURE_URL, MAX_SIGNATURE_BYTES).unwrap();
        let listed = verified(&catalog, &signature, pinned_key()).unwrap();
        assert!(listed.apps.iter().any(|a| a.id == "photocraft"));
    }

    /// Every app the hub knows how to start is in TECHNICAL.md's table of the files engines may use,
    /// and in the one of live servers.
    #[test]
    fn every_app_with_a_profile_is_in_the_documents() {
        const TECHNICAL: &str = include_str!("../TECHNICAL.md");
        let table = |head: &str| -> Vec<&str> {
            let rows = TECHNICAL.lines().skip_while(|line| !line.starts_with(head)).take_while(|line| line.starts_with('|'));
            rows.filter_map(|row| row.split('|').nth(1)).flat_map(|names| names.split(", ")).map(str::trim).collect()
        };
        let (files, live) = (table("| Engine | Any file |"), table("| App | Live server |"));
        let known = built_in().iter().chain(extra_apps()).filter(|app| crate::profiles::builtin(&app.id).is_some());
        let missing: Vec<&str> = known.map(|app| app.name.as_str()).filter(|name| !files.contains(name) || !live.contains(name)).collect();
        assert_eq!(missing, Vec::<&str>::new(), "not in both tables of TECHNICAL.md");
    }

    #[test]
    fn extra_apps_are_added_after_the_catalog() {
        let shapecraft = extra_apps().iter().find(|a| a.id == "shapecraft").expect("shapecraft is an extra app");
        assert_eq!((shapecraft.name.as_str(), shapecraft.kind.as_str()), ("ShapeCraft", "community"));
        assert_eq!(shapecraft.mac_bundle_name, "ShapeCraft");

        let catalog = with_extra_apps(Catalog { apps: built_in().to_vec(), source: "test".into(), signed: false, skipped: Vec::new() });
        let last = catalog.apps.last().unwrap();
        assert_eq!(last.id, "shapecraft", "added after the catalog's own apps");
        assert_eq!(catalog.apps.iter().filter(|a| a.id == "shapecraft").count(), 1);
        assert!(catalog.source.contains("1 app(s) the launcher doesn't list yet"));
    }

    #[test]
    fn the_launchers_entry_wins_over_an_extra_one() {
        let launcher = CatalogApp { id: "shapecraft".into(), name: "ShapeCraft (launcher)".into(), kind: "official".into(), ..Default::default() };
        let catalog = with_extra_apps(Catalog { apps: vec![launcher], source: "test".into(), signed: false, skipped: Vec::new() });
        let shapecraft: Vec<&CatalogApp> = catalog.apps.iter().filter(|a| a.id == "shapecraft").collect();
        assert_eq!(shapecraft.len(), 1);
        assert_eq!(shapecraft[0].name, "ShapeCraft (launcher)");
        assert_eq!(catalog.source, "test", "nothing was added");

        // Also when the launcher lists it under a new id with the old one as a former id.
        let renamed = CatalogApp { id: "shapeforge".into(), former_ids: vec!["shapecraft".into()], ..Default::default() };
        let catalog = with_extra_apps(Catalog { apps: vec![renamed], source: "test".into(), signed: false, skipped: Vec::new() });
        assert!(catalog.apps.iter().all(|a| a.id != "shapecraft"));
    }
}
