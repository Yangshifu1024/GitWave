//! Shared entry creation for Git credentials and AI provider keys.

use gitwave_domain::{
    error::{AppError, Result},
    error_codes::infra::KEYCHAIN_ERROR,
};
use keyring::Entry;

/// Service namespace for credentials remembered for Git remotes.
pub const SERVICE_REMOTE: &str = "gitwave.remote";

/// Open an entry in the specified service namespace.
pub fn entry_in_service(service: &str, account: &str) -> Result<Entry> {
    Entry::new(service, account).map_err(|error| {
        AppError::unknown_with(
            KEYCHAIN_ERROR,
            format!("keychain: {error}"),
            &[("error", error.to_string())],
        )
    })
}
