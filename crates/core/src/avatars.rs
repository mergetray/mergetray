//! People's and apps' GitHub avatars. The interface has no network access, so
//! the core fetches each avatar through `gh` and hands it over as a `data:`
//! URL, keeping it for the rest of the run.

use std::collections::HashMap;

use base64::Engine;

use crate::error::CoreError;
use crate::service::Core;

/// Where GitHub serves avatars; the only host fetched.
const AVATAR_HOST: &str = "avatars.githubusercontent.com";
/// Avatars are small; anything larger isn't one.
const MAX_AVATAR_BYTES: usize = 1024 * 1024;
/// How many avatars a run keeps before starting over.
const MAX_KEPT: usize = 500;

/// Avatars fetched this run, by address, as `data:` URLs.
#[derive(Debug, Default)]
pub(crate) struct Avatars(HashMap<String, String>);

impl Core {
    /// The GitHub avatar at `url`, as a `data:` URL. Only addresses on
    /// GitHub's avatar host are fetched.
    pub fn avatar(&self, url: &str) -> Result<String, CoreError> {
        let not_avatar = || CoreError::invalid(format!("{url} isn't a GitHub avatar."));
        let parsed = url::Url::parse(url).map_err(|_error| not_avatar())?;
        if parsed.scheme() != "https"
            || parsed.host_str() != Some(AVATAR_HOST)
            || parsed.port().is_some()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(not_avatar());
        }
        if let Some(kept) = self.kept_avatars()?.0.get(parsed.as_str()) {
            return Ok(kept.clone());
        }
        let bytes = self.deps.github.avatar(parsed.as_str())?;
        let mime = image_type(&bytes)
            .filter(|_| bytes.len() <= MAX_AVATAR_BYTES)
            .ok_or_else(|| CoreError::invalid(format!("The avatar at {url} isn't an image.")))?;
        let data = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        );
        let mut kept = self.kept_avatars()?;
        if kept.0.len() >= MAX_KEPT {
            kept.0.clear();
        }
        let _previous = kept.0.insert(parsed.as_str().to_owned(), data.clone());
        Ok(data)
    }

    fn kept_avatars(&self) -> Result<std::sync::MutexGuard<'_, Avatars>, CoreError> {
        self.avatars
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)
    }
}

/// An image's media type from its first bytes, for the formats GitHub serves avatars in.
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()) {
        Some("image/webp")
    } else {
        None
    }
}
