//! App proxy settings and immutable snapshots for network operations.
use std::sync::{Arc, LazyLock, RwLock};

use crate::domain::app_settings::{ProxyMode, ProxySettings};

pub const ENV_HTTP_PROXY: &str = "HTTP_PROXY";
pub const ENV_HTTPS_PROXY: &str = "HTTPS_PROXY";
pub const ENV_NO_PROXY: &str = "NO_PROXY";

const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// System proxy as reported by the OS (Windows Internet Settings / macOS
/// system network proxies). URLs carry an explicit scheme so both reqwest
/// and libgit2 pick the right transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemProxy {
    /// Proxy for plain-HTTP targets.
    pub http: Option<String>,
    /// Proxy for HTTPS targets (normally the same HTTP proxy, used via CONNECT).
    pub https: Option<String>,
    /// Hosts that bypass the proxy, normalized for `NO_PROXY` semantics.
    pub bypass: Vec<String>,
}

/// Proxy endpoints and the bypass list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProxy {
    pub http: Option<String>,
    pub https: Option<String>,
    pub no_proxy: String,
}

static ACTIVE: LazyLock<RwLock<ProxySnapshot>> = LazyLock::new(RwLock::default);

/// The app-provided overrides for one operation. Empty snapshots leave proxy
/// discovery to the transport. The launch environment is read-only.
#[derive(Clone, Default)]
pub struct ProxySnapshot(Arc<Option<ResolvedProxy>>);

pub fn snapshot() -> ProxySnapshot {
    ACTIVE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

pub fn apply_settings(settings: &ProxySettings) {
    let resolved = resolve(settings).and_then(|resolved| {
        let fills_missing = |name: &str| launch_env(name).is_none();
        let inherited_bypass = launch_env(ENV_NO_PROXY);
        select_overrides(
            settings.mode,
            resolved,
            fills_missing,
            inherited_bypass.as_deref(),
        )
    });
    *ACTIVE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = ProxySnapshot(Arc::new(resolved));
}

fn launch_env(name: &str) -> Option<String> {
    [name.to_ascii_lowercase(), name.to_owned()]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
}

fn select_overrides(
    mode: ProxyMode,
    mut resolved: ResolvedProxy,
    fills_missing: impl Fn(&str) -> bool,
    inherited_bypass: Option<&str>,
) -> Option<ResolvedProxy> {
    if mode == ProxyMode::System {
        if !fills_missing(ENV_HTTP_PROXY) {
            resolved.http = None;
        }
        if !fills_missing(ENV_HTTPS_PROXY) {
            resolved.https = None;
        }
    }
    if resolved.http.is_none() && resolved.https.is_none() {
        return None;
    }
    if let Some(inherited_bypass) = inherited_bypass {
        let bypass = resolved
            .no_proxy
            .split(',')
            .chain(inherited_bypass.split(','))
            .map(str::trim)
            .filter(|entry| !entry.is_empty() && !entry.chars().any(char::is_control))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        resolved.no_proxy = build_no_proxy(&bypass);
    }
    Some(resolved)
}

impl ProxySnapshot {
    pub(crate) fn same_configuration(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Use reqwest's normal discovery when the app has no overrides.
    pub fn configure_http(&self, builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
        let Some(proxy) = self.0.as_ref() else {
            return builder;
        };
        proxy
            .http_proxies()
            .into_iter()
            .fold(builder.no_proxy(), |builder, proxy| builder.proxy(proxy))
    }

    pub(crate) fn configure_blocking_http(
        &self,
        builder: reqwest::blocking::ClientBuilder,
    ) -> reqwest::blocking::ClientBuilder {
        let Some(proxy) = self.0.as_ref() else {
            return builder;
        };
        proxy
            .http_proxies()
            .into_iter()
            .fold(builder.no_proxy(), |builder, proxy| builder.proxy(proxy))
    }

    /// Pass the overrides only to the launched process and its descendants.
    pub(crate) fn configure_command(&self, command: &mut std::process::Command) {
        let Some(proxy) = self.0.as_ref() else { return };
        for (name, value) in [
            (ENV_HTTP_PROXY, proxy.http.as_deref()),
            (ENV_HTTPS_PROXY, proxy.https.as_deref()),
            (ENV_NO_PROXY, Some(proxy.no_proxy.as_str())),
        ] {
            if let Some(value) = value {
                command.env(name, value);
                #[cfg(not(windows))]
                command.env(name.to_ascii_lowercase(), value);
            }
        }
    }

    /// The bundled libgit2 accepts a per-connection fallback in AUTO mode.
    /// Its lookup still evaluates Git's config and the effective target URL.
    pub(crate) fn libgit2_fallback(&self) -> Option<String> {
        let proxy = self.0.as_ref().as_ref()?;
        Some(format!(
            "gitwave-proxy\n{}\n{}\n{}",
            proxy.http.as_deref().unwrap_or_default(),
            proxy.https.as_deref().unwrap_or_default(),
            proxy.no_proxy,
        ))
    }
}

impl ResolvedProxy {
    fn http_proxies(&self) -> impl IntoIterator<Item = reqwest::Proxy> + use<> {
        // An explicit proxy disables reqwest's automatic discovery for the
        // entire client. Carry launch proxies over for the other scheme.
        let inherit = |name: &str| {
            // Match reqwest's environment precedence and CGI proxy handling.
            if std::env::var_os("REQUEST_METHOD").is_some() {
                return None;
            }
            std::env::var(name)
                .or_else(|_| std::env::var(name.to_ascii_lowercase()))
                .ok()
        };
        let fallback = inherit("ALL_PROXY");
        let configured =
            |value: Option<&str>, name, make: fn(&str) -> reqwest::Result<reqwest::Proxy>| {
                let inherited = inherit(name);
                let proxy = [value, inherited.as_deref(), fallback.as_deref()]
                    .into_iter()
                    .flatten()
                    .find_map(|value| make(value).ok());
                proxy.map(|proxy| proxy.no_proxy(reqwest::NoProxy::from_string(&self.no_proxy)))
            };
        [
            configured(self.http.as_deref(), ENV_HTTP_PROXY, |url| {
                reqwest::Proxy::http(url)
            }),
            configured(self.https.as_deref(), ENV_HTTPS_PROXY, |url| {
                reqwest::Proxy::https(url)
            }),
        ]
        .into_iter()
        .flatten()
    }
}

/// Detect the OS-level proxy. `None` when no usable proxy is configured —
/// in particular Linux, where env vars *are* the system convention and
/// already apply without bridging.
#[cfg(windows)]
pub fn detect_system_proxy() -> Option<SystemProxy> {
    let settings = windows_registry::CURRENT_USER
        .open("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .ok()?;
    // ProxyEnable == 0 means the "system proxy" switch is off, even when
    // stale ProxyServer entries remain.
    if settings.get_u32("ProxyEnable").unwrap_or(0) == 0 {
        return None;
    }
    let server = settings.get_string("ProxyServer").ok()?;
    let (http, https) = parse_proxy_server(&server);
    let bypass = settings
        .get_string("ProxyOverride")
        .map(|raw| parse_bypass_entries(&raw))
        .unwrap_or_default();
    Some(SystemProxy {
        http,
        https,
        bypass,
    })
}

#[cfg(target_os = "macos")]
pub fn detect_system_proxy() -> Option<SystemProxy> {
    use system_configuration::core_foundation::base::CFType;
    use system_configuration::core_foundation::dictionary::CFDictionary;
    use system_configuration::core_foundation::number::CFNumber;
    use system_configuration::core_foundation::string::{CFString, CFStringRef};
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;
    use system_configuration::sys::schema_definitions::{
        kSCPropNetProxiesHTTPEnable, kSCPropNetProxiesHTTPPort, kSCPropNetProxiesHTTPProxy,
        kSCPropNetProxiesHTTPSEnable, kSCPropNetProxiesHTTPSPort, kSCPropNetProxiesHTTPSProxy,
    };

    fn entry(
        proxies: &CFDictionary<CFString, CFType>,
        enabled_key: CFStringRef,
        host_key: CFStringRef,
        port_key: CFStringRef,
    ) -> Option<String> {
        let enabled = proxies
            .find(enabled_key)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|v| v.to_i32())
            .unwrap_or(0)
            == 1;
        if !enabled {
            return None;
        }
        let host = proxies
            .find(host_key)
            .and_then(|v| v.downcast::<CFString>())
            .map(|v| v.to_string())?;
        let port = proxies
            .find(port_key)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|v| v.to_i32());
        Some(match port {
            Some(port) => format!("http://{host}:{port}"),
            None => format!("http://{host}"),
        })
    }

    let store = SCDynamicStoreBuilder::new("GitWave-proxy").build()?;
    let proxies = store.get_proxies()?;
    Some(SystemProxy {
        http: entry(
            &proxies,
            unsafe { kSCPropNetProxiesHTTPEnable },
            unsafe { kSCPropNetProxiesHTTPProxy },
            unsafe { kSCPropNetProxiesHTTPPort },
        ),
        https: entry(
            &proxies,
            unsafe { kSCPropNetProxiesHTTPSEnable },
            unsafe { kSCPropNetProxiesHTTPSProxy },
            unsafe { kSCPropNetProxiesHTTPSPort },
        ),
        // macOS "exceptions list" is skipped: CFArray downcasting for a
        // best-effort nicety is not worth the unsafe surface; loopback is
        // always injected anyway.
        bypass: Vec::new(),
    })
    .filter(|p| p.http.is_some() || p.https.is_some())
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn detect_system_proxy() -> Option<SystemProxy> {
    None
}

/// Normalize a manual proxy URL: default the scheme to `http://`, require a
/// host, allow http/https proxies only (SOCKS is not supported by libgit2,
/// so a manual SOCKS URL would silently break git operations).
pub fn normalize_manual_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let url = reqwest::Url::parse(&with_scheme).ok()?;
    if url.host_str()?.is_empty() {
        return None;
    }
    if !url.username().is_empty() {
        // Proxy credentials are required at runtime, so they
        // are persisted as-is — but the local database is only as private
        // as its file permissions, hence this notice (no secret is logged).
        // Once per process: `normalize_manual_url` also runs on every proxy
        // resolve / client rebuild, which would otherwise spam the log.
        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            tracing::warn!(
                "manual proxy URL contains credentials stored in plaintext in the local database"
            );
        }
    }
    match url.scheme() {
        "http" | "https" => {}
        _ => return None,
    }
    let normalized = url.to_string();
    Some(normalized.trim_end_matches('/').to_string())
}

/// Resolve the app proxy settings. `None` = no proxy from
/// the app (mode Off, or nothing detectable/configured).
pub fn resolve(settings: &ProxySettings) -> Option<ResolvedProxy> {
    match settings.mode {
        ProxyMode::Off => None,
        ProxyMode::Manual => {
            let url = normalize_manual_url(settings.manual_url.as_deref()?)?;
            Some(ResolvedProxy {
                http: Some(url.clone()),
                https: Some(url),
                no_proxy: build_no_proxy(&[]),
            })
        }
        ProxyMode::System => {
            let sys = detect_system_proxy()?;
            Some(ResolvedProxy {
                http: sys.http.filter(|url| !url.chars().any(char::is_control)),
                https: sys.https.filter(|url| !url.chars().any(char::is_control)),
                no_proxy: build_no_proxy(&sys.bypass),
            })
        }
    }
}

/// Windows `ProxyServer` → (http, https) proxy URLs.
///
/// Two registry formats: bare `host:port` (applies to every protocol) and
/// per-scheme `http=a:80;https=b:443;socks=c:1080`. SOCKS-only entries
/// resolve to no proxy here — libgit2 has no SOCKS transport, and routing
/// only the AI traffic through it would surprise more than it helps.
#[cfg(any(windows, test))]
fn parse_proxy_server(raw: &str) -> (Option<String>, Option<String>) {
    let raw = raw.trim();
    if raw.is_empty() {
        return (None, None);
    }
    if !raw.contains('=') {
        let url = with_proxy_scheme(raw, "http");
        return (url.clone(), url);
    }
    let mut http = None;
    let mut https = None;
    for part in raw.split(';') {
        let Some((scheme, value)) = part.split_once('=') else {
            continue;
        };
        let (scheme, value) = (scheme.trim().to_ascii_lowercase(), value.trim());
        if value.is_empty() {
            continue;
        }
        match scheme.as_str() {
            "http" => http = with_proxy_scheme(value, "http"),
            "https" | "secure" => https = with_proxy_scheme(value, "http"),
            // socks entries (and anything unknown) fall through unused.
            _ => {}
        }
    }
    (http, https)
}

/// A bare `host:port` registry entry means an HTTP proxy reached over plain
/// HTTP (HTTPS targets go through it via CONNECT) — only keep an explicit
/// scheme when it is a usable one (http/https; SOCKS would fail reqwest's
/// client build since the `socks` feature is off, so drop it).
#[cfg(any(windows, test))]
fn with_proxy_scheme(entry: &str, default_scheme: &str) -> Option<String> {
    if let Some((scheme, _)) = entry.split_once("://") {
        match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" => Some(entry.to_string()),
            _ => None,
        }
    } else {
        Some(format!("{default_scheme}://{entry}"))
    }
}

/// Windows `ProxyOverride` / generic bypass list → `NO_PROXY` entries.
///
/// `<local>` has no `NO_PROXY` equivalent and IP wildcards (`127.*`) match
/// nothing in either hyper-util or libgit2, so they are dropped — loopback
/// is always injected by [`build_no_proxy`] anyway.
#[cfg(any(windows, test))]
fn parse_bypass_entries(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw.split([';', ',']) {
        let entry = entry.trim();
        if entry.is_empty() || entry.eq_ignore_ascii_case("<local>") {
            continue;
        }
        let entry = entry
            .strip_prefix("*.")
            .or_else(|| entry.strip_prefix('.'))
            .unwrap_or(entry);
        if !out.iter().any(|e: &String| e.eq_ignore_ascii_case(entry)) {
            out.push(entry.to_string());
        }
    }
    out
}

/// `NO_PROXY` value: the bypass list plus loopback hosts (deduped,
/// case-insensitive) so local services are never proxied.
fn build_no_proxy(bypass: &[String]) -> String {
    let mut out: Vec<String> = LOOPBACK_HOSTS.iter().map(|h| (*h).to_string()).collect();
    for entry in bypass {
        if !entry.chars().any(char::is_control)
            && !out.iter().any(|e| e.eq_ignore_ascii_case(entry))
        {
            out.push(entry.clone());
        }
    }
    out.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_proxy_server_bare_host_applies_to_all_schemes() {
        let (http, https) = parse_proxy_server("127.0.0.1:7890");
        assert_eq!(http.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(https.as_deref(), Some("http://127.0.0.1:7890"));
    }

    #[test]
    fn parse_proxy_server_per_scheme_form() {
        let (http, https) = parse_proxy_server("http=10.0.0.1:8080;https=10.0.0.2:8443");
        assert_eq!(http.as_deref(), Some("http://10.0.0.1:8080"));
        assert_eq!(https.as_deref(), Some("http://10.0.0.2:8443"));
    }

    #[test]
    fn parse_proxy_server_socks_only_is_not_usable() {
        let (http, https) = parse_proxy_server("socks=127.0.0.1:1080");
        assert_eq!(http, None);
        assert_eq!(https, None);
        // Bare-form entries carrying a socks scheme directly.
        let (http, https) = parse_proxy_server("socks5://127.0.0.1:1080");
        assert_eq!(http, None);
        assert_eq!(https, None);
    }

    #[test]
    fn parse_proxy_server_blank_and_garbage() {
        assert_eq!(parse_proxy_server(""), (None, None));
        assert_eq!(parse_proxy_server("   "), (None, None));
        let (http, https) = parse_proxy_server("http=");
        assert_eq!(http, None);
        assert_eq!(https, None);
    }

    #[test]
    fn parse_proxy_server_explicit_scheme_is_kept() {
        let (http, _) = parse_proxy_server("https://secure.proxy:8443");
        assert_eq!(http.as_deref(), Some("https://secure.proxy:8443"));
    }

    #[test]
    fn bypass_entries_drop_local_marker_and_wildcard_prefix() {
        let entries = parse_bypass_entries("localhost;<local>;*.corp.example.com;foo.com;foo.COM");
        assert_eq!(entries, vec!["localhost", "corp.example.com", "foo.com"]);
    }

    #[test]
    fn no_proxy_always_contains_loopback_once() {
        let value = build_no_proxy(&parse_bypass_entries(
            "localhost;127.0.0.1;*.corp.example.com",
        ));
        let parts: Vec<&str> = value.split(',').collect();
        assert_eq!(
            parts,
            vec!["localhost", "127.0.0.1", "::1", "corp.example.com"]
        );
        assert_eq!(build_no_proxy(&[]), "localhost,127.0.0.1,::1");
    }

    #[test]
    fn manual_url_defaults_scheme_and_requires_host() {
        assert_eq!(
            normalize_manual_url("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            normalize_manual_url(" http://proxy.lan:8080/ ").as_deref(),
            Some("http://proxy.lan:8080")
        );
        assert_eq!(normalize_manual_url(""), None);
        assert_eq!(normalize_manual_url("   "), None);
        assert_eq!(normalize_manual_url("http://"), None);
        assert_eq!(normalize_manual_url("ftp://proxy:21"), None);
    }

    #[test]
    fn resolve_by_mode() {
        // Off always wins, even with a manual URL configured.
        let off = ProxySettings {
            mode: ProxyMode::Off,
            manual_url: Some("http://127.0.0.1:7890".to_string()),
        };
        assert_eq!(resolve(&off), None);

        // Manual mode uses the URL for both schemes.
        let manual = ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: Some("127.0.0.1:7890".to_string()),
        };
        let resolved = resolve(&manual).expect("manual resolves");
        assert_eq!(resolved.http.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(resolved.https, resolved.http);
        assert_eq!(resolved.no_proxy, "localhost,127.0.0.1,::1");

        // System mode follows whatever the OS reports on this machine
        // (environment-dependent by design): None together with the
        // detector, and loopback-exempt no_proxy when detected.
        let resolved = resolve(&ProxySettings::default());
        match detect_system_proxy() {
            None => assert_eq!(resolved, None),
            Some(sys) => {
                let resolved = resolved.expect("detector found a proxy but resolve missed it");
                assert_eq!(resolved.http, sys.http);
                assert_eq!(resolved.https, sys.https);
                assert!(resolved.no_proxy.starts_with("localhost,127.0.0.1,::1"));
            }
        }
    }

    #[test]
    fn system_proxy_only_fills_missing_launch_values() {
        let system = ResolvedProxy {
            http: Some("http://system:80".into()),
            https: Some("http://system:443".into()),
            no_proxy: "localhost,127.0.0.1,::1".into(),
        };
        let fills_missing = |name: &str| name == ENV_HTTP_PROXY;
        let proxy = select_overrides(
            ProxyMode::System,
            system.clone(),
            fills_missing,
            Some(".example.test"),
        )
        .unwrap();
        assert_eq!(proxy.http.as_deref(), Some("http://system:80"));
        assert!(proxy.https.is_none());
        assert_eq!(proxy.no_proxy, "localhost,127.0.0.1,::1,.example.test");
        let manual = select_overrides(ProxyMode::Manual, system, fills_missing, None).unwrap();
        assert_eq!(manual.https.as_deref(), Some("http://system:443"));
    }

    #[test]
    fn captured_proxy_configures_only_its_child() {
        let snapshot = ProxySnapshot(Arc::new(resolve(&ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: Some("localhost:17891".into()),
        })));
        let original = std::env::var_os(ENV_HTTP_PROXY);
        let mut cmd = std::process::Command::new("git");
        snapshot.configure_command(&mut cmd);
        assert!(cmd.get_envs().any(|(name, value)| {
            name == ENV_HTTP_PROXY && value == Some(std::ffi::OsStr::new("http://localhost:17891"))
        }));
        assert_eq!(std::env::var_os(ENV_HTTP_PROXY), original);
    }

    #[tokio::test]
    async fn http_client_applies_the_snapshot_and_bypasses_loopback() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::TcpListener;

        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let settings = ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: Some(format!("http://{}", proxy.local_addr().unwrap())),
        };
        let snapshot = ProxySnapshot(Arc::new(resolve(&settings)));
        let client = snapshot
            .configure_http(reqwest::Client::builder().timeout(std::time::Duration::from_secs(3)))
            .build()
            .unwrap();
        let local_url = format!("http://{}/fixture", direct.local_addr().unwrap());
        for (listener, url, expected) in [
            (
                proxy,
                "http://gitwave-proxy.invalid/fixture".to_owned(),
                "GET http://gitwave-proxy.invalid/fixture HTTP/1.1\r\n",
            ),
            (direct, local_url, "GET /fixture HTTP/1.1\r\n"),
        ] {
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                stream
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                line
            });
            assert!(client.get(url).send().await.unwrap().status().is_success());
            assert_eq!(server.await.unwrap(), expected);
        }
    }
}
