use super::*;
use gitwave_domain::error_codes::git::CLONE_NETWORK;
use std::{
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

fn listen() -> TcpListener {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

fn accept(listener: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                // Winsock accepts streams in the listener's nonblocking mode.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                return stream;
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "missing Git HTTP request");
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("could not accept Git HTTP request: {error}"),
        }
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut headers = String::new();
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            return headers;
        }
        headers.push_str(&line);
    }
}

fn authenticated_redirect(listener: &TcpListener, location: &str) {
    let mut first = accept(listener);
    assert!(
        !read_request(&mut first)
            .to_ascii_lowercase()
            .contains("authorization:")
    );
    first.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    drop(first);

    let mut second = accept(listener);
    assert!(
        read_request(&mut second)
            .to_ascii_lowercase()
            .contains("authorization: basic")
    );
    write!(
        second,
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
}

fn protected_clone(url: &str) -> AppError {
    let root = tempfile::tempdir().unwrap();
    let fixture = InlineAuth::new("gitwave-fixture".into(), "dummy-token".into(), false);
    clone_remote_in(
        url,
        &root.path().join("clone"),
        None,
        None,
        Some(&fixture),
        Some(CredentialStorageSlot::new()),
        true,
    )
    .expect_err("the fixture ends before delivering a pack")
}

// Reply to unexpected requests so a regression fails without hanging the clone.
fn observe_connections(other: TcpListener) -> (Arc<AtomicBool>, thread::JoinHandle<bool>) {
    let finished = Arc::new(AtomicBool::new(false));
    let observer_finished = finished.clone();
    let observer = thread::spawn(move || {
        loop {
            match other.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return true;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if observer_finished.load(Ordering::Relaxed) {
                        return false;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("unexpected observer error: {error}"),
            }
        }
    });

    (finished, observer)
}

#[test]
fn authenticated_clone_rejects_a_new_port_before_connecting() {
    let source = listen();
    let other = listen();
    let source_url = format!("http://{}/fixture.git", source.local_addr().unwrap());
    let location = format!(
        "http://{}/fixture.git/info/refs?service=git-upload-pack",
        other.local_addr().unwrap()
    );

    let (finished, observer) = observe_connections(other);

    let origin = thread::spawn(move || authenticated_redirect(&source, &location));
    let error = protected_clone(&source_url);
    finished.store(true, Ordering::Relaxed);
    let connected = observer.join().unwrap();
    origin.join().unwrap();

    assert!(!connected, "redirect target received a connection");
    assert_eq!(error.code(), CLONE_NETWORK);
    assert!(
        error
            .to_string()
            .contains("cannot redirect to a different origin"),
        "{error}"
    );
}

#[test]
fn authenticated_clone_can_follow_a_path_redirect_on_the_same_origin() {
    let source = listen();
    let source_url = format!("http://{}/fixture.git", source.local_addr().unwrap());
    let origin = thread::spawn(move || {
        authenticated_redirect(&source, "/moved.git/info/refs?service=git-upload-pack");
        let mut stream = accept(&source);
        let request = read_request(&mut stream);
        assert!(request.starts_with("GET /moved.git/info/refs?service=git-upload-pack "));
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let _ = protected_clone(&source_url);
    origin.join().unwrap();
}

fn rewrite_clone(url: &str, to: String) -> git2::Error {
    let root = tempfile::tempdir().unwrap();
    let mut options = git2::FetchOptions::new();
    options.follow_redirects(RemoteRedirect::None);
    let mut builder = RepoBuilder::new();
    builder
        .fetch_options(options)
        .remote_create(move |repo, name, requested| {
            repo.config()?
                .set_str(&format!("url.{to}.insteadOf"), requested)?;
            repo.remote(name, requested)
        });
    builder
        .clone(url, &root.path().join("clone"))
        .err()
        .expect("the fixture never delivers a pack")
}

#[test]
fn a_git_url_rule_cannot_change_the_origin_of_a_staged_clone() {
    let source = listen();
    let other = listen();
    let requested = format!("http://{}/fixture.git", source.local_addr().unwrap());
    let substitute = format!("http://{}/fixture.git", other.local_addr().unwrap());
    let (source_finished, source_observer) = observe_connections(source);
    let (other_finished, other_observer) = observe_connections(other);
    let error = rewrite_clone(&requested, substitute);
    source_finished.store(true, Ordering::Relaxed);
    other_finished.store(true, Ordering::Relaxed);
    assert!(!source_observer.join().unwrap());
    assert!(!other_observer.join().unwrap());
    assert!(
        error
            .message()
            .contains("Git URL rewriting changed the clone server origin")
    );
}

#[test]
fn a_git_url_rule_can_rewrite_the_path_on_the_same_origin() {
    let source = listen();
    let authority = source.local_addr().unwrap();
    let requested = format!("http://{authority}/fixture.git");
    let substitute = format!("http://{authority}/approved.git");
    let origin = thread::spawn(move || {
        let mut stream = accept(&source);
        let request = read_request(&mut stream);
        assert!(request.starts_with("GET /approved.git/info/refs?service=git-upload-pack "));
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let _ = rewrite_clone(&requested, substitute);
    origin.join().unwrap();
}

#[test]
fn a_staged_retry_rejects_credentials_bound_to_a_different_origin() {
    let source = listen();
    let requested = format!("http://{}/fixture.git", source.local_addr().unwrap());
    let (finished, observer) = observe_connections(source);
    let root = tempfile::tempdir().unwrap();
    let auth = InlineAuth::new("gitwave-fixture".into(), "dummy-token".into(), false)
        .for_remote_origin("https://another-origin.example.test".into());
    let error = clone_remote_in(
        &requested,
        &root.path().join("clone"),
        None,
        None,
        Some(&auth),
        Some(CredentialStorageSlot::new()),
        true,
    )
    .unwrap_err();
    finished.store(true, Ordering::Relaxed);
    assert!(!observer.join().unwrap());
    assert_eq!(error.code(), codes::git::CLONE_AUTH_FAILED);
    assert!(!root.path().join("clone").exists());
}

#[test]
fn staged_http_origin_rejects_ambiguous_authorities() {
    for url in [
        r"https://before.test\@after.test/repo.git",
        "https://before.test?@after.test/repo.git",
        "https://before.test#@after.test/repo.git",
        "https://a@b@host.test/repo.git",
        "https://%65xample.test/repo.git",
        "http:example.test/repo.git",
    ] {
        assert_eq!(
            staged_http_origin(url).unwrap_err().code(),
            codes::git::CLONE_HTTP_URL_INVALID,
            "{url}"
        );
    }
}

#[test]
fn staged_http_origin_accepts_canonical_hosts_and_ports() {
    for (url, origin) in [
        ("HTTP://LOCALHOST:80/repo.git", "http://localhost"),
        (
            "https://user@example.test:8443/repo.git",
            "https://example.test:8443",
        ),
        ("https://[::1]/repo.git", "https://[::1]"),
    ] {
        assert_eq!(staged_http_origin(url).unwrap().as_deref(), Some(origin));
    }
    assert_eq!(staged_http_origin("git@host.test:repo.git").unwrap(), None);
}
