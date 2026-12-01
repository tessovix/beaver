//! The rule of a base address of a provider.

use reqwest::Url;

use super::ProviderError;

#[cfg(test)]
mod tests;

const MAX_CHARS: usize = 2048;

/// Checks a base address, and returns its saved form with no final `/` and no final `/v1`.
///
/// The scheme is `https`, or `http` for `127.0.0.1`, `[::1]`, or `localhost`. The address has no
/// user information, query, or fragment.
pub fn base_url(text: &str) -> Result<String, ProviderError> {
    // The parser removes some of these characters without an error.
    let odd = |c: char| c.is_whitespace() || c.is_control() || c == '\\';
    if text.len() > MAX_CHARS || text.chars().any(odd) {
        return Err(ProviderError::Address);
    }
    let url = Url::parse(text).map_err(|_| ProviderError::Address)?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
    let scheme = url.scheme() == "https" || (url.scheme() == "http" && loopback);
    // The parser drops an empty user name, so the text is checked for `@` too.
    let authority = text
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default());
    let user = !url.username().is_empty()
        || url.password().is_some()
        || authority.is_none_or(|a| a.is_empty() || a.contains('@'));
    if !scheme || user || url.query().is_some() || url.fragment().is_some() {
        return Err(ProviderError::Address);
    }
    // The path is the end of the address, because it has no query and no fragment.
    let origin = &url.as_str()[..url.as_str().len() - url.path().len()];
    // The proxy adds a path that starts with `/v1`.
    let mut path = url.path().trim_end_matches('/');
    while let Some(rest) = path.strip_suffix("/v1") {
        path = rest.trim_end_matches('/');
    }
    Ok(format!("{origin}{path}"))
}
