//! Linux user-data locations.

use std::path::PathBuf;

use crate::Error;

/// Default FamCore data root.
///
/// Uses `$XDG_DATA_HOME/famcore`, falling back to `$HOME/.local/share/famcore`. The directory is
/// never created here; each store creates the subdirectory it needs.
///
/// # Errors
///
/// Returns [`Error::NoDataDir`] when neither environment variable is usable.
pub fn default_data_dir() -> Result<PathBuf, Error> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        let path = PathBuf::from(xdg);
        if path.is_absolute() {
            return Ok(path.join("famcore"));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let path = PathBuf::from(home);
        if path.is_absolute() {
            return Ok(path.join(".local/share/famcore"));
        }
    }
    Err(Error::NoDataDir)
}
