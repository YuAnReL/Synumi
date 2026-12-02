#!/bin/bash
set -euo pipefail

if [[ $# != 2 || $(uname -s) != Darwin ]]; then
  echo 'Usage on macOS: package-macos.sh <Apple Silicon executable> <new output directory>' >&2
  exit 1
fi

renderer_dir=$(cd -- "$(dirname -- "$0")" && pwd)
config="$renderer_dir/src-tauri"
if ! /usr/bin/file -b "$1" | /usr/bin/grep -q 'Mach-O 64-bit executable arm64'; then
  echo 'Expected an Apple Silicon macOS executable.' >&2
  exit 1
fi
executable=$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")
mkdir -- "$2"
output=$(cd -- "$2" && pwd)
app="$output/Synumi.app"
identity=$(/usr/bin/plutil -extract identifier raw "$config/tauri.macos.conf.json")
version=$(/usr/bin/plutil -extract version raw "$config/tauri.conf.json")
minimum=$(/usr/bin/plutil -extract bundle.macOS.minimumSystemVersion raw "$config/tauri.macos.conf.json")

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$executable" "$app/Contents/MacOS/word-refiner-tauri"
cp "$config/icons/icon.icns" "$app/Contents/Resources/icon.icns"
cp "$renderer_dir/../../../LICENSE" "$renderer_dir/../../../NOTICE" "$app/Contents/Resources/"
plist="$app/Contents/Info.plist"
cp "$config/Info.plist" "$plist"
/usr/bin/plutil -insert CFBundleDisplayName -string Synumi "$plist"
/usr/bin/plutil -insert CFBundleName -string Synumi "$plist"
/usr/bin/plutil -insert CFBundleExecutable -string word-refiner-tauri "$plist"
/usr/bin/plutil -insert CFBundleIdentifier -string "$identity" "$plist"
/usr/bin/plutil -insert CFBundleIconFile -string icon.icns "$plist"
/usr/bin/plutil -insert CFBundlePackageType -string APPL "$plist"
/usr/bin/plutil -insert CFBundleShortVersionString -string "$version" "$plist"
/usr/bin/plutil -insert CFBundleVersion -string "$version" "$plist"
/usr/bin/plutil -insert LSMinimumSystemVersion -string "$minimum" "$plist"

/usr/bin/codesign --force --sign "${SYNOMI_MACOS_SIGN_IDENTITY:--}" "$app"
/usr/bin/codesign --verify --strict "$app"

stage=$(/usr/bin/mktemp -d "$output/.image.XXXXXX")
trap '[[ "$stage" == "$output"/.image.* ]] && /bin/rm -rf -- "$stage"' EXIT
/usr/bin/ditto "$app" "$stage/Synumi.app"
ln -s /Applications "$stage/Applications"
/usr/bin/hdiutil create -quiet -volname Synumi -srcfolder "$stage" -format UDZO "$output/Synumi.dmg"
printf '%s\n' "$app" "$output/Synumi.dmg"
