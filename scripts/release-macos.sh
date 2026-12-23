#!/bin/sh
# The macOS half of a release, on a Mac: CI has none.
#
# Once the Release workflow has made the draft release of a tag, this builds
# `rehearse` for both kinds of Mac from that tag, adds the archives and their
# checksums to the draft, and publishes it as the latest release.
#
# Usage, in a clean checkout of the tag, with `gh` signed in:
#   scripts/release-macos.sh

set -eu
cd "$(dirname "$0")/.."

err() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

[ "$(uname -s)" = Darwin ] || err "this builds the macOS binaries, so it runs on a Mac"
[ -z "$(git status --porcelain)" ] || err "the checkout has changes: a release is built from its tag alone"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tag="v$version"
[ "$(git rev-parse HEAD)" = "$(git rev-parse --verify --quiet "$tag^{commit}")" ] || err "HEAD is not at the tag $tag"
[ "$(gh release view "$tag" --json isDraft --jq .isDraft)" = true ] || err "$tag has no draft release"

dist=$(mktemp -d)
trap 'rm -rf "$dist"' EXIT
# This Mac's folders are not named in the binaries.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    rustup target add "$target"
    cargo build --release --locked -p rehearse-cli --target "$target"
    # The names scripts/install.sh looks for, as the Release workflow's.
    name="rehearse-$version-$target"
    mkdir "$dist/$name"
    cp README.md LICENSE* "target/$target/release/rehearse" "$dist/$name/"
    # Without the Mac's own file attributes, which other tars complain about.
    COPYFILE_DISABLE=1 tar -C "$dist" --no-xattrs -czf "$dist/$name.tar.gz" "$name"
done

cd "$dist"
gh release download "$tag" --repo hannyprastya/rehearse --pattern SHA256SUMS
grep -v 'apple-darwin' SHA256SUMS > sums || true
shasum -a 256 rehearse-"$version"-*.tar.gz >> sums
mv sums SHA256SUMS
cat SHA256SUMS
gh release upload "$tag" --repo hannyprastya/rehearse --clobber rehearse-"$version"-*.tar.gz SHA256SUMS
gh release edit "$tag" --repo hannyprastya/rehearse --draft=false --latest
