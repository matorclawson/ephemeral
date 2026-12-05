use std::fmt;

/// A refused or failed call. `code` is the name contracts/v1 compares; the text is for people.
#[derive(Debug)]
pub enum Error {
    Invalid(String),
    Missing,
    UnknownDefinition(String),
    VersionConflict,
    Database(rusqlite::Error),
    Json(serde_json::Error),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Error::Invalid(_) => "invalid",
            Error::Missing => "missing",
            Error::UnknownDefinition(_) => "unknown_definition",
            Error::VersionConflict => "version_conflict",
            Error::Database(_) | Error::Json(_) => "other",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(m) | Error::UnknownDefinition(m) => f.write_str(m),
            Error::Missing => f.write_str("run does not exist"),
            Error::VersionConflict => f.write_str("version already registered with another definition"),
            Error::Database(e) => write!(f, "sqlite: {e}"),
            Error::Json(e) => write!(f, "json: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Database(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
