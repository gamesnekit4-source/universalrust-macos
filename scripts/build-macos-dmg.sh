#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
STAGE_DIR="$ROOT_DIR/.dmg-stage"
rm -rf "$DIST_DIR" "$STAGE_DIR"
mkdir -p "$DIST_DIR" "$STAGE_DIR"

MODE="${1:-universal}" # "universal" (arm64 + x86_64) or "native"
TARGET_APP="${2:-all}" # "all", "anirust", "serialrust", or "readrust"

make_icns() {
  local src_png="$1"
  local out_icns="$2"
  local iconset="$STAGE_DIR/tmp.iconset"
  rm -rf "$iconset"
  mkdir -p "$iconset"

  sips -s format png -z 16 16     "$src_png" --out "$iconset/icon_16x16.png" >/dev/null
  sips -s format png -z 32 32     "$src_png" --out "$iconset/icon_16x16@2x.png" >/dev/null
  sips -s format png -z 32 32     "$src_png" --out "$iconset/icon_32x32.png" >/dev/null
  sips -s format png -z 64 64     "$src_png" --out "$iconset/icon_32x32@2x.png" >/dev/null
  sips -s format png -z 128 128   "$src_png" --out "$iconset/icon_128x128.png" >/dev/null
  sips -s format png -z 256 256   "$src_png" --out "$iconset/icon_128x128@2x.png" >/dev/null
  sips -s format png -z 256 256   "$src_png" --out "$iconset/icon_256x256.png" >/dev/null
  sips -s format png -z 512 512   "$src_png" --out "$iconset/icon_256x256@2x.png" >/dev/null
  sips -s format png -z 512 512   "$src_png" --out "$iconset/icon_512x512.png" >/dev/null
  sips -s format png -z 1024 1024 "$src_png" --out "$iconset/icon_512x512@2x.png" >/dev/null

  iconutil -c icns "$iconset" -o "$out_icns"
  rm -rf "$iconset"
}

build_app() {
  local dir_name="$1"
  local bin_name="$2"
  local app_name="$3"
  local bundle_id="$4"
  local version="$5"
  local category="$6"

  echo "========================================================"
  echo "==> Building $app_name ($bundle_id) [$MODE, profile=macos]"
  echo "========================================================"

  local crate_dir="$ROOT_DIR/$dir_name"
  local app_bundle="$STAGE_DIR/$app_name.app"
  local macos_dir="$app_bundle/Contents/MacOS"
  local res_dir="$app_bundle/Contents/Resources"
  rm -rf "$app_bundle"
  mkdir -p "$macos_dir" "$res_dir"

  pushd "$crate_dir" >/dev/null
  export MACOSX_DEPLOYMENT_TARGET="12.0"
  export CARGO_TARGET_DIR="$ROOT_DIR/target-shared"

  if [ "$MODE" = "universal" ]; then
    cargo build --profile macos --target aarch64-apple-darwin
    cargo build --profile macos --target x86_64-apple-darwin
    lipo -create \
      "$CARGO_TARGET_DIR/aarch64-apple-darwin/macos/$bin_name" \
      "$CARGO_TARGET_DIR/x86_64-apple-darwin/macos/$bin_name" \
      -output "$macos_dir/$bin_name"
  else
    cargo build --profile macos
    cp "$CARGO_TARGET_DIR/macos/$bin_name" "$macos_dir/$bin_name"
  fi
  chmod +x "$macos_dir/$bin_name"
  popd >/dev/null

  # Generate Apple .icns icon
  if [ -f "$crate_dir/assets/icon.png" ]; then
    make_icns "$crate_dir/assets/icon.png" "$res_dir/AppIcon.icns"
  fi

  # Write production Info.plist (WKWebView media playback + Retina + macOS 12+)
  cat > "$app_bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>ru</string>
  <key>CFBundleDisplayName</key>
  <string>${app_name}</string>
  <key>CFBundleExecutable</key>
  <string>${bin_name}</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>${bundle_id}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${app_name}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${version}</string>
  <key>CFBundleVersion</key>
  <string>${version}</string>
  <key>LSApplicationCategoryType</key>
  <string>${category}</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsArbitraryLoads</key>
    <true/>
    <key>NSAllowsArbitraryLoadsInWebContent</key>
    <true/>
  </dict>
</dict>
</plist>
PLIST

  # Ad-hoc sign so Apple Silicon (M1/M2/M3/M4) executes cleanly
  codesign --force --deep --sign - "$app_bundle"

  # Prepare DMG root with Applications shortcut + quick RU install note
  local dmg_root="$STAGE_DIR/dmg-$bin_name"
  rm -rf "$dmg_root"
  mkdir -p "$dmg_root"
  cp -R "$app_bundle" "$dmg_root/"
  ln -s /Applications "$dmg_root/Applications"

  cat > "$dmg_root/Как установить.txt" <<TXT
Установка ${app_name} на macOS (Apple Silicon M1-M4 и Intel)
============================================================
1. Перетащите ${app_name}.app в папку Applications (Программы).
2. Если macOS покажет предупреждение «Не удалось проверить разработчика»:
   Способ А: Откройте Системные настройки → Конфиденциальность и безопасность → нажмите «Открыть всё равно».
   Способ Б: В Терминале выполните:
     xattr -cr /Applications/${app_name}.app
3. Запустите ${app_name} из Launchpad или папки Программы!
4. Войдите через Discord — весь ваш прогресс синхронизируется с Windows и телефоном.
TXT

  local out_dmg="$DIST_DIR/${app_name}-macOS.dmg"
  local attempt=1
  until hdiutil create \
    -volname "${app_name}" \
    -srcfolder "$dmg_root" \
    -ov \
    -format UDZO \
    -imagekey zlib-level=9 \
    "$out_dmg"; do
    if [ "$attempt" -ge 3 ]; then
      echo "ERROR: hdiutil create failed after 3 attempts for $app_name"
      exit 1
    fi
    attempt=$((attempt + 1))
    echo "Retrying hdiutil create (attempt $attempt)..."
    sleep 3
  done

  echo "==> Built: $out_dmg ($(du -h "$out_dmg" | cut -f1))"
}

if [ "$TARGET_APP" = "all" ] || [ "$TARGET_APP" = "anirust" ]; then
  build_app "anirust"    "anirust"    "AniRust"    "com.universalrust.anirust"    "2.1.0" "public.app-category.entertainment"
fi
if [ "$TARGET_APP" = "all" ] || [ "$TARGET_APP" = "serialrust" ]; then
  build_app "serialrust" "serialrust" "SerialRust" "com.universalrust.serialrust" "2.1.0" "public.app-category.entertainment"
fi
if [ "$TARGET_APP" = "all" ] || [ "$TARGET_APP" = "readrust" ]; then
  build_app "readrust"   "readrust"   "ReadRust"   "com.universalrust.readrust"   "1.1.0" "public.app-category.books"
fi

(cd "$DIST_DIR" && shasum -a 256 *.dmg > SHA256SUMS.txt)
ls -lh "$DIST_DIR"
