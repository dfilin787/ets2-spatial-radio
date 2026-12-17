//! Error type shared by the injection paths.

use std::fmt;

#[derive(Debug)]
pub enum InjectError {
    /// Win32 API returned an error; carries GetLastError().
    Win32(&'static str, u32),
    /// Process/module discovery failed.
    NotFound(String),
    /// A prerequisite file is missing.
    MissingFile(String),
}

impl fmt::Display for InjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InjectError::Win32(what, code) => {
                write!(f, "{what} failed (Win32 error {code})")
            }
            InjectError::NotFound(what) => write!(f, "{what} not found"),
            InjectError::MissingFile(path) => write!(f, "file missing: {path}"),
        }
    }
}

impl std::error::Error for InjectError {}
