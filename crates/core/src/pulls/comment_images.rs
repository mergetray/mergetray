//! Images in pull request comments, such as the animations and badges that
//! review bots post. The interface can't reach the network, so the core
//! fetches each image through `gh` and hands it over as a `data:` URL,
//! keeping what it fetched for the rest of the run.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use super::avatars::image_mime;
use crate::error::CoreError;
use crate::service::Core;
use crate::tools::github::MAX_IMAGE_BYTES;

/// How many bytes of `data:` URLs stay in memory before the cache starts over.
const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;

/// Comment images fetched this run, as `data:` URLs by address.
#[derive(Debug, Default)]
pub(crate) struct CommentImageCache {
    images: HashMap<String, String>,
    bytes: usize,
}

impl Core {
    /// An image from a pull request comment, as a `data:` URL. Only https
    /// addresses that name a public host are fetched (a best-effort check;
    /// `gh` still follows redirects and resolves names), and only PNG, JPEG,
    /// GIF and WebP images are returned. Each address is fetched once per run;
    /// failures aren't kept, so a later view tries again.
    pub fn comment_image(&self, url: &str) -> Result<String, CoreError> {
        if !is_public_image_address(url) {
            return Err(CoreError::invalid(format!(
                "{url} isn't an https image address MergeTray can load"
            )));
        }
        if let Some(cached) = self.comment_image_cache().images.get(url) {
            return Ok(cached.clone());
        }
        let bytes = self.deps.github.image(url)?;
        // `gh` stops at this size while downloading; this covers other adapters.
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(CoreError::invalid(format!(
                "The image at {url} is larger than {} MB",
                MAX_IMAGE_BYTES / 1024 / 1024
            )));
        }
        let mime = image_mime(&bytes).ok_or_else(|| {
            CoreError::invalid(format!("{url} isn't a PNG, JPEG, GIF or WebP image"))
        })?;
        let data = format!("data:{mime};base64,{}", BASE64.encode(&bytes));
        let mut cache = self.comment_image_cache();
        if cache.bytes.saturating_add(data.len()) > MAX_CACHED_BYTES {
            cache.images.clear();
            cache.bytes = 0;
        }
        cache.bytes = cache.bytes.saturating_add(data.len());
        if let Some(previous) = cache.images.insert(url.to_owned(), data.clone()) {
            cache.bytes = cache.bytes.saturating_sub(previous.len());
        }
        Ok(data)
    }

    fn comment_image_cache(&self) -> std::sync::MutexGuard<'_, CommentImageCache> {
        self.comment_images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// An https address on a public host name: no IP addresses, ports,
/// credentials, or names that only resolve on a local network.
///
/// This is best-effort, not a guard against requests to the local network:
/// it only sees the address as written. `gh` resolves the name and follows
/// redirects itself, so a public name that resolves to, or redirects to, a
/// local address is still requested. Only the reply's bytes are kept, and
/// only if they're an image. Fetching directly, rather than through GitHub's
/// image proxy, also shows the image's server the user's IP address.
fn is_public_image_address(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(url::Host::Domain(host)) = parsed.host() else {
        return false;
    };
    let host = host.trim_end_matches('.');
    parsed.scheme() == "https"
        && parsed.port().is_none()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && host.contains('.')
        && ![".local", ".localhost", ".internal", ".home.arpa", ".lan"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::is_public_image_address;

    #[test]
    fn accepts_public_https_addresses_only() {
        assert!(is_public_image_address(
            "https://storage.googleapis.com/coderabbit_public_assets/a.gif"
        ));
        assert!(is_public_image_address(
            "https://github.com/user-attachments/assets/1234"
        ));
        assert!(!is_public_image_address("https://api.localhost/a.gif"));
        assert!(!is_public_image_address("https://10.0.0.1/a.gif"));
        assert!(!is_public_image_address("https://router.lan/a.gif"));
    }
}
