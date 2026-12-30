#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

UNIVERSAL=0
SKIP_BUILD=0
KEEP_DIST=0
VARIANT="base"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --universal) UNIVERSAL=1; shift ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --keep-dist) KEEP_DIST=1; shift ;;
    --variant)
      if [[ $# -lt 2 ]]; then
        echo "--variant requires one of: base | full | all" >&2
        exit 2
      fi
      VARIANT="$2"
      shift 2
      ;;
    --variant=*)
      VARIANT="${1#*=}"
      shift
      ;;
    -h|--help)
      echo "Usage: ./scripts/package-macos.sh [--variant base|full|all] [--universal] [--skip-build] [--keep-dist]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

case "$VARIANT" in
  base|full|all) ;;
  *)
    echo "Invalid --variant '$VARIANT' (expected: base | full | all)" >&2
    exit 2
    ;;
esac

VERSION="$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "Failed to read version from Cargo.toml" >&2
  exit 1
fi

ARCH_LABEL="arm64"
if [[ "$UNIVERSAL" -eq 1 ]]; then
  ARCH_LABEL="universal"
fi

DIST_DIR="$ROOT_DIR/dist"
mkdir -p "$DIST_DIR"

build_variant_bins() {
  local v="$1"
  local feature_flags=()
  if [[ "$v" == "full" ]]; then
    feature_flags=(--features full)
  fi

  if [[ "$UNIVERSAL" -eq 1 ]]; then
    if [[ "$SKIP_BUILD" -eq 0 ]]; then
      echo "==> Building [${v}] aarch64-apple-darwin + x86_64-apple-darwin release binaries..."
      rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null 2>&1 || true
      cargo build --release -p inkcap-app ${feature_flags[@]+"${feature_flags[@]}"} --target aarch64-apple-darwin
      cargo build --release -p inkcap-app ${feature_flags[@]+"${feature_flags[@]}"} --target x86_64-apple-darwin
      cargo build --release -p inkcap-rec ${feature_flags[@]+"${feature_flags[@]}"} --target aarch64-apple-darwin
      cargo build --release -p inkcap-rec ${feature_flags[@]+"${feature_flags[@]}"} --target x86_64-apple-darwin
    fi
    BIN_INKCAP="$DIST_DIR/inkcap-${v}-universal"
    BIN_REC="$DIST_DIR/inkcap-rec-universal"
    lipo -create \
      target/aarch64-apple-darwin/release/inkcap \
      target/x86_64-apple-darwin/release/inkcap \
      -output "$BIN_INKCAP"
    lipo -create \
      target/aarch64-apple-darwin/release/inkcap-rec \
      target/x86_64-apple-darwin/release/inkcap-rec \
      -output "$BIN_REC"
  else
    if [[ "$SKIP_BUILD" -eq 0 ]]; then
      echo "==> Building [${v}] aarch64-apple-darwin release binaries..."
      rustup target add aarch64-apple-darwin >/dev/null 2>&1 || true
      cargo build --release -p inkcap-app ${feature_flags[@]+"${feature_flags[@]}"} --target aarch64-apple-darwin
      cargo build --release -p inkcap-rec ${feature_flags[@]+"${feature_flags[@]}"} --target aarch64-apple-darwin
    fi
    BIN_INKCAP="target/aarch64-apple-darwin/release/inkcap"
    BIN_REC="target/aarch64-apple-darwin/release/inkcap-rec"
  fi
}

package_one_variant() {
  local v="$1"
  local suffix=""
  if [[ "$v" == "full" ]]; then
    suffix="-full"
  fi

  local APP_DIR="$DIST_DIR/Inkcap.app"
  local DMG_STAGING="$DIST_DIR/dmg-staging"
  local DMG_PATH="$DIST_DIR/Inkcap-${VERSION}${suffix}-${ARCH_LABEL}.dmg"
  local SHA_PATH="${DMG_PATH}.sha256"

  echo "==> Packaging Inkcap v${VERSION} [${v}] (${ARCH_LABEL})"
  rm -rf "$APP_DIR" "$DMG_STAGING" "$DMG_PATH" "$SHA_PATH"

  build_variant_bins "$v"

  # Assemble .app bundle
  echo "==> Assembling Inkcap.app bundle..."
  mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
  cp "$BIN_INKCAP" "$APP_DIR/Contents/MacOS/inkcap"
  cp "$BIN_REC" "$APP_DIR/Contents/MacOS/inkcap-rec"
  chmod +x "$APP_DIR/Contents/MacOS/inkcap" "$APP_DIR/Contents/MacOS/inkcap-rec"
  rm -f "$DIST_DIR/inkcap-${v}-universal" "$DIST_DIR/inkcap-rec-universal"

  sed "s/__VERSION__/${VERSION}/g" packaging/macos/Info.plist.template > "$APP_DIR/Contents/Info.plist"
  if [[ "$v" == "full" ]]; then
    plutil -insert NSBonjourServices -json '["_inkcap-share._tcp"]' "$APP_DIR/Contents/Info.plist"
    plutil -insert NSLocalNetworkUsageDescription -string \
      "Inkcap 仅在你主动开启局域网互传会话时使用本地网络，用于在你的手机或电脑间直传截图、文本与文件。" \
      "$APP_DIR/Contents/Info.plist"
  elif plutil -extract NSLocalNetworkUsageDescription raw "$APP_DIR/Contents/Info.plist" >/dev/null 2>&1; then
    echo "Unexpected local network permission in Base" >&2
    exit 1
  fi
  plutil -lint "$APP_DIR/Contents/Info.plist"
  printf "APPL????" > "$APP_DIR/Contents/PkgInfo"

  # Generate AppIcon.icns
  echo "==> Generating AppIcon.icns..."
  python3 packaging/macos/gen_icns.py "$APP_DIR/Contents/Resources/AppIcon.icns" "$DIST_DIR/AppIcon-1024.png"

  # Codesign (Developer ID if APPLE_SIGN_IDENTITY is provided, otherwise Ad-hoc)
  local ENTITLEMENTS="packaging/macos/entitlements.plist"
  if [[ -n "${APPLE_SIGN_IDENTITY:-}" ]]; then
    echo "==> Signing with Developer ID: ${APPLE_SIGN_IDENTITY}"
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" \
      --sign "$APPLE_SIGN_IDENTITY" "$APP_DIR/Contents/MacOS/inkcap-rec"
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" \
      --sign "$APPLE_SIGN_IDENTITY" "$APP_DIR"
  else
    echo "==> Ad-hoc signing (set APPLE_SIGN_IDENTITY for Developer ID signing)"
    codesign --force --entitlements "$ENTITLEMENTS" --sign - "$APP_DIR/Contents/MacOS/inkcap-rec"
    codesign --force --entitlements "$ENTITLEMENTS" --sign - "$APP_DIR"
  fi

  echo "==> Verifying signature..."
  codesign --verify --deep --strict --verbose=2 "$APP_DIR"

  # Create compressed DMG with Applications shortcut
  echo "==> Creating DMG: ${DMG_PATH}"
  mkdir -p "$DMG_STAGING"
  cp -R "$APP_DIR" "$DMG_STAGING/Inkcap.app"
  ln -s /Applications "$DMG_STAGING/Applications"
  cat > "$DMG_STAGING/首次打开说明.txt" <<'EOF'
Inkcap 安装与首次打开说明
=========================

1. 将 Inkcap.app 拖入右侧 Applications（应用程序）文件夹。
2. 若当前版本为本地 Ad-hoc 签名，首次打开被系统提示拦截时，可在终端执行：
   xattr -cr /Applications/Inkcap.app
   或前往「系统设置 → 隐私与安全性」点击「仍要打开」。
3. 首次截图或录屏时，请在「系统设置 → 隐私与安全性 → 屏幕录制」中允许 Inkcap。
4. 如启用麦克风录屏，按弹窗提示授权麦克风即可。
5. 全量包（*-full-*.dmg）含剪贴板历史 / Snippets / Quicklinks：
   若需「回车直贴原应用」与「全局关键词自动展开」，请在「系统设置 → 隐私与安全性 → 辅助功能」中允许 Inkcap。
EOF
  if [[ "$v" == "full" ]]; then
    echo "6. 局域网互传使用明文 HTTP，请仅在可信网络开启会话，并按系统提示允许本地网络访问。" >> "$DMG_STAGING/首次打开说明.txt"
  fi

  hdiutil create -volname "Inkcap" -srcfolder "$DMG_STAGING" -ov -format UDZO -imagekey zlib-level=9 "$DMG_PATH"
  rm -rf "$DMG_STAGING"

  # Optional Notarization + Stapling
  if [[ -n "${APPLE_SIGN_IDENTITY:-}" && -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
    echo "==> Signing & notarizing DMG..."
    codesign --force --timestamp --sign "$APPLE_SIGN_IDENTITY" "$DMG_PATH"
    xcrun notarytool submit "$DMG_PATH" --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG_PATH"
  fi

  (cd "$DIST_DIR" && shasum -a 256 "$(basename "$DMG_PATH")" > "$(basename "$SHA_PATH")")
  echo "==> Finished [${v}]:"
  ls -lh "$APP_DIR/Contents/MacOS/inkcap" "$APP_DIR/Contents/MacOS/inkcap-rec" "$DMG_PATH" "$SHA_PATH"
}

if [[ "$VARIANT" == "all" ]]; then
  if [[ "$SKIP_BUILD" -eq 1 ]]; then
    echo "--skip-build cannot be used with --variant all" >&2
    exit 2
  fi
  package_one_variant "base"
  package_one_variant "full"
else
  package_one_variant "$VARIANT"
fi
