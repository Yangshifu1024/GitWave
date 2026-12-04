use std::{
    io::{self, Read},
    sync::OnceLock,
    time::Duration,
};

use reqwest::{blocking::Client, header, redirect, StatusCode, Url};
use tokio::runtime::{Builder, Runtime};

pub fn runtime() -> Result<&'static Runtime, &'static io::Error> {
    static RUNTIME: OnceLock<io::Result<Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
        })
        .as_ref()
}

type UpdateSink<'a> = &'a mut dyn FnMut(u64, &[u8], Option<u64>) -> Result<(), String>;

pub fn fetch_update(url: &str, from: u64, sink: UpdateSink<'_>) -> Result<(), String> {
    fn allowed(url: &Url) -> bool {
        url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
    }

    let url = Url::parse(url).map_err(|error| error.to_string())?;
    if !allowed(&url) {
        return Err("Updates require HTTPS or a loopback test feed".into());
    }
    let error_message = |error: reqwest::Error| error.without_url().to_string();
    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 || !allowed(attempt.url()) {
                attempt.error("Invalid update redirect")
            } else if attempt.url().scheme() == "http"
                && attempt
                    .previous()
                    .last()
                    .is_some_and(|prior| prior.origin() != attempt.url().origin())
            {
                attempt.error("Update redirect changed to an insecure origin")
            } else {
                attempt.follow()
            }
        }));
    let builder = if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
        builder.no_proxy()
    } else {
        super::proxy::snapshot().configure_blocking_http(builder)
    };
    let client = builder.build().map_err(error_message)?;
    let mut request = client.get(url).header(header::ACCEPT_ENCODING, "identity");
    if from > 0 {
        request = request.header(header::RANGE, format!("bytes={from}-"));
    }
    let mut response = request.send().map_err(error_message)?;
    let (mut offset, total, expected) = match response.status() {
        StatusCode::OK => (0, response.content_length(), response.content_length()),
        StatusCode::PARTIAL_CONTENT if from > 0 => {
            let (length, total) = response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| content_range(value, from))
                .filter(|(length, _)| {
                    response
                        .content_length()
                        .is_none_or(|actual| actual == *length)
                })
                .ok_or_else(|| "Invalid update download byte range".to_owned())?;
            (from, total, Some(length))
        }
        StatusCode::RANGE_NOT_SATISFIABLE if from > 0 => return Ok(()),
        status => return Err(format!("Update download returned HTTP {}", status.as_u16())),
    };
    let start = offset;
    let mut bytes = vec![0; 64 * 1024];
    loop {
        let length = response
            .read(&mut bytes)
            .map_err(|error| error.to_string())?;
        if length == 0 {
            break;
        }
        let end = offset
            .checked_add(length as u64)
            .filter(|end| expected.is_none_or(|expected| end - start <= expected))
            .ok_or_else(|| "Update download exceeded its declared length".to_owned())?;
        sink(offset, &bytes[..length], total)?;
        offset = end;
    }
    if expected.is_some_and(|expected| offset - start != expected) {
        return Err("Update download ended before the declared length".into());
    }
    Ok(())
}

fn content_range(value: &str, expected_start: u64) -> Option<(u64, Option<u64>)> {
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = start.parse::<u64>().ok()?;
    let end = end.parse::<u64>().ok()?;
    let total = match total {
        "*" => None,
        n => Some(n.parse::<u64>().ok()?),
    };
    if start != expected_start || total.is_some_and(|total| end >= total) {
        return None;
    }
    let length = end.checked_sub(start)?.checked_add(1)?;
    Some((length, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn update_transport_reports_the_resume_offset_and_total() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/archive", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                request.push_str(&line);
            }
            assert!(request.to_ascii_lowercase().contains("range: bytes=3-\r\n"));
            stream.write_all(
                b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nConnection: close\r\n\r\ndef",
            ).unwrap();
        });
        let mut received = b"abc".to_vec();
        fetch_update(&url, 3, &mut |offset, bytes, total| {
            assert_eq!(offset, received.len() as u64);
            assert_eq!(total, Some(6));
            received.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap();
        server.join().unwrap();
        assert_eq!(received, b"abcdef");
    }

    #[test]
    fn update_transport_rejects_an_unexpected_response_range() {
        assert_eq!(content_range("bytes 3-5/6", 3), Some((3, Some(6))));
        assert_eq!(content_range("bytes 3-5/6", 2), None);
        assert_eq!(content_range("bytes 3-6/6", 3), None);
    }
}
