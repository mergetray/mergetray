//! The worker Dingus's skins run in (`src/lib/dingus/worker.ts`) gets its own
//! content security policy. Tauri only puts the app's policy on HTML pages, so
//! without this a worker script would run under none at all. This policy lets
//! the worker load its own bundle and a skin's module (a `blob:` URL it makes
//! itself), and nothing else: no network and no other scripts. `WebKit` checks a
//! module worker's own imports against `worker-src`, so that allows the same.
//! `pnpm dev` serves the same policy from Vite (`vite.config.ts`).

use std::borrow::Cow;

use tauri::http::header::CONTENT_SECURITY_POLICY;
use tauri::http::{HeaderValue, Request, Response};

/// Shared with `vite.config.ts`, so the dev server and the app agree.
const POLICY: &str = include_str!("../../skin-worker-csp.txt");

/// The skin worker's bundle, named in `vite.config.ts` (`worker.rolldownOptions`).
fn is_skin_worker(path: &str) -> bool {
    path.starts_with("/assets/dingus-skin-worker-")
        && std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("js"))
}

/// Adds the skin worker's policy to its response, from a webview's
/// `on_web_resource_request` hook.
pub(crate) fn add_policy(request: &Request<Vec<u8>>, response: &mut Response<Cow<'static, [u8]>>) {
    if !is_skin_worker(request.uri().path()) {
        return;
    }
    match HeaderValue::from_str(POLICY.trim()) {
        Ok(value) => {
            let _previous = response
                .headers_mut()
                .insert(CONTENT_SECURITY_POLICY, value);
        }
        Err(error) => tracing::error!(%error, "the skin worker's policy isn't a valid header"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served(path: &str) -> Option<String> {
        let request = Request::builder()
            .uri(format!("tauri://localhost{path}"))
            .body(Vec::new())
            .unwrap();
        let mut response = Response::new(Cow::Borrowed(&b""[..]));
        add_policy(&request, &mut response);
        response
            .headers()
            .get(CONTENT_SECURITY_POLICY)
            .map(|value| value.to_str().unwrap().to_owned())
    }

    #[test]
    fn only_the_skin_worker_gets_the_policy() {
        let policy = served("/assets/dingus-skin-worker-D6vH-mwl.js").unwrap();
        assert!(policy.contains("connect-src 'none'"), "{policy}");
        assert!(policy.contains("script-src 'self' blob:"), "{policy}");
        assert!(!policy.contains("unsafe-eval"), "{policy}");
        assert_eq!(served("/assets/index-abc.js"), None);
        assert_eq!(served("/index.html"), None);
    }
}
