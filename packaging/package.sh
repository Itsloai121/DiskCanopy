#!/usr/bin/env bash
# Puts everything a user needs into one file in dist/. Usage: package.sh windows|linux|macos
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p dist
texts=(LICENSE THIRD-PARTY-LICENSES.txt)

try() { # the packed program must start and write a report
  "$1" --export target/try.csv src --depth 1
  test -s target/try.csv
}

case "$1" in
  windows)
    cargo build --release --locked
    folder="dist/DiskCanopy-$version-windows-x64"
    mkdir "$folder"
    cp target/release/DiskCanopy.exe "${texts[@]}" "$folder"
    try "$folder/DiskCanopy.exe"
    (cd "$folder" && 7z a -tzip -mx=9 "../$(basename "$folder").zip" . >/dev/null)
    rm -r "$folder"
    ;;
  linux)
    cargo build --release --locked
    name="DiskCanopy-$version-linux-x64"
    mkdir "dist/$name"
    cp target/release/DiskCanopy "${texts[@]}" packaging/diskcanopy.desktop "dist/$name"
    cp res/app.png "dist/$name/diskcanopy.png"
    try "dist/$name/DiskCanopy"
    tar -C dist --owner=0 --group=0 -czf "dist/$name.tar.gz" "$name"
    rm -r "dist/$name"
    ;;
  macos)
    # One program for both kinds of Mac.
    export MACOSX_DEPLOYMENT_TARGET=11.0
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
    app=dist/DiskCanopy.app
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    lipo -create -output "$app/Contents/MacOS/DiskCanopy" target/{aarch64,x86_64}-apple-darwin/release/DiskCanopy
    sed "s/VERSION/$version/" packaging/Info.plist > "$app/Contents/Info.plist"
    cp res/app.icns "${texts[@]}" "$app/Contents/Resources"
    # Not a paid signature, only the kind that every program needs to start on newer Macs.
    codesign --force --sign - "$app"
    codesign --verify --strict "$app"
    try "$app/Contents/MacOS/DiskCanopy"
    lipo "$app/Contents/MacOS/DiskCanopy" -verify_arch arm64 x86_64
    ditto -c -k --keepParent "$app" "dist/DiskCanopy-$version-macos.zip"
    rm -r "$app"
    ;;
  *)
    echo "Usage: package.sh windows|linux|macos" >&2
    exit 2
    ;;
esac
ls -l dist
