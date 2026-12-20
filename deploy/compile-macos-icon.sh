#!/bin/bash
# Compile the same Icon Composer document used by MyMediaPhone.
set -euo pipefail
output=${1:?usage: compile-macos-icon.sh OUTPUT_DIRECTORY}
mkdir -p "$output"
output=$(cd "$output" && pwd -P)
cd "$(dirname "$0")/.."
xcrun actool apple/AppIcon.icon --platform macosx --target-device mac \
  --minimum-deployment-target 27.2 --app-icon AppIcon --compile "$output" \
  --output-partial-info-plist "$output/icons.plist"
test "$(plutil -extract CFBundleIconName raw "$output/icons.plist")" = AppIcon
# actool stores small Finder fallbacks in the ICNS and Retina and layered images in Assets.car.
iconutil -c iconset "$output/AppIcon.icns" -o "$output/check.iconset"
test -s "$output/check.iconset/icon_16x16.png"
xcrun assetutil --info "$output/Assets.car" > "$output/assets.json"
node - "$output/assets.json" <<'JS'
const assert = require('node:assert/strict')
const icons = require(process.argv[2]).filter(item => item.Name === 'AppIcon')
assert(icons.some(item => item.PixelWidth === 1024), 'Missing Retina app icon')
const layers = icons.filter(item => item.AssetType === 'IconImageStack' && item.LayerCount >= 2)
for (const mode of ['NSAppearanceNameAqua', 'NSAppearanceNameDarkAqua', 'ISAppearanceTintable']) {
  assert(layers.some(item => item.Appearance === mode), 'Missing layered app icon for ' + mode)
}
JS
