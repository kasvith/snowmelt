#!/bin/sh
# Installs thence from a GitHub release:
#   curl -fsSL https://raw.githubusercontent.com/kasvith/thence/main/install.sh | sh
# THENCE_VERSION      0.0.1 or v0.0.1 (default: the latest release)
# THENCE_INSTALL_DIR  where the binary goes (default: ~/.local/bin)
# THENCE_RELEASES     base URL of the releases
set -eu

say() {
  echo "thence: $*" >&2
}

die() {
  say "$*"
  exit 1
}

download() {
  if command -v curl >/dev/null; then
    curl -fsSL -o "$2" "$1"
  elif command -v wget >/dev/null; then
    wget -q -O "$2" "$1"
  else
    die "curl or wget is needed"
  fi
}

# Reads standard input: given a path with a backslash, sha256sum puts one before the sum.
sum() {
  if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi
}

# Called on the last line, so a download of this script that is cut short runs nothing.
main() {
  source_hint="To build it from source: cargo install --git https://github.com/kasvith/thence"

  system="$(uname -s) $(uname -m)"
  binary=thence
  case "$system" in
    "Linux x86_64") asset=thence-x86_64-unknown-linux-musl.tar.gz ;;
    "Linux aarch64" | "Linux arm64") asset=thence-aarch64-unknown-linux-musl.tar.gz ;;
    "Darwin x86_64") asset=thence-x86_64-apple-darwin.tar.gz ;;
    "Darwin arm64") asset=thence-aarch64-apple-darwin.tar.gz ;;
    MINGW*" x86_64" | MSYS*" x86_64" | CYGWIN*" x86_64")
      asset=thence-x86_64-pc-windows-msvc.zip
      binary=thence.exe
      ;;
    *) die "there is no release for $system. $source_hint" ;;
  esac

  base=${THENCE_RELEASES:-https://github.com/kasvith/thence/releases}
  version=${THENCE_VERSION:-}
  if [ -n "$version" ]; then
    from=$base/download/v${version#v}
  else
    from=$base/latest/download
  fi

  dir=${THENCE_INSTALL_DIR:-$HOME/.local/bin}
  mkdir -p "$dir"
  dir=$(CDPATH='' cd "$dir" && pwd)
  # Inside the install folder, so the last step is a rename and never leaves half a file.
  tmp=$(mktemp -d "$dir/.thence.XXXXXX")
  trap 'rm -rf "${tmp:?}"' EXIT
  trap 'exit 1' HUP INT TERM

  for file in "$asset" "$asset.sha256"; do
    download "$from/$file" "$tmp/$file" || die "cannot download $file from $from. $source_hint"
  done

  # Compared by hand: some `sha256sum -c` accept a sum file that holds no sum.
  want=$(cat "$tmp/$asset.sha256")
  got=$(sum <"$tmp/$asset")
  if [ -z "${want%% *}" ] || [ "${want%% *}" != "${got%% *}" ]; then
    die "$asset does not match its sha256 sum, nothing is installed"
  fi

  case "$asset" in
    *.zip) unzip -q "$tmp/$asset" "$binary" -d "$tmp" ;;
    *) tar -xzf "$tmp/$asset" -C "$tmp" "$binary" ;;
  esac
  chmod 755 "$tmp/$binary"
  mv -f "$tmp/$binary" "$dir/$binary"

  case ":$PATH:" in
    *":$dir:"*) ;;
    *) say "$dir is not on your PATH, add it with: export PATH=\"$dir:\$PATH\"" ;;
  esac
  echo "$dir/$binary"
}

main
