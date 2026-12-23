//! The web client: a browser needs nothing but the address of this computer.
//! There are no secrets in it; it asks for the key like any client.

use std::{collections::HashMap, sync::LazyLock};

use axum::{body::Bytes, http::{HeaderMap, Method, StatusCode, Uri, header}, response::{IntoResponse, Redirect, Response}};
use sha2::{Digest, Sha256};

use super::{guard, reply::fail};

static FILES: LazyLock<Files> = LazyLock::new(|| Files::new(include!(concat!(env!("OUT_DIR"), "/web_client.rs"))));

struct File {
    data: &'static [u8],
    /// Tells a new version from one the browser has.
    tag: String,
}

struct Files(HashMap<&'static str, File>);

fn kind(name: &str) -> &'static str {
    match name.rsplit_once('.').map_or("", |(_, end)| end) {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

impl Files {
    fn new(list: &[(&'static str, &'static [u8])]) -> Self {
        Self(list.iter().map(|(name, data)| (*name, File { data, tag: format!("\"{}\"", hex::encode(&Sha256::digest(data)[..12])) })).collect())
    }

    fn answer(&self, path: &str, headers: &HeaderMap) -> Response {
        let name = match path.trim_start_matches('/') {
            // What stands behind the # survives this.
            "app" => return Redirect::to("/").into_response(),
            "" => "index.html",
            "lite" => "lite.html",
            name => name,
        };
        let takes = guard::header(headers, header::ACCEPT_ENCODING.as_str());
        let packed = [("br", "br"), ("gzip", "gz")];
        let found = packed.iter().filter(|(encoding, _)| takes.contains(encoding)).find_map(|(encoding, end)| Some((self.0.get(format!("{name}.{end}").as_str())?, Some(*encoding))));
        let Some((file, encoding)) = found.or_else(|| Some((self.0.get(name)?, None))) else {
            return match name {
                _ if packed.iter().any(|(_, end)| self.0.contains_key(format!("{name}.{end}").as_str())) => (StatusCode::NOT_ACCEPTABLE, "this browser cannot unpack it").into_response(),
                "index.html" | "lite.html" => (StatusCode::NOT_FOUND, "This agent comes without the web client. Open https://web.usbridge.io instead.").into_response(),
                _ => fail(StatusCode::NOT_FOUND, "not_found", ""),
            };
        };
        // Asked for each time, or an update would come late.
        let about = [(header::ETAG, file.tag.as_str()), (header::CACHE_CONTROL, "no-cache"), (header::VARY, "Accept-Encoding"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")];
        if guard::header(headers, header::IF_NONE_MATCH.as_str()).contains(&file.tag) {
            return (StatusCode::NOT_MODIFIED, about).into_response();
        }
        let mut answer = (about, [(header::CONTENT_TYPE, kind(name))], Bytes::from_static(file.data)).into_response();
        if let Some(encoding) = encoding {
            answer.headers_mut().insert(header::CONTENT_ENCODING, encoding.parse().expect("a plain word"));
        }
        answer
    }
}

/// For everything that is not of the API.
pub(super) async fn page(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    if !matches!(method, Method::GET | Method::HEAD) || ["/api/", "/webrtc/"].iter().any(|p| path.starts_with(p)) {
        return fail(StatusCode::NOT_FOUND, "not_found", "");
    }
    FILES.answer(path, &headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_gets_the_web_client() {
        let files = Files::new(&[("index.html", b"index"), ("lite.html", b"lite"), ("app.wasm.gz", b"packed")]);
        let ask = |path: &str, headers: &[(header::HeaderName, &str)]| files.answer(path, &headers.iter().map(|(n, v)| (n.clone(), v.parse().unwrap())).collect());
        let html = ask("/", &[]);
        assert_eq!((html.status(), &html.headers()[header::CONTENT_TYPE]), (StatusCode::OK, &"text/html; charset=utf-8".parse().unwrap()));
        assert_eq!(ask("/lite", &[]).status(), 200);
        assert_eq!(ask("/app", &[]).headers()[header::LOCATION], "/");
        let packed = ask("/app.wasm", &[(header::ACCEPT_ENCODING, "gzip, br")]);
        assert_eq!((&packed.headers()[header::CONTENT_ENCODING], &packed.headers()[header::CONTENT_TYPE]), (&"gzip".parse().unwrap(), &"application/wasm".parse().unwrap()));
        let tag = packed.headers()[header::ETAG].to_str().unwrap();
        assert_eq!(ask("/app.wasm", &[(header::ACCEPT_ENCODING, "gzip"), (header::IF_NONE_MATCH, tag)]).status(), 304);
        assert_eq!(ask("/app.wasm", &[]).status(), 406);
        assert_eq!((ask("/other.js", &[]).status(), ask("/../secret", &[]).status()), (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND));
        assert_eq!(Files::new(&[]).answer("/", &HeaderMap::new()).status(), 404);
    }
}
