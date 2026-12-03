# libgit2 source

The `libgit2-sys` directory contains the crates.io source package `libgit2-sys 0.18.8+1.9.7`
from git2-rs revision `6c93812dbc1c34aef6e6464a645545b4a4299807`. The upstream archive SHA-256 is
`7f7c568b25d7489bc3fb2988ed69ab111d2944d2f5fec3d5c987fe545ea97b50`.
The upstream license files are included in the directory.

GPUI Clone explicitly selects `RemoteRedirect::None`. GitWave's patch checks the
effective HTTP URL after `insteadOf` resolution in `src/libgit2/clone.c` and
checks redirect destinations in both HTTP transports before replay. The shared
URL comparison uses scheme, host and effective port. Same-origin path
redirects remain available. The native Cargo workspace uses this patched source. Callers using the default redirect policy keep its behavior.
Core requires the patched dependency at compile time. The build script rejects
`LIBGIT2_NO_VENDOR` for vendored application builds.

GitWave attaches the current proxy overrides to each libgit2 connection. In
`GIT_PROXY_AUTO` mode, an options URL starting with `gitwave-proxy\n` carries
three lines for HTTP, HTTPS, and the bypass list. Both HTTP transports resolve
Git's repository and remote config first, then use this fallback for the
effective URL. Empty endpoint lines inherit their launch environment values.
The HTTP client uses the selected proxy stream for plain HTTP and CONNECT
for HTTPS. A route change discards the old proxy connection and credentials.
The pinned git2-rs crate retains its owned URL when `ProxyOptions::auto()`
selects AUTO. The `proxy_snapshots_preserve_git_configuration_and_bypass`
Core test checks that contract.

When updating libgit2-sys, verify the new archive against the registry checksum,
reapply the changes in `libgit2/src/libgit2/clone.c`,
`libgit2/src/libgit2/remote.{c,h}`,
`libgit2/src/libgit2/transports/{http,httpclient,winhttp}.c` and
`libgit2/src/util/net.{c,h}`, `build.rs` and `lib.rs`. Run the `clone_origin` Core tests
and the proxy snapshot test on each platform.
