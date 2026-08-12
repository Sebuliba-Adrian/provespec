# Releasing ProveSpec

1. Update the workspace version and changelog.
2. Run `cargo fmt --all -- --check`, clippy, tests, evals, and package the
   core crate.
3. If publishing to crates.io, publish `provespec-core` first, wait for it
   to appear in the index, then publish `provespec-cli`.
4. Push a signed `vX.Y.Z` tag. The release workflow builds macOS, Linux,
   and Windows binaries, creates checksums, and publishes a GitHub Release.
5. Smoke-test `install.sh` and `install.ps1` against the published release.

The GitHub installer is independent of crates.io and is the recommended
installation channel. `cargo install --git ... provespec-cli` works before
either crate is published.
