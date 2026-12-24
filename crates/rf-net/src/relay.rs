//! Which relay servers the app uses. This is the only place that names them, so that an update
//! of the app can change it.

/// Relays to use for `RelayMode::Default`, as https addresses. Empty means the public relays
/// that the networking library ships with (run by its authors, spread over several regions).
pub const DEFAULT_RELAYS: &[&str] = &[];
