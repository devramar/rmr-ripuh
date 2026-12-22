# Local GitHub release builder (R1)

Requires Python 3.11+, Git, Docker with Linux amd64/arm64 execution (Docker Desktop on macOS or configured binfmt/QEMU on Linux), and for non-Linux targets rustup. Windows builds require LLVM/LLD and cargo-xwin; macOS builds require Xcode command-line tools and an Apple SDK. `--setup` installs Rust 1.96.0, selected Rust targets and cargo-xwin if absent; it does not install Docker, LLVM or Xcode. On macOS, put Homebrew LLVM's bin directory on PATH if needed. Review Microsoft's SDK terms before using cargo-xwin.

```sh
./scripts/build_github_release --setup
./scripts/build_github_release --check
./scripts/build_github_release --target linux-x64
./scripts/build_github_release --product ripuhdev
./scripts/build_github_release --all # macOS, all applicable targets
```

Default: Linux x64/arm64 and Windows x64 on Linux; additionally macOS x64/arm64 on macOS. Only ripuhdev is packaged for macOS. Windows ripuhdev is a portable executable ZIP, not an installer. Windows and macOS support is experimental; Linux ARM64 also needs native acceptance. Explicit unavailable targets fail. `--target` is repeatable. `--version` asserts the committed Cargo.toml version rather than relabeling binaries. Use a clean worktree and a committed Cargo.lock (generate and review it if absent). Version references in README, CHANGELOG and MILESTONE_STATUS must agree with the existing release gate.

The Linux image uses Ubuntu 22.04 (glibc 2.35) and a fixed Rust version. Ubuntu base image tags, apt packages, rustup installer and cargo-xwin are not digest/version locked; this is not a bit-for-bit reproducible build. Docker caches and target-specific build caches live under target/github-release. The script runs locked Clippy and tests inside a Linux container before packaging; formatting remains deferred as in the current Zup workflow. Native platform acceptance and the existing full release gate are still required before promoting to production. No automatic signing or notarization.

Output: `dist/github/v<VERSION>/` with versioned archives, per-archive checksums, SHA256SUMS (archives and metadata), release.json and release notes. A failed build does not publish a completed directory; existing completed directories are refused. Linux server packages reuse package_release.py, as do Windows server and Unix workstation packages. Existing dist/ripuh and dist/ripuhdev trees are not modified.

`--publish` additionally requires authenticated GitHub CLI, a GitHub origin and an already-pushed tag `v<VERSION>` pointing to the exact source commit. It creates a draft prerelease, never a public release or a tag. If upload fails, assets remain; inspect the draft and use `gh release upload` or `gh release create` manually after checking the tag and checksums. Do not delete an existing draft automatically. Review native acceptance before publishing.
