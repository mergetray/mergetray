//! People's and apps' GitHub avatars, which the core fetches so the interface
//! needs no network access.

use super::*;

const AVATAR: &str = "https://avatars.githubusercontent.com/in/347564?v=4&s=64";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

#[test]
fn avatars_are_fetched_once_and_shown_as_data_urls() {
    let h = harness();
    let _previous = h
        .github
        .avatars
        .lock()
        .unwrap()
        .insert(AVATAR.to_owned(), PNG.to_vec());

    let start = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let _worker = scope.spawn(|| {
                let _leader = start.wait();
                assert_eq!(
                    h.core.avatar(AVATAR).unwrap(),
                    "data:image/png;base64,iVBORw0KGgo="
                );
            });
        }
    });
    assert_eq!(*h.github.avatar_reads.lock().unwrap(), [AVATAR]);
}

#[test]
fn avatars_only_come_from_githubs_avatar_host() {
    let h = harness();
    for url in [
        "http://avatars.githubusercontent.com/u/1",
        "https://example.com/u/1.png",
        "https://avatars.githubusercontent.com.example.com/u/1",
        "https://user@avatars.githubusercontent.com/u/1",
        "https://avatars.githubusercontent.com:8443/u/1",
        "not a url",
    ] {
        let error = ApiError::from(h.core.avatar(url).unwrap_err());
        assert_eq!(error.kind, ApiErrorKind::Invalid, "{url}: {error:?}");
    }
    assert!(h.github.avatar_reads.lock().unwrap().is_empty());
}

#[test]
fn an_avatar_that_isnt_an_image_is_an_error() {
    let h = harness();
    let _previous = h
        .github
        .avatars
        .lock()
        .unwrap()
        .insert(AVATAR.to_owned(), b"<html>Not found</html>".to_vec());

    let error = ApiError::from(h.core.avatar(AVATAR).unwrap_err());
    assert!(error.message.contains("isn't an image"), "{error:?}");
}

#[test]
fn a_failed_avatar_fetch_shows_githubs_error() {
    let h = harness();
    let error = ApiError::from(h.core.avatar(AVATAR).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Source, "{error:?}");
    assert_eq!(*h.github.avatar_reads.lock().unwrap(), [AVATAR]);
}
