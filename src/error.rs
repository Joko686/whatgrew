use std::path::{Path, PathBuf};
use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

/// Everything that stops whatgrew from answering. Problems inside the scanned
/// tree are not errors: they become [`crate::model::Flags`] on the folder.
#[derive(Debug)]
pub enum Error {
    /// A file or folder whatgrew itself needs could not be used.
    Io { what: &'static str, path: PathBuf, source: io::Error },
    /// A snapshot file is damaged or was not written by whatgrew.
    Damaged { path: PathBuf, reason: String },
    /// A snapshot was written by a newer whatgrew.
    TooNew { path: PathBuf, version: u16 },
    /// Anything the user can fix by changing the command line.
    Usage(String),
}

impl Error {
    pub fn io(what: &'static str, path: impl AsRef<Path>, source: io::Error) -> Self {
        Error::Io { what, path: path.as_ref().to_owned(), source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { what, path, source } => {
                write!(f, "cannot {what} {}: {source}", path.display())
            }
            Error::Damaged { path, reason } => {
                write!(f, "snapshot {} is damaged: {reason}", path.display())
            }
            Error::TooNew { path, version } => write!(
                f,
                "snapshot {} uses format {version}, which needs a newer whatgrew",
                path.display()
            ),
            Error::Usage(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
