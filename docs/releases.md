# Release guide

Cargo's package metadata defines the version, executable name and repository
used by the updater. Keep the Git tag identical to the version with a leading
`v`. The first Vimacs tag is `v0.2.0`.

| Change | Example |
| --- | --- |
| Bug fix compatible with the current release | `v0.1.1` |
| New features, or a breaking change before 1.0 | `v0.2.0` |
| Release candidate for testing | `v0.2.0-rc.1` |
| First stable public interface | `v1.0.0` |
| Breaking change after 1.0 | `v2.0.0` |

Document any migration steps for settings, commands or the Lua API in the
pull request. GitHub generates release notes from merged pull requests.

## Prepare and test

1. Start a branch such as `release/0.2.0` from the current `main`.
2. Edit the package version in `Cargo.toml`. Run `./dev check` to refresh
   `Cargo.lock`, review the diff and commit both files. Run `make check`.
3. Push the branch. The **Release** workflow builds the four native targets,
   checks the version and tests an upgrade on a temporary copy. Branch builds
   are downloadable as workflow artifacts for seven days. The **Run workflow**
   button also runs this preview without publishing.
4. Review the build results, merge the pull request and use the exact tested
   version on `main` for the tag. Never move or reuse a published tag.

## Publish

Only a **tag push** publishes. For the initial release, from a clean checkout
of the intended commit on `main`, run

```sh
git tag -a v0.2.0 -m "Release v0.2.0"
git push origin refs/tags/v0.2.0
```

The workflow rejects a version mismatch. It waits for all four builds before
creating the release. A tag ending in `-rc.N` creates a prerelease and stays
out of the stable update channel. Regular releases should be published in
increasing version order. The updater ignores equal and older versions.

## Assets

| Platform | Target suffix |
| --- | --- |
| Linux with glibc, x86-64 | `x86_64-unknown-linux-gnu` |
| Linux with glibc, ARM64 | `aarch64-unknown-linux-gnu` |
| macOS, Intel | `x86_64-apple-darwin` |
| macOS, Apple Silicon | `aarch64-apple-darwin` |

Each asset is a standalone executable named `<package>-v<version>-<target>`.
Release downloads include a separate `SHA256SUMS`. For manual installation,
download the matching file and checksum list, compare the output of
`shasum -a 256 FILE` with its entry, then install it with executable
permissions. For example, on Apple Silicon with the first stable release

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 vimacs-v0.2.0-aarch64-apple-darwin "$HOME/.local/bin/vimacs"
```

The checksum checks download integrity. The updater trusts the repository's
GitHub release metadata over HTTPS. Limit write access to release tags.
For unsupported systems or incompatible system libraries, use `make install`
from a checkout of the desired tag.

## Size checks

The release profile uses ThinLTO, size optimization, one codegen unit
and symbol stripping. Tree-sitter grammar crates are test dependencies.
Each native job builds and verifies the separate [parser pack](install.md#optional-parsers)
before publishing it alongside the executable with checksums.

Compare uncompressed binaries on the same target with `wc -c` and inspect
sections using `size -m` on macOS or `size -A` on Linux. Use
`cargo tree -e features --edges normal,features` to investigate feature
growth. Syntect supplies colors independently of structural parsers.
