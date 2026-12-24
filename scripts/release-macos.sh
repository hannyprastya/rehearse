#!/bin/sh
# The macOS half of a release, on a Mac: CI has none.
#
# Once the Release workflow has made the draft release of a tag, this builds
# `rehearse` for both kinds of Mac from that tag, signs them, has Apple
# notarize them, adds the archives and their checksums to the draft, and
# publishes it as the latest release. Nothing is uploaded to the release
# unless Apple accepts both.
#
# It needs, in this Mac's keychain:
#   - a "Developer ID Application" certificate with its private key. With more
#     than one, APPLE_SIGNING_IDENTITY names the one to use.
#   - a login for notarizing, saved once from an App Store Connect API key
#     (Developer access is enough):
#       xcrun notarytool store-credentials rehearse-notarize \
#         --key AuthKey_ID.p8 --key-id ID --issuer ISSUER
#     Another saved login is named by NOTARY_PROFILE.
#
# Usage, in a clean checkout of the tag, with `gh` signed in:
#   scripts/release-macos.sh
# Before there is a tag, to try the build, the signing and the notarizing:
#   scripts/release-macos.sh --dry-run

set -eu
cd "$(dirname "$0")/.."

err() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

dry_run=false
case "${1:-}" in
    "") ;;
    --dry-run) dry_run=true ;;
    *) err "unknown argument: $1" ;;
esac

[ "$(uname -s)" = Darwin ] || err "this builds the macOS binaries, so it runs on a Mac"
[ -z "$(git status --porcelain)" ] || err "the checkout has changes: a release is built from its tag alone"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tag="v$version"
if [ "$dry_run" = false ]; then
    [ "$(git rev-parse HEAD)" = "$(git rev-parse --verify --quiet "$tag^{commit}")" ] || err "HEAD is not at the tag $tag"
    [ "$(gh release view "$tag" --json isDraft --jq .isDraft)" = true ] || err "$tag has no draft release"
fi

# What signing needs is looked for first, before the long build.
identity=${APPLE_SIGNING_IDENTITY:-$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: .*\)"$/\1/p' | sort -u)}
[ -n "$identity" ] || err "the keychain has no valid Developer ID Application certificate"
[ "$(printf '%s\n' "$identity" | wc -l)" -eq 1 ] || err "the keychain has more than one Developer ID Application certificate: name one in APPLE_SIGNING_IDENTITY"
profile=${NOTARY_PROFILE:-rehearse-notarize}
xcrun notarytool history --keychain-profile "$profile" >/dev/null || err "the notarizing login \`$profile\` does not work: see the top of this script"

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
    codesign --force --timestamp --options runtime --identifier dev.rehearse.cli --sign "$identity" "$dist/$name/rehearse"
done

# Apple's answer cannot be stapled to a bare program: a Mac asks for it online.
mkdir "$dist/notarize"
cp -R "$dist"/rehearse-"$version"-* "$dist/notarize/"
ditto -c -k "$dist/notarize" "$dist/notarize.zip"
xcrun notarytool submit "$dist/notarize.zip" --keychain-profile "$profile" --wait --timeout 1h
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    name="rehearse-$version-$target"
    codesign --verify --strict --check-notarization -R=notarized "$dist/$name/rehearse" ||
        err "$name is not notarized: \`xcrun notarytool log ID --keychain-profile $profile\` says why"
    # Without the Mac's own file attributes, which other tars complain about.
    COPYFILE_DISABLE=1 tar -C "$dist" --no-xattrs -czf "$dist/$name.tar.gz" "$name"
done

cd "$dist"
if [ "$dry_run" = true ]; then
    shasum -a 256 rehearse-"$version"-*.tar.gz
    echo "signed and notarized; a dry run, so nothing is released"
    exit 0
fi
gh release download "$tag" --repo hannyprastya/rehearse --pattern SHA256SUMS
grep -v 'apple-darwin' SHA256SUMS > sums || true
shasum -a 256 rehearse-"$version"-*.tar.gz >> sums
mv sums SHA256SUMS
cat SHA256SUMS
gh release upload "$tag" --repo hannyprastya/rehearse --clobber rehearse-"$version"-*.tar.gz SHA256SUMS
gh release edit "$tag" --repo hannyprastya/rehearse --draft=false --latest
