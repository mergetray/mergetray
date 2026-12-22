//! GitHub avatars for the pull request page. The interface can't reach the
//! network, so the core fetches each avatar through `gh` and hands it over as
//! a `data:` URL, keeping what it fetched for the rest of the run.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::error::CoreError;
use crate::service::Core;

/// Where GitHub serves avatars; the only host fetched.
const AVATAR_HOST: &str = "avatars.githubusercontent.com";
/// Avatars are asked for at 64 pixels; anything much bigger isn't one.
const MAX_AVATAR_BYTES: usize = 1024 * 1024;
/// How many avatars stay in memory before the cache starts over.
const MAX_CACHED: usize = 500;

/// Avatars fetched this run, as `data:` URLs by address.
#[derive(Debug, Default)]
pub(crate) struct AvatarCache(HashMap<String, String>);

impl Core {
    /// A GitHub avatar, from an address in a snapshot's `avatars`, as a
    /// `data:` URL. Each address is fetched once per run.
    pub fn pull_request_avatar(&self, url: &str) -> Result<String, CoreError> {
        if !is_avatar_address(url) {
            return Err(CoreError::invalid(format!(
                "{url} isn't a GitHub avatar address"
            )));
        }
        if let Some(cached) = self.avatar_cache().0.get(url) {
            return Ok(cached.clone());
        }
        let bytes = self.deps.github.image(url)?;
        let mime = image_mime(&bytes)
            .filter(|_| bytes.len() <= MAX_AVATAR_BYTES)
            .ok_or_else(|| {
                CoreError::invalid(format!("GitHub's avatar at {url} isn't an image"))
            })?;
        let data = format!("data:{mime};base64,{}", BASE64.encode(&bytes));
        let mut cache = self.avatar_cache();
        if cache.0.len() >= MAX_CACHED {
            cache.0.clear();
        }
        let _previous = cache.0.insert(url.to_owned(), data.clone());
        Ok(data)
    }

    fn avatar_cache(&self) -> std::sync::MutexGuard<'_, AvatarCache> {
        self.avatars
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn is_avatar_address(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|parsed| {
        parsed.scheme() == "https"
            && parsed.host_str() == Some(AVATAR_HOST)
            && parsed.port().is_none()
            && parsed.username().is_empty()
            && parsed.password().is_none()
    })
}

/// The image type its first bytes show: PNG, JPEG, GIF or WebP. SVG and
/// anything else is refused.
pub(super) fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{image_mime, is_avatar_address};

    #[test]
    fn recognizes_the_image_types_github_serves() {
        assert_eq!(image_mime(b"\xFF\xD8\xFF\xE0rest"), Some("image/jpeg"));
        assert_eq!(image_mime(b"GIF89a..."), Some("image/gif"));
        assert_eq!(image_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_mime(b"<svg xmlns"), None);
        assert_eq!(image_mime(b""), None);
    }

    #[test]
    fn accepts_only_https_avatar_addresses() {
        assert!(is_avatar_address(
            "https://avatars.githubusercontent.com/in/347564?s=64&v=4"
        ));
        assert!(!is_avatar_address(
            "https://AVATARS.githubusercontent.com.evil/u/1"
        ));
        assert!(!is_avatar_address("https://github.com/octocat.png"));
    }
}
