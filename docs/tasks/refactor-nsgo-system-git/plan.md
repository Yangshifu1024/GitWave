# Go + NSGo workbench with system Git

Use the Rust v1.1.0 workbench as the interaction reference. Reuse the existing Go implementation where it matches the current behavior. Resolve Git and optional Git LFS on the host. Target Linux x64, Windows x64 and macOS arm64. Build native installers with NSGo.

1. Port the workbench and Git operations to the Go module and use the host installation.
2. Compare the current workflows for History, Changes, conflicts, repository tools, AI and preferences.
3. Run Go checks and native Linux smoke tests. Build three desktop installer candidates through NSGo.

The NSGo build starts a fresh application data profile. Existing release artifacts remain available under their existing tags.
