//! Smart HTTP deletion with a fixed endpoint and one expected old OID.
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use git2::{Config, ErrorCode, Oid, Repository};
use percent_encoding::percent_decode_str;
use reqwest::{
    StatusCode, Url,
    blocking::{Client, RequestBuilder, Response},
    header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, WWW_AUTHENTICATE},
};

use super::{CancelFlag, cancelled_if_flagged, restrict_auth_origin};
use crate::git2_adapter::raw_git_error;
use gitwave_domain::{
    error::{AppError, Result},
    error_codes::git as codes,
};

use crate::credentials::{
    CredentialProvider, GitCredentialHelper, InlineAuth, InlineCredentialProvider,
};
use crate::proxy::{self, ProxySnapshot};

const SERVICE: &str = "git-receive-pack";
const ADVERTISEMENT: &str = "application/x-git-receive-pack-advertisement";
const REQUEST: &str = "application/x-git-receive-pack-request";
const REPORT: &str = "application/x-git-receive-pack-result";

pub(super) fn delete(
    repo: &Repository,
    remote: &str,
    push_url: &str,
    reference: &str,
    expected: Oid,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<()> {
    let mut endpoint = exact_endpoint(push_url)?;
    let origin = endpoint.origin().ascii_serialization();
    restrict_auth_origin(auth, Some(&origin), codes::PUSH_AUTH_FAILED)?;
    let embedded = endpoint.password().map(|password| {
        (
            percent_decode_str(endpoint.username())
                .decode_utf8_lossy()
                .into_owned(),
            percent_decode_str(password)
                .decode_utf8_lossy()
                .into_owned(),
        )
    });
    endpoint
        .set_password(None)
        .map_err(|_| failure("invalid HTTP push URL"))?;
    endpoint
        .set_username("")
        .map_err(|_| failure("invalid HTTP push URL"))?;
    let proxy = proxy::snapshot();
    let client = build_client(repo, remote, &endpoint, &proxy)?;
    // The configured query is absent from the service requests in Git's
    // transport. Discovery supplies its own service selector.
    endpoint.set_query(None);
    let helper = GitCredentialHelper::for_operation(push_url.to_owned(), proxy.clone())
        .with_cancel(cancel.clone());
    let mut pair = auth
        .map(|auth| (auth.username.clone(), auth.password.clone()))
        .or(embedded);
    let mut discovery = service_url(&endpoint, "info/refs");
    discovery.query_pairs_mut().append_pair("service", SERVICE);
    let fetch_advertisement = || {
        client
            .get(discovery.clone())
            .header(ACCEPT, ADVERTISEMENT)
            .header(CACHE_CONTROL, "no-cache")
    };

    check_cancel(cancel.as_deref())?;
    let mut challenged = false;
    let mut response = cancelled_if_flagged(
        cancel.as_deref(),
        send(fetch_advertisement(), pair.as_ref()),
    )?;
    if wants_basic(&response) {
        challenged = true;
        if pair.is_none() {
            drop(response);
            pair = Some(cancelled_if_flagged(
                cancel.as_deref(),
                helper
                    .user_pass()
                    .map_err(|error| authentication(remote, &origin, error.message())),
            )?);
            check_cancel(cancel.as_deref())?;
            response = cancelled_if_flagged(
                cancel.as_deref(),
                send(fetch_advertisement(), pair.as_ref()),
            )?;
        }
    }
    if response.status() == StatusCode::UNAUTHORIZED {
        helper.reject();
    }
    let mut response = verify_response(response, ADVERTISEMENT, remote, &origin)?;
    let old = expected.to_string();
    let advertisement = cancelled_if_flagged(
        cancel.as_deref(),
        read_advertisement(&mut response, remote, reference, &old),
    )?;
    drop(response);
    let posted = matches!(advertisement, Advertisement::Present { .. });
    if let Advertisement::Present { object_format } = advertisement {
        let zero = "0".repeat(old.len());
        let format = object_format
            .map(|name| format!(" object-format={name}"))
            .unwrap_or_default();
        let update = format!("{old} {zero} {reference}\0 report-status{format}\n");
        let request_body = format!("{:04x}{update}0000", update.len() + 4);
        // Once the POST starts the server may act even if a response is lost.
        check_cancel(cancel.as_deref())?;
        let response = send(
            client
                .post(service_url(&endpoint, SERVICE))
                .header(ACCEPT, REPORT)
                .header(CONTENT_TYPE, REQUEST)
                .body(request_body),
            pair.as_ref(),
        )?;
        if response.status() == StatusCode::UNAUTHORIZED {
            helper.reject();
        }
        let mut response = verify_response(response, REPORT, remote, &origin)?;
        read_report(&mut response, reference)?;
    }
    if challenged || posted {
        if let Some(auth) = auth {
            InlineCredentialProvider::for_operation(push_url.to_owned(), auth, proxy).approve();
        } else {
            helper.approve();
        }
    }
    Ok(())
}

fn check_cancel(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(AppError::network(
            codes::SYNC_CANCELLED,
            "sync cancelled by user",
        ));
    }
    Ok(())
}

pub(super) fn exact_endpoint(push_url: &str) -> Result<Url> {
    let mut url = Url::parse(push_url).map_err(|_| failure("invalid HTTP push URL"))?;
    let site = push_url
        .split_once("://")
        .and_then(|(_, tail)| tail.split(['?', '#']).next())
        .ok_or_else(|| failure("invalid HTTP push URL"))?;
    let raw_path = site.find('/').map_or("/", |start| &site[start..]);
    // URL parsing can otherwise collapse dot segments or fold backslashes,
    // changing the path that was captured from Git configuration.
    if site.contains('\\') || raw_path != url.path() || push_url.chars().any(char::is_control) {
        return Err(failure(
            "the configured Git HTTP path cannot be used as written",
        ));
    }
    url.set_fragment(None);
    Ok(url)
}

fn build_client(
    repo: &Repository,
    remote: &str,
    endpoint: &Url,
    proxy: &ProxySnapshot,
) -> Result<Client> {
    let config = repo.config().map_err(raw_git_error)?;
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(60));
    if let Some(proxy) = configured_proxy(&config, remote, endpoint)? {
        if proxy.is_empty() {
            builder = builder.no_proxy();
        } else {
            let proxy =
                reqwest::Proxy::all(&proxy).map_err(|_| failure("invalid Git HTTP proxy"))?;
            builder = builder.proxy(proxy);
        }
    } else {
        builder = proxy.configure_blocking_http(builder);
    }
    builder.build().map_err(request_failure)
}

fn configured_proxy(config: &Config, remote: &str, endpoint: &Url) -> Result<Option<String>> {
    let get = |key: &str| match config.get_string(key) {
        Ok(proxy) => Ok(Some(proxy)),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(_) => Err(failure("could not read Git HTTP proxy configuration")),
    };
    if let Some(proxy) = get(&format!("remote.{remote}.proxy"))? {
        return Ok(Some(proxy));
    }
    let origin = endpoint.origin().ascii_serialization();
    let mut path = endpoint.path();
    loop {
        if let Some(query) = endpoint.query()
            && let Some(proxy) = get(&format!("http.{origin}{path}?{query}.proxy"))?
        {
            return Ok(Some(proxy));
        }
        if let Some(proxy) = get(&format!("http.{origin}{path}.proxy"))? {
            return Ok(Some(proxy));
        }
        if let Some(trimmed) = path.strip_suffix('/') {
            path = trimmed;
        } else if let Some(separator) = path.rfind('/') {
            path = &path[..=separator];
        } else {
            break;
        }
    }
    get("http.proxy")
}

fn service_url(endpoint: &Url, service: &str) -> Url {
    let mut url = endpoint.clone();
    url.set_path(&format!(
        "{}/{service}",
        endpoint.path().trim_end_matches('/')
    ));
    url
}

fn send(request: RequestBuilder, pair: Option<&(String, String)>) -> Result<Response> {
    let request = match pair {
        Some((username, password)) => request.basic_auth(username, Some(password)),
        None => request,
    };
    request.send().map_err(request_failure)
}

fn wants_basic(response: &Response) -> bool {
    response.status() == StatusCode::UNAUTHORIZED
        && response
            .headers()
            .get_all(WWW_AUTHENTICATE)
            .iter()
            .any(|challenge| {
                challenge.to_str().is_ok_and(|text| {
                    text.split_ascii_whitespace()
                        .next()
                        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("basic"))
                })
            })
}

fn verify_response(response: Response, mime: &str, remote: &str, origin: &str) -> Result<Response> {
    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(authentication(
            remote,
            origin,
            "the server declined the HTTP credentials",
        ));
    }
    if status != StatusCode::OK {
        return Err(failure(format!("the Git HTTP server returned {status}")));
    }
    let expected_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|value| value.trim() == mime)
        });
    if !expected_type {
        return Err(failure("the server did not return Git smart HTTP data"));
    }
    Ok(response)
}

enum Advertisement {
    Present { object_format: Option<&'static str> },
    Absent,
}

fn read_advertisement(
    reader: &mut impl Read,
    remote: &str,
    reference: &str,
    expected: &str,
) -> Result<Advertisement> {
    if read_packet(reader)?.as_deref() != Some(b"# service=git-receive-pack\n")
        || read_packet(reader)?.is_some()
    {
        return Err(failure("invalid Git receive-pack advertisement"));
    }
    let Some(line) = read_packet(reader)? else {
        return Err(changed(remote));
    };
    let Some(position) = line.iter().position(|byte| *byte == 0) else {
        return Err(failure(
            "the server did not advertise Git push capabilities",
        ));
    };
    let (first, caps) = line.split_at(position);
    let mut capabilities = caps[1..].split(u8::is_ascii_whitespace);
    if !capabilities.clone().any(|value| value == b"report-status") {
        return Err(failure("the server cannot confirm a Git branch deletion"));
    }
    let symref = format!("symref={reference}:");
    if capabilities
        .clone()
        .any(|value| value.starts_with(symref.as_bytes()))
    {
        return Err(changed(remote));
    }
    let object_format = match capabilities.find_map(|value| value.strip_prefix(b"object-format=")) {
        Some(b"sha1") if expected.len() == 40 => Some("sha1"),
        Some(b"sha256") if expected.len() == 64 => Some("sha256"),
        Some(_) => {
            return Err(failure(
                "the remote Git object format differs from the repository",
            ));
        }
        None => None,
    };
    let mut advertised = false;
    let mut next = Some(first.to_vec());
    while let Some(line) = next {
        let line = line.strip_suffix(b"\n").unwrap_or(&line);
        let Some(separator) = line.iter().position(|byte| *byte == b' ') else {
            return Err(failure("invalid Git receive-pack reference"));
        };
        let (oid, name) = line.split_at(separator);
        if name[1..] == *reference.as_bytes() {
            if advertised || oid != expected.as_bytes() {
                return Err(changed(remote));
            }
            advertised = true;
        }
        next = read_packet(reader)?;
    }
    if reader.read(&mut [0]).map_err(read_failure)? != 0 {
        return Err(failure("the server sent an unexpected Git advertisement"));
    }
    if !advertised {
        return Ok(Advertisement::Absent);
    }
    Ok(Advertisement::Present { object_format })
}

fn read_report(reader: &mut impl Read, reference: &str) -> Result<()> {
    if read_packet(reader)?.as_deref() != Some(b"unpack ok\n") {
        return Err(failure(
            "the server did not confirm unpacking the Git request",
        ));
    }
    let Some(update) = read_packet(reader)? else {
        return Err(failure(
            "the server did not acknowledge the branch deletion",
        ));
    };
    if update != format!("ok {reference}\n").as_bytes() {
        let rejected = format!("ng {reference} ");
        let detail = update
            .strip_prefix(rejected.as_bytes())
            .and_then(|detail| std::str::from_utf8(detail).ok())
            .map(str::trim_end)
            .unwrap_or("the server did not acknowledge the branch deletion");
        return Err(failure(detail));
    }
    if read_packet(reader)?.is_some() || reader.read(&mut [0]).map_err(read_failure)? != 0 {
        return Err(failure("the server sent an unexpected Git deletion report"));
    }
    Ok(())
}

fn read_packet(reader: &mut impl Read) -> Result<Option<Vec<u8>>> {
    let mut prefix = [0; 4];
    reader.read_exact(&mut prefix).map_err(read_failure)?;
    if !prefix.iter().all(u8::is_ascii_hexdigit) {
        return Err(failure("invalid Git packet length"));
    }
    let length = std::str::from_utf8(&prefix)
        .ok()
        .and_then(|prefix| usize::from_str_radix(prefix, 16).ok())
        .ok_or_else(|| failure("invalid Git packet length"))?;
    match length {
        0 => Ok(None),
        4..=65_520 => {
            let mut data = vec![0; length - 4];
            reader.read_exact(&mut data).map_err(read_failure)?;
            Ok(Some(data))
        }
        _ => Err(failure("invalid Git packet length")),
    }
}

fn read_failure(error: io::Error) -> AppError {
    failure(format!("reading Git HTTP response: {error}"))
}

fn request_failure(error: reqwest::Error) -> AppError {
    failure(error.without_url().to_string())
}

fn failure(detail: impl Into<String>) -> AppError {
    let detail = detail.into();
    AppError::network_with(
        codes::DELETE_REMOTE_BRANCH_FAILED,
        detail.clone(),
        &[("error", detail)],
    )
}

fn changed(remote: &str) -> AppError {
    AppError::version_conflict_with(
        codes::DELETE_REMOTE_CHANGED,
        format!("the advertised branch on {remote} changed"),
        &[("remote", remote.to_owned())],
    )
}

fn authentication(remote: &str, origin: &str, detail: &str) -> AppError {
    AppError::credential_with(
        codes::PUSH_AUTH_FAILED,
        detail,
        &[
            ("error", detail.to_owned()),
            ("remote", remote.to_owned()),
            ("credential_origin", origin.to_owned()),
        ],
    )
}
