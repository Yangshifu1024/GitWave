# Vendored Git bindings

`git2` is synced to [git2-0.22.0-rc.1](https://github.com/rust-lang/git2-rs/tree/b6cc67970864e713be300287a8a5478135fa406c) (`b6cc67970864e713be300287a8a5478135fa406c`), paired with `libgit2-sys` (`0.19.0-rc.1+2.0.0-rc.1`, from `b1b97ab3e41fb3bf2dbe62ca1182c331237e5f25`). The C sources use its pinned [libgit2 submodule commit](https://github.com/libgit2/libgit2/tree/f28579db11737eaa2ced18498e229967a12f1c3f) from `v2.0.0-rc.1`. The Rust bindings depend on the adjacent `libgit2-sys` directory so the app and NSH runner resolve the same C ABI.

The git2-rs source archive (`b6cc67970864e713be300287a8a5478135fa406c`) has SHA-256 `fccd588c7a4a023fb9f8957c0811692ff642ac826d391195c0ccab7100520440`. The libgit2 archive has SHA-256 `ba981fca24f28302460bed63f47e3e06ef30931e32f2e95c31bf4925e6b6cc83`. Keep upstream licenses with the sources and update the distributed notices in `crates/gitwave-ui/assets/LICENSES-DEPENDENCIES.txt` when updating dependencies.

## GitWave changes

- Staged Clone checks the effective URL after Git URL rewriting. Both HTTP transports check the destination before following a redirect, with same-origin path redirects allowed. The build rejects a system-library override because it would bypass the patched transport.
- GitWave passes proxy endpoints and the bypass list to each connection using AUTO proxy options. Repository and remote settings take precedence, and a change of proxy route discards the old connection and credentials.
- Remote deletion cleans tracking settings for dotted branch names without touching other branch settings. Stash creation uses the repository index's case ordering in both worktree diffs.
- Attribute macros parsed from `.gitattributes` copy their pattern and assignment strings into the repository `attrcache` pool so evicting or reloading `.gitattributes` never leaves dangling pointers in `attrcache->macros`.

When updating the snapshot, reapply the changes to `build.rs`, `lib.rs`, `libgit2/src/libgit2/{attr_file,attrcache,clone,remote,stash}.c`, `libgit2/src/libgit2/remote.h`, `libgit2/src/libgit2/transports/{http,httpclient,winhttp}.c`, and `libgit2/src/util/net.{c,h}`. Recheck Clone origin validation, proxy routing, remote deletion, stash operations, attribute macro reloads, and NSH desktop packaging.
