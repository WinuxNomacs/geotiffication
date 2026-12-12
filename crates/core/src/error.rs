use std::fmt;

use gdal::errors::GdalError;

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, in words meant for the person using the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }

    /// Says what was being done when this error happened.
    pub(crate) fn context(self, doing: impl fmt::Display) -> Self {
        Error(format!("{doing}: {}", self.0))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<GdalError> for Error {
    fn from(error: GdalError) -> Self {
        let message = match &error {
            GdalError::CplError { msg, .. } | GdalError::NullPointer { msg, .. }
                if !msg.is_empty() =>
            {
                msg.clone()
            }
            _ => error.to_string(),
        };
        Error(printable(&message))
    }
}

/// Text that came from a file, safe to show: a control character could otherwise drive the user's terminal.
pub(crate) fn printable(text: &str) -> String {
    let visible: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    visible.trim().to_owned()
}
