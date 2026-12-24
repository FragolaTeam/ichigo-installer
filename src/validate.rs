//! Validation of what callers hand to the engines, in one place.
//!
//! The engines used to discover a bad input deep inside a run (an empty URL became a network
//! error, an empty slot became a hidden file called `.manifest.zst`). These checks run **before any
//! network or disk access** and fail with [`InstallError::InvalidData`] naming the offending field,
//! so the launcher can show "the job is misconfigured" instead of a connection error.
//!
//! The rules are deliberately the weakest that rule out nonsense; they never reject anything that
//! worked before:
//!
//! | input | rule |
//! | --- | --- |
//! | slot | not blank |
//! | URL | starts with `http://` or `https://` and has something after it |

use crate::error::{InstallError, Result};

/// A slot names the stored manifest, journal and pre-download cache of one piece of a game.
pub fn slot(slot: &str) -> Result<()> {
    if slot.trim().is_empty() {
        return Err(invalid("slot", "must not be blank"));
    }
    Ok(())
}

/// `field` is the name the caller knows (`"manifest_url"`), used in the message.
pub fn http_url(field: &str, value: &str) -> Result<()> {
    let value = value.trim();
    let rest = ["http://", "https://"].iter().find_map(|scheme| {
        value
            .get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .map(|_| &value[scheme.len()..])
    });
    match rest {
        Some(rest) if !rest.is_empty() => Ok(()),
        _ => Err(invalid(field, "must be an http:// or https:// URL")),
    }
}

fn invalid(field: &str, rule: &str) -> InstallError {
    InstallError::InvalidData(format!("invalid job: {field} {rule}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_must_not_be_blank() {
        assert!(slot("game").is_ok());
        assert!(slot("en-us").is_ok());
        assert!(slot("").is_err());
        assert!(slot("  ").is_err());
    }

    #[test]
    fn urls_need_an_http_scheme_and_a_rest() {
        assert!(http_url("u", "https://cdn.example/x").is_ok());
        assert!(http_url("u", "HTTP://127.0.0.1:80").is_ok());
        for bad in ["", "ftp://x", "https://", "cdn.example/x", "http:/x"] {
            let error = http_url("manifest_url", bad).unwrap_err();
            assert_eq!(
                error.to_string(),
                "unexpected data from the server: invalid job: manifest_url must be an http:// or https:// URL",
                "{bad:?}"
            );
        }
    }
}
