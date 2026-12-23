//! Why an AI client's settings couldn't be read or changed.

use super::claude_code::NO_CLAUDE;
use super::formats::Format;
use crate::files::WriteError;
use std::fmt;
use std::path::PathBuf;

/// Why a client's settings couldn't be read or changed. As text it is what the command line prints;
/// the panel says it in its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// Its settings file couldn't be read, for what the system says.
    NotRead {
        file: PathBuf,
        why: String,
    },
    NotWritten {
        file: PathBuf,
        why: WriteError,
    },
    /// The file, which the hub had made, couldn't be deleted, for what the system says.
    NotDeleted {
        file: PathBuf,
        why: String,
    },
    /// No copy of the file could be kept in this folder before changing it, for what the system says.
    NotCopied {
        file: PathBuf,
        folder: PathBuf,
        why: String,
    },
    /// What is in the file isn't what the hub can change.
    Unfit {
        file: PathBuf,
        why: Unfit,
    },
    /// Another of the hub's programs is changing it: it holds this lock.
    Busy {
        file: PathBuf,
        lock: PathBuf,
    },
    /// The lock couldn't be taken, for what the system says.
    NoLock {
        lock: PathBuf,
        why: String,
    },
    /// Another program writes it again each time it is about to be changed.
    AlwaysWritten {
        file: PathBuf,
    },
    /// The hub was to be taken out of the file, which can't be read: it may still have this app, or, with
    /// none, some of the hub's.
    MayHave {
        file: PathBuf,
        app: Option<String>,
    },
    /// The hub's settings say that this client's file is in a format the hub doesn't know.
    UnknownFormat {
        client: &'static str,
        format: String,
    },
    /// Claude Code's own program, which changes its settings, isn't found.
    NoClaude,
    /// Claude Code didn't take the hub's server: why, in its words.
    Refused(String),
    /// Claude Code didn't let go of the hub's server: why, in its words.
    NotRemoved(String),
    /// Claude Code has another server by this app's name, which the hub's was to replace, and no copy of
    /// it could be kept in this folder first, for what the system says.
    ServerNotCopied {
        app: String,
        folder: PathBuf,
        why: String,
    },
    /// The hub's server was to replace the one Claude Code had by this app's name, and wasn't taken. That
    /// one is back, or else only in the copy that was kept, `left_in`.
    NotReplaced {
        app: String,
        why: Box<ClientError>,
        left_in: Option<PathBuf>,
    },
    /// Of several apps, those that didn't work, each with why.
    Each(Vec<(String, ClientError)>),
}

/// What is in a settings file that the hub can't change: it leaves the file as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unfit {
    /// It isn't in its format, for what reads that says.
    Invalid {
        format: Format,
        why: String,
    },
    /// It is JSON, but no object, which the servers would be in.
    NoObject,
    /// What is under the servers' key isn't an object (a table, in TOML).
    OtherUnderKey {
        format: Format,
        key: String,
    },
    /// The client goes by one of the two, and the hub's change could go to the other.
    KeyTwice {
        key: String,
    },
    AppTwice {
        app: String,
        key: String,
    },
}

/// A few words that follow the file's name.
impl fmt::Display for Unfit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Unfit::Invalid { format: Format::Json, why } => write!(f, "is not plain JSON ({why})"),
            Unfit::Invalid { format: Format::Jsonc, why } => write!(f, "is not valid JSON with comments ({why})"),
            Unfit::Invalid { format: Format::Toml, why } => write!(f, "is not valid TOML ({why})"),
            Unfit::NoObject => f.write_str("does not hold a JSON object"),
            Unfit::OtherUnderKey { format: Format::Json | Format::Jsonc, key } => write!(f, "has a `{key}` that is not an object"),
            Unfit::OtherUnderKey { format: Format::Toml, key } => write!(f, "has a `{key}` that is not a table"),
            Unfit::KeyTwice { key } => write!(f, "has `{key}` in it twice"),
            Unfit::AppTwice { app, key } => write!(f, "has `{app}` twice in its `{key}`"),
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ClientError::NotRead { file, why } => write!(f, "could not read {}: {why}", file.display()),
            ClientError::NotWritten { file, why } => write!(f, "could not write {}: {why}", file.display()),
            ClientError::NotDeleted { file, why } => write!(f, "could not delete {}: {why}", file.display()),
            ClientError::NotCopied { file, folder, why } => {
                write!(f, "could not keep a copy of {} in {} ({why}), so it was left as it is.", file.display(), folder.display())
            }
            ClientError::Unfit { file, why } => {
                write!(f, "{} {why}, so it was left as it is. `crafthub snippet <app>` prints the server to add by hand.", file.display())
            }
            ClientError::Busy { file, lock } => {
                write!(f, "{} is being changed by another program (lock {}): try again", file.display(), lock.display())
            }
            ClientError::NoLock { lock, why } => write!(f, "cannot take the lock {}: {why}", lock.display()),
            ClientError::AlwaysWritten { file } => write!(f, "{} is being written by another program all the time: try again", file.display()),
            ClientError::MayHave { file, app: Some(app) } => write!(f, "could not read {}: the {app} entry may still be in it", file.display()),
            ClientError::MayHave { file, app: None } => write!(f, "could not read {}: the hub's entries may still be in it", file.display()),
            ClientError::UnknownFormat { client, format } => {
                write!(f, "`{format}` is not a format the hub knows (json, jsonc or toml): describe {client} again with `crafthub clients add`.")
            }
            ClientError::NoClaude => f.write_str(NO_CLAUDE),
            ClientError::Refused(why) => write!(f, "Claude Code did not accept the server: {why}"),
            ClientError::NotRemoved(why) => write!(f, "Claude Code could not remove the server: {why}"),
            ClientError::ServerNotCopied { app, folder, why } => {
                write!(f, "could not keep a copy of Claude Code's {app} server in {} ({why}), so it was left as it is.", folder.display())
            }
            ClientError::NotReplaced { app, why, left_in: None } => write!(f, "{why}\nThe {app} server it had is as it was."),
            ClientError::NotReplaced { app, why, left_in: Some(copy) } => {
                write!(f, "{why}\nThe {app} server it had could not be put back: it is in {}.", copy.display())
            }
            ClientError::Each(apps) => f.write_str(&apps.iter().map(|(app, why)| format!("{app}: {why}")).collect::<Vec<_>>().join("\n")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What scripts and people have read so far is printed to the letter.
    #[test]
    fn the_command_line_says_why_in_the_same_words_as_ever() {
        let (file, why) = (|| PathBuf::from("mcp.json"), || "in use".to_string());
        let app = || "figcraft".to_string();
        let refused = || ClientError::Refused("not allowed".to_string());
        let each = vec![(app(), refused()), ("photocraft".to_string(), ClientError::NoClaude)];
        let said = [
            (ClientError::NotRead { file: file(), why: why() }, "could not read mcp.json: in use"),
            (ClientError::NotWritten { file: file(), why: WriteError::System(why()) }, "could not write mcp.json: in use"),
            (ClientError::NotWritten { file: file(), why: WriteError::ReadOnly("real.json".into()) }, "could not write mcp.json: real.json is read-only"),
            (ClientError::NotDeleted { file: file(), why: why() }, "could not delete mcp.json: in use"),
            (
                ClientError::NotCopied { file: file(), folder: "backup".into(), why: why() },
                "could not keep a copy of mcp.json in backup (in use), so it was left as it is.",
            ),
            (
                ClientError::Unfit { file: file(), why: Unfit::NoObject },
                "mcp.json does not hold a JSON object, so it was left as it is. `crafthub snippet <app>` prints the server to add by hand.",
            ),
            (ClientError::Busy { file: file(), lock: "clients.lock".into() }, "mcp.json is being changed by another program (lock clients.lock): try again"),
            (ClientError::NoLock { lock: "clients.lock".into(), why: why() }, "cannot take the lock clients.lock: in use"),
            (ClientError::AlwaysWritten { file: file() }, "mcp.json is being written by another program all the time: try again"),
            (ClientError::MayHave { file: file(), app: Some(app()) }, "could not read mcp.json: the figcraft entry may still be in it"),
            (ClientError::MayHave { file: file(), app: None }, "could not read mcp.json: the hub's entries may still be in it"),
            (
                ClientError::UnknownFormat { client: "mine", format: "yaml".to_string() },
                "`yaml` is not a format the hub knows (json, jsonc or toml): describe mine again with `crafthub clients add`.",
            ),
            (ClientError::NoClaude, NO_CLAUDE),
            (refused(), "Claude Code did not accept the server: not allowed"),
            (ClientError::NotRemoved("busy".to_string()), "Claude Code could not remove the server: busy"),
            (
                ClientError::ServerNotCopied { app: app(), folder: "backup".into(), why: why() },
                "could not keep a copy of Claude Code's figcraft server in backup (in use), so it was left as it is.",
            ),
            (
                ClientError::NotReplaced { app: app(), why: Box::new(refused()), left_in: None },
                "Claude Code did not accept the server: not allowed\nThe figcraft server it had is as it was.",
            ),
            (
                ClientError::NotReplaced { app: app(), why: Box::new(refused()), left_in: Some("copy.json".into()) },
                "Claude Code did not accept the server: not allowed\nThe figcraft server it had could not be put back: it is in copy.json.",
            ),
        ];
        for (error, text) in said {
            assert_eq!(error.to_string(), text);
        }
        assert_eq!(ClientError::Each(each).to_string(), format!("figcraft: {}\nphotocraft: {NO_CLAUDE}", refused()));
    }

    #[test]
    fn what_is_wrong_in_a_file_follows_its_name_in_the_same_words_as_ever() {
        let (key, why) = (|| "servers".to_string(), || "line 2".to_string());
        let said = [
            (Unfit::Invalid { format: Format::Json, why: why() }, "is not plain JSON (line 2)"),
            (Unfit::Invalid { format: Format::Jsonc, why: why() }, "is not valid JSON with comments (line 2)"),
            (Unfit::Invalid { format: Format::Toml, why: why() }, "is not valid TOML (line 2)"),
            (Unfit::NoObject, "does not hold a JSON object"),
            (Unfit::OtherUnderKey { format: Format::Json, key: key() }, "has a `servers` that is not an object"),
            (Unfit::OtherUnderKey { format: Format::Jsonc, key: key() }, "has a `servers` that is not an object"),
            (Unfit::OtherUnderKey { format: Format::Toml, key: key() }, "has a `servers` that is not a table"),
            (Unfit::KeyTwice { key: key() }, "has `servers` in it twice"),
            (Unfit::AppTwice { app: "figcraft".to_string(), key: key() }, "has `figcraft` twice in its `servers`"),
        ];
        for (unfit, text) in said {
            assert_eq!(unfit.to_string(), text);
        }
    }
}
