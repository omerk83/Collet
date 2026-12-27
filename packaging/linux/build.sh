#!/usr/bin/env bash
# Makes the Linux package of the checked-out commit on this machine, without GitHub minutes:
# collet-<version>-linux-x86_64.tar.gz, Collet-<version>-x86_64.AppImage and SHA256SUMS-linux.txt.
# Everything is built in a container (Dockerfile here), so the machine needs only git, Docker and
# for --upload a signed-in gh. docs/releasing.md, "Linux".
#
#   packaging/linux/build.sh [--test] [--release] [--upload] [--out <folder>]
#
# --test     run the workspace tests with OpenCASCADE before packaging
# --release  name the files by the version alone; needs a clean tree, the release notes and a
#            manual that names the version
# --upload   attach the files to the DRAFT release v<version>, which release.ps1 made. Nothing is
#            published. Needs --release, --test and the draft to be on this commit.
#
# Environment: COLLET_BUILD_CA (certificate of a proxy, trusted inside the container; the
# *_PROXY variables are passed on), COLLET_LINUX_CACHE (build folder kept between runs,
# default target/linux-cache), COLLET_STEP_LIMIT (time limit of each build or test step,
# default 90m).
set -euo pipefail

test=0 release=0 upload=0 out=
while [ $# -gt 0 ]; do
    case "$1" in
        --test) test=1 ;;
        --release) release=1 ;;
        --upload) upload=1 ;;
        --out) out=${2:?--out needs a folder}; shift ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

here=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel)
sha=$(git -C "$repo" rev-parse HEAD)
version=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\.[0-9]*\)".*/\1/p' "$repo/Cargo.toml" | head -1)
[ -n "$version" ] || { echo "No version in Cargo.toml" >&2; exit 1; }

if [ $release = 1 ]; then
    [ -z "$(git -C "$repo" status --porcelain)" ] || { echo "The working tree has changes; a release is built from a commit" >&2; exit 1; }
    [ -f "$repo/docs/release-notes-$version.md" ] || { echo "Write docs/release-notes-$version.md first" >&2; exit 1; }
    grep -qF "This manual describes Collet $version," "$repo/docs/manual/README.md" ||
        { echo "Update the manual first (docs/releasing.md)" >&2; exit 1; }
    label=$version
else
    label=$version-${sha:0:7}
fi
if [ $upload = 1 ]; then
    [ $release = 1 ] && [ $test = 1 ] || { echo "--upload needs --release and --test" >&2; exit 1; }
    # Only a draft, and only the commit it was made from: a published release is not changed.
    state=$(cd "$repo" && gh release view "v$version" --json isDraft,targetCommitish --jq '"\(.isDraft) \(.targetCommitish)"') ||
        { echo "No release v$version: make the draft with release.ps1 first" >&2; exit 1; }
    [ "$state" = "true $sha" ] || { echo "v$version must be a draft on $sha, and is (draft, commit): $state" >&2; exit 1; }
fi

out=$(mkdir -p "${out:-$repo/target/linux-files/$label}" && cd "${out:-$repo/target/linux-files/$label}" && pwd)
cache=$(mkdir -p "${COLLET_LINUX_CACHE:-$repo/target/linux-cache}" && cd "${COLLET_LINUX_CACHE:-$repo/target/linux-cache}" && pwd)

# A full disk stops a build hours in, so ask for the room first.
free=$(df -Pk "$cache" | awk 'NR==2 {print int($4 / 1048576)}')
have=$(du -sk "$cache" | awk '{print int($1 / 1048576)}')
[ $((free + have)) -ge 40 ] && [ "$free" -ge 8 ] ||
    { echo "Not enough disk space at $cache: $free GB free, it holds $have GB; a first build needs 40 GB. Nothing was deleted." >&2; exit 1; }

context=$(mktemp -d)
trap 'rm -rf "$context"' EXIT
cp "$here/Dockerfile" "$context/"
if [ -n "${COLLET_BUILD_CA:-}" ]; then cp "$COLLET_BUILD_CA" "$context/ca.crt"; else : > "$context/ca.crt"; fi
proxy=()
for name in HTTP_PROXY HTTPS_PROXY NO_PROXY http_proxy https_proxy no_proxy; do
    [ -z "${!name:-}" ] || proxy+=("$name=${!name}")
done
build_args=() run_env=()
for pair in "${proxy[@]+"${proxy[@]}"}"; do build_args+=(--build-arg "$pair"); run_env+=(-e "$pair"); done
rust=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$repo/rust-toolchain.toml")

# The host network: a proxy that listens on this machine is reachable from the container too.
docker build --network host "${build_args[@]+"${build_args[@]}"}" --build-arg "RUST_VERSION=$rust" \
    -t collet-linux-build "$context"

docker run --rm --init --network host --user "$(id -u):$(id -g)" \
    -v "$repo:/src:ro" -v "$cache:/cache" -v "$out:/out" \
    -e HOME=/cache/home -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/cache/target \
    -e "COLLET_COMMIT=${sha:0:7}" -e "LABEL=$label" -e "VERSION=$version" -e "RUN_TESTS=$test" \
    -e "STEP_LIMIT=${COLLET_STEP_LIMIT:-90m}" "${run_env[@]+"${run_env[@]}"}" \
    -w /src collet-linux-build bash /src/packaging/linux/package.sh

if [ $upload = 1 ]; then
    (cd "$repo" && gh release upload "v$version" "$out/collet-$label-linux-x86_64.tar.gz" \
        "$out/Collet-$label-x86_64.AppImage" "$out/SHA256SUMS-linux.txt" --clobber)
    echo "== Attached to the draft v$version; nothing is published"
fi
echo "== Files in $out"
