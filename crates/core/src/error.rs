use std::fmt;
use std::path::Path;

use gdal::errors::GdalError;

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, in words meant for the person using the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
    cancelled: bool,
}

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Error {
            message: message.into(),
            cancelled: false,
        }
    }

    pub(crate) fn cancelled() -> Self {
        Error {
            message: "cancelled".into(),
            cancelled: true,
        }
    }

    /// The caller stopped the work; nothing went wrong.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    /// Rewords what GDAL says about a file it cannot open: the caller names the file already.
    pub(crate) fn about_opening(self, file: &Path) -> Self {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let message = self
            .message
            .strip_prefix(&format!("{}: ", printable(&name)))
            .unwrap_or(&self.message);
        match message
            .strip_prefix("Cannot open TIFF file due to missing codec ")
            .map(|codec| codec.trim_end_matches('.'))
        {
            Some(codec) => {
                let codec = codec.strip_prefix("of ").unwrap_or(codec);
                Error::new(format!("its compression ({codec}) is not supported"))
            }
            None => Error::new(message),
        }
    }

    /// Says what was being done when this error happened.
    pub(crate) fn context(self, doing: impl fmt::Display) -> Self {
        Error {
            message: format!("{doing}: {}", self.message),
            ..self
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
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
        Error::new(printable(&message))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_on_opening_names_the_problem_and_leaves_the_file_to_the_caller() {
        for (from_gdal, expected) in [
            (
                "map.tif: Cannot open TIFF file due to missing codec JXL.",
                "its compression (JXL) is not supported",
            ),
            (
                "map.tif: Cannot open TIFF file due to missing codec of code 65535.",
                "its compression (code 65535) is not supported",
            ),
            (
                "map.tif: Too many blocks: 60000 x 60000",
                "Too many blocks: 60000 x 60000",
            ),
            ("something else", "something else"),
        ] {
            let error = Error::new(from_gdal).about_opening(Path::new("folder/map.tif"));
            assert_eq!(error.to_string(), expected);
        }
    }
}
