//! Fuzz the Desktop API's HTTP parsing: the request reader, the WebSocket frame reader, and the query parser.
//!
//! The fuzz bytes become the stream the parsers read. The request reader stops at EOF, so a short input simply
//! exercises the partial-message paths; the frame reader refuses a length over the cap before it allocates, so a
//! huge length field cannot blow up the fuzzer.

#![no_main]
use libfuzzer_sys::fuzz_target;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// An in-memory stream over the fuzz bytes: it hands them out once, then reports EOF; writes are discarded.
struct FuzzStream {
    cursor: io::Cursor<Vec<u8>>,
}

impl AsyncRead for FuzzStream {
    fn poll_read(mut self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let n = io::Read::read(&mut self.cursor, buf.initialize_unfilled()).unwrap_or(0);
        buf.advance(n);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for FuzzStream {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fuzz_target!(|data: Vec<u8>| {
    // The query parser is synchronous and borrows the bytes, so it runs before the streams take ownership.
    if let Ok(s) = std::str::from_utf8(&data) {
        let _ = beeper_api::http::parse_query(s);
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("the runtime builds");
    rt.block_on(async {
        // The request reader: a body limit keeps a huge declared body from hanging the fuzzer.
        let mut stream = FuzzStream { cursor: io::Cursor::new(data.clone()) };
        let mut buf = Vec::new();
        let _ = beeper_api::http::read_message(&mut stream, &mut buf, |_| 1 << 20).await;
        // The WebSocket frame reader: the cap is checked before the payload allocation.
        let mut stream = FuzzStream { cursor: io::Cursor::new(data) };
        let _ = beeper_api::http::read_ws_frame(&mut stream, 1 << 20).await;
    });
});
