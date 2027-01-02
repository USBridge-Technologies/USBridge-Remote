//! Requests to a machine that cannot be reached itself: they go through the
//! stream, each over a line of its own, as HTTP/1.1.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use reqwest::{RequestBuilder, StatusCode};

use super::ApiError;
use crate::http::Answer;

/// Larger than any answer of an agent.
const LARGEST: usize = 64 << 20;
/// What goes over at once. Larger messages do not get through everywhere.
const PIECE: usize = 16 << 10;

/// Bytes both ways, in order. Dropping it ends it.
pub trait Line: Send {
    fn send(&self, bytes: &[u8]) -> bool;
    /// `None` at its end.
    fn next(&mut self) -> BoxFuture<'_, Option<Vec<u8>>>;
}

/// Opens a line; `Unsupported` when the machine has nobody at the other end.
pub type Tunnel = Arc<dyn Fn() -> BoxFuture<'static, Result<Box<dyn Line>, ApiError>> + Send + Sync>;

fn cut(why: &str) -> ApiError {
    ApiError::Malformed(why.to_owned())
}

/// How long the body is.
#[derive(Clone, Copy)]
enum Length {
    Known(usize),
    Pieces,
    ToTheEnd,
}

/// Takes what has come apart, once all of it is there.
fn whole(got: &[u8], ended: bool) -> Result<Option<Answer>, ApiError> {
    let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if ended { Err(cut("it broke off")) } else { Ok(None) };
    };
    let head = String::from_utf8_lossy(&got[..end]);
    let mut lines = head.split("\r\n");
    let status = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|s| StatusCode::from_bytes(s.as_bytes()).ok()).ok_or_else(|| cut("no status"))?;
    let rest = &got[end + 4..];
    if status.is_informational() {
        return whole(rest, ended);
    }
    let mut length = Length::ToTheEnd;
    for (name, value) in lines.filter_map(|l| l.split_once(':')) {
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") && value.eq_ignore_ascii_case("chunked") {
            length = Length::Pieces;
        } else if name.eq_ignore_ascii_case("content-length") && !matches!(length, Length::Pieces) {
            length = Length::Known(value.parse().map_err(|_| cut("no length"))?);
        }
    }
    let body = match length {
        _ if status == StatusCode::NO_CONTENT || status == StatusCode::NOT_MODIFIED => Some(Vec::new()),
        Length::Known(length) => rest.get(..length).map(<[u8]>::to_vec),
        Length::Pieces => pieces(rest)?,
        Length::ToTheEnd => ended.then(|| rest.to_vec()),
    };
    match body {
        Some(body) => Ok(Some(Answer { status, body })),
        None if ended => Err(cut("it broke off")),
        None => Ok(None),
    }
}

/// Puts a chunked body together.
fn pieces(mut rest: &[u8]) -> Result<Option<Vec<u8>>, ApiError> {
    let mut body = Vec::new();
    loop {
        let Some(end) = rest.windows(2).position(|w| w == b"\r\n") else { return Ok(None) };
        let size = std::str::from_utf8(&rest[..end]).ok().and_then(|t| usize::from_str_radix(t.split(';').next()?.trim(), 16).ok());
        let size = size.filter(|s| *s <= LARGEST).ok_or_else(|| cut("no size of a piece"))?;
        if size == 0 {
            return Ok(Some(body));
        }
        let Some(piece) = rest.get(end + 2..end + 2 + size) else { return Ok(None) };
        body.extend_from_slice(piece);
        let Some(next) = rest.get(end + 4 + size..) else { return Ok(None) };
        rest = next;
    }
}

/// The request as it goes out.
fn written(request: &reqwest::Request) -> Vec<u8> {
    let url = request.url();
    let uri = url.query().map_or_else(|| url.path().to_owned(), |query| format!("{}?{query}", url.path()));
    let body = request.body().and_then(reqwest::Body::as_bytes).unwrap_or_default();
    let mut all = format!("{} {uri} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n", request.method(), url.host_str().unwrap_or("usbridge"), body.len()).into_bytes();
    for (name, value) in request.headers() {
        if name != reqwest::header::CONTENT_LENGTH && name != reqwest::header::HOST {
            all.extend_from_slice(name.as_str().as_bytes());
            all.extend_from_slice(b": ");
            all.extend_from_slice(value.as_bytes());
            all.extend_from_slice(b"\r\n");
        }
    }
    all.extend_from_slice(b"\r\n");
    all.extend_from_slice(body);
    all
}

pub(crate) async fn carry(tunnel: &Tunnel, request: RequestBuilder) -> Result<Answer, ApiError> {
    let request = written(&request.build()?);
    let mut line = tunnel().await?;
    if !request.chunks(PIECE).all(|piece| line.send(piece)) {
        return Err(ApiError::Unreachable("the stream is over".into()));
    }
    let mut got = Vec::new();
    loop {
        let piece = line.next().await;
        let ended = piece.is_none();
        got.extend_from_slice(&piece.unwrap_or_default());
        if got.len() > LARGEST {
            return Err(cut("it is too long"));
        }
        if let Some(answer) = whole(&got, ended)? {
            return Ok(answer);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use futures_util::FutureExt;

    use super::*;

    type Sent = Arc<Mutex<Vec<u8>>>;

    struct Told {
        sent: Sent,
        answer: VecDeque<Vec<u8>>,
    }

    impl Line for Told {
        fn send(&self, bytes: &[u8]) -> bool {
            self.sent.lock().unwrap().extend_from_slice(bytes);
            true
        }

        fn next(&mut self) -> BoxFuture<'_, Option<Vec<u8>>> {
            let next = self.answer.pop_front();
            async move { next }.boxed()
        }
    }

    /// Answers every request with this, a few bytes at a time.
    fn tunnel(answer: &'static str, sent: &Sent) -> Tunnel {
        let sent = sent.clone();
        Arc::new(move || {
            let line = Told { sent: sent.clone(), answer: answer.as_bytes().chunks(7).map(<[u8]>::to_vec).collect() };
            async move { Ok(Box::new(line) as Box<dyn Line>) }.boxed()
        })
    }

    async fn ask(answer: &'static str) -> Result<(u16, String), ApiError> {
        crate::init_tls();
        let sent = Sent::default();
        let request = reqwest::Client::new().post("http://pc:8080/api/x?a=1").header("X-Auth-Timestamp", "5").body("hello");
        let answer = carry(&tunnel(answer, &sent), request).await;
        let sent = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
        assert!(sent.starts_with("POST /api/x?a=1 HTTP/1.1\r\nHost: pc\r\n") && sent.contains("\r\nContent-Length: 5\r\nx-auth-timestamp: 5\r\n") && sent.ends_with("\r\n\r\nhello"), "{sent}");
        answer.map(|a| (a.status.as_u16(), String::from_utf8(a.body).unwrap()))
    }

    #[tokio::test]
    async fn answers_of_each_length_are_read() {
        assert_eq!(ask("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef").await.unwrap(), (200, "abc".into()));
        assert_eq!(ask("HTTP/1.1 404 Not Found\r\n\r\nnobody is here").await.unwrap(), (404, "nobody is here".into()));
        assert_eq!(ask("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n2;x=1\r\nef\r\n0\r\n\r\n").await.unwrap(), (200, "abcdef".into()));
        assert_eq!(ask("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 204 No Content\r\n\r\n").await.unwrap(), (204, String::new()));
    }

    #[tokio::test]
    async fn answers_that_break_off_are_no_answers() {
        for bad in ["", "HTTP/1.1 200 OK\r\nContent-Le", "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nab", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", "hello\r\n\r\n"] {
            assert!(matches!(ask(bad).await, Err(ApiError::Malformed(_))), "{bad}");
        }
        let nobody: Tunnel = Arc::new(|| async { Err(ApiError::Unsupported) }.boxed());
        assert!(matches!(carry(&nobody, reqwest::Client::new().get("http://pc/")).await, Err(ApiError::Unsupported)));
    }
}
