#!/bin/bash
# Build a local macOS disk image. No upload, notarization or system installation.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=${1:?usage: package-macos.sh OUTPUT_DIRECTORY}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd -P)
version=$(awk -F'"' '/^version = / {print $2; exit}' server/Cargo.toml)
grep -Fxq "MARKETING_VERSION = ${version%%-*}" apple/Phone/App.xcconfig
test "$(node -p "require('./web/package.json').version")" = "$version"
revision=$(git rev-parse HEAD)
git diff --quiet HEAD -- apple
stage=$(mktemp -d "$dest/.stage-XXXXXXXX")
mkdir "$stage/disk"
trap 'rm -r "$stage"' EXIT
app="$stage/disk/片屿.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
(cd apple && xcrun swift build --disable-automatic-resolution -c release)
bin=$(cd apple && xcrun swift build --disable-automatic-resolution -c release --show-bin-path)
install -m 644 LICENSE NOTICE THIRD_PARTY.md "$contents/Resources/"
bash deploy/compile-macos-icon.sh "$stage/icon"
install -m 644 "$stage/icon/AppIcon.icns" "$stage/icon/Assets.car" "$contents/Resources/"
install -m 755 "$bin/MyMedia" "$contents/MacOS/MyMedia"
for bundle in "$bin"/*.bundle; do
  if test -d "$bundle"; then ditto "$bundle" "$contents/Resources/$(basename "$bundle")"; fi
done
plist="$contents/Info.plist"
plutil -create xml1 "$plist"
field() { plutil -insert "$1" -string "$2" "$plist"; }
field CFBundleIdentifier local.mymedia.mac
field CFBundleName 片屿
field CFBundleDisplayName 片屿
field CFBundleIconFile "$(plutil -extract CFBundleIconFile raw "$stage/icon/icons.plist")"
field CFBundleIconName "$(plutil -extract CFBundleIconName raw "$stage/icon/icons.plist")"
field CFBundleExecutable MyMedia
field CFBundlePackageType APPL
field CFBundleShortVersionString "${version%%-*}"
field MyMediaVersion "$version"
field CFBundleVersion "$(git rev-list --count HEAD)"
field MyMediaRevision "$revision"
field MyMediaBuildTime "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
field LSMinimumSystemVersion 27.2
field NSLocalNetworkUsageDescription "连接你填写的局域网媒体服务器，浏览片库并播放视频。"
plutil -insert NSAppTransportSecurity -dictionary "$plist"
plutil -insert NSAppTransportSecurity.NSAllowsArbitraryLoads -bool true "$plist"
plutil -lint "$plist"
codesign --force --sign "${MYMEDIA_MAC_SIGN_IDENTITY:--}" --options runtime "$app"
codesign --verify --strict --deep "$app"
ln -s /Applications "$stage/disk/Applications"
image="$dest/MyMedia-$version-${revision:0:12}.dmg"
hdiutil create -quiet -volname 片屿 -srcfolder "$stage/disk" -format UDZO "$image"
hdiutil verify "$image"
(cd "$dest" && shasum -a 256 "$(basename "$image")" >"$(basename "$image").sha256")
