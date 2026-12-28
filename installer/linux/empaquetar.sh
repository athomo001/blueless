#!/usr/bin/env bash
# Deja en dist/ el .deb, el .rpm y el .AppImage. Solo para la integración continua;
# necesita VERSION y los ejecutables ya compilados en target/release.
set -euo pipefail
: "${VERSION:?falta VERSION}"
mkdir -p dist

go install github.com/goreleaser/nfpm/v2/cmd/nfpm@v2.41.3
nfpm="$(go env GOPATH)/bin/nfpm"
for tipo in deb rpm; do
    "$nfpm" package -f installer/linux/nfpm.yaml -p "$tipo" -t dist/
done

app="$(mktemp -d)/Blueless.AppDir"
install -Dm755 target/release/blueless "$app/usr/bin/blueless"
install -Dm755 target/release/blueless-gui "$app/usr/bin/blueless-gui"
install -Dm755 installer/linux/AppRun "$app/AppRun"
install -Dm644 installer/linux/blueless.desktop "$app/blueless.desktop"
install -Dm644 assets/logo/icono-256.png "$app/blueless.png"

herramienta="$(mktemp -d)/appimagetool"
curl -fsSL -o "$herramienta" \
    https://github.com/AppImage/appimagetool/releases/download/1.9.0/appimagetool-x86_64.AppImage
chmod +x "$herramienta"
ARCH=x86_64 "$herramienta" --appimage-extract-and-run "$app" "dist/blueless-$VERSION-x86_64.AppImage"
