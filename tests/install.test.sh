#!/bin/sh
# Runs install.sh against a fake release in a folder, from the repository root.
# INSTALL_SHELL names the shell that runs install.sh (default: sh).
set -eu

root=$(mktemp -d)
trap 'rm -rf "${root:?}"' EXIT
releases=$root/releases
bin=$root/bin
mkdir "$root/stub"

pass() {
  echo "ok - $1"
}

fail() {
  echo "FAILED - $1"
  sed 's/^/  /' "$root/err"
  exit 1
}

sum() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi
}

# release <folder> <version> <asset> <binary>: a thence that prints its version, packed with its sum.
release() {
  mkdir -p "$releases/$1"
  printf '#!/bin/sh\necho "thence %s"\n' "$2" >"$root/$4"
  case "$3" in
    *.zip) (cd "$root" && zip -q "$releases/$1/$3" "$4") ;;
    *) tar -czf "$releases/$1/$3" -C "$root" "$4" ;;
  esac
  (cd "$releases/$1" && sum "$3" >"$3.sha256")
}

# system <uname -s> <uname -m>: what install.sh takes this machine for.
system() {
  cat >"$root/stub/uname" <<EOF
#!/bin/sh
case \$1 in -s) echo "$1" ;; -m) echo "$2" ;; esac
EOF
  chmod +x "$root/stub/uname"
}

# install <version>: from standard input, as `curl | sh` runs it, into a folder that is not there.
install() {
  rm -rf "${bin:?}"
  PATH="$root/stub:$PATH" THENCE_VERSION="$1" THENCE_INSTALL_DIR="$bin" \
    THENCE_RELEASES="file://$releases" "${INSTALL_SHELL:-sh}" <install.sh >"$root/out" 2>"$root/err"
}

# installs <check> <version> <binary> <expected version>
installs() {
  install "$2" || fail "$1"
  [ "$(ls -A "$bin")" = "$3" ] || fail "$1: the folder holds $(ls -A "$bin")"
  [ "$(cat "$root/out")" = "$(cd "$bin" && pwd)/$3" ] || fail "$1: printed $(cat "$root/out")"
  [ "$("$bin/$3" --version)" = "thence $4" ] || fail "$1: runs $("$bin/$3" --version)"
  pass "$1"
}

# refuses <check> <text of the message>
refuses() {
  if install ''; then fail "$1: it exits 0"; fi
  grep -qF "$2" "$root/err" || fail "$1: the message lacks '$2'"
  [ ! -s "$root/out" ] || fail "$1: printed $(cat "$root/out")"
  [ ! -d "$bin" ] || [ -z "$(ls -A "$bin")" ] || fail "$1: left $(ls -A "$bin")"
  pass "$1"
}

case "$(uname -s) $(uname -m)" in
  "Linux x86_64") target=x86_64-unknown-linux-musl ;;
  "Linux aarch64") target=aarch64-unknown-linux-musl ;;
  "Darwin x86_64") target=x86_64-apple-darwin ;;
  "Darwin arm64") target=aarch64-apple-darwin ;;
  *)
    echo "this test runs on Linux and macOS"
    exit 1
    ;;
esac
asset=thence-$target.tar.gz
latest=$releases/latest/download

release latest/download 9.9.9 "$asset" thence
release download/v1.2.3 1.2.3 "$asset" thence
installs "installs the latest version" '' thence 9.9.9
installs "installs a pinned version" 1.2.3 thence 1.2.3
installs "installs a pinned version written with a v" v1.2.3 thence 1.2.3

echo "0000000000000000000000000000000000000000000000000000000000000000  $asset" >"$latest/$asset.sha256"
refuses "refuses a wrong sum" "$asset does not match"
: >"$latest/$asset.sha256"
refuses "refuses an empty sum" "$asset does not match"
rm "${latest:?}/${asset:?}"
refuses "names a missing asset" "cannot download $asset"

system FreeBSD amd64
refuses "names an unknown system" "no release for FreeBSD amd64"
refuses "tells an unknown system to build from source" "cargo install --git https://github.com/kasvith/thence"

# No release holds these, so the message names the asset install.sh asks for.
while read -r os cpu target; do
  system "$os" "$cpu"
  refuses "asks for $target on $os $cpu" "cannot download thence-$target.tar.gz from"
done <<EOF
Linux x86_64 x86_64-unknown-linux-musl
Linux aarch64 aarch64-unknown-linux-musl
Linux arm64 aarch64-unknown-linux-musl
Darwin x86_64 x86_64-apple-darwin
Darwin arm64 aarch64-apple-darwin
EOF

system MINGW64_NT-10.0 x86_64
windows=thence-x86_64-pc-windows-msvc.zip
refuses "asks for the zip on Windows" "cannot download $windows"
if command -v zip >/dev/null && command -v unzip >/dev/null; then
  release latest/download 9.9.9 "$windows" thence.exe
  installs "installs thence.exe on Windows" '' thence.exe 9.9.9
else
  echo "skipped - installs thence.exe on Windows: zip or unzip is missing"
fi
