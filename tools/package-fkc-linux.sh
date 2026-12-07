#!/usr/bin/env bash
# Готовая сборка с необязательным скриптом установки ярлыка.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
binary=$(realpath -- "${1:-$root/target/fast/yamusic-rs}")
out=${2:-$root/target/fkc-dist}
version=$("$binary" --version | awk '{print $NF}')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+\+fkc\.[0-9]+$ ]] || { echo "Неожиданная версия: $version" >&2; exit 1; }
arch=$(uname -m)
platform=${FKC_PACKAGE_PLATFORM:-ubuntu22}
case "$platform" in ubuntu22|arch) ;; *) echo "Неизвестная платформа: $platform" >&2; exit 1 ;; esac
name="yamusic-rs-fkc-${version/+/-}-linux-$arch-$platform"
glibc=$(objdump -T "$binary" | sed -n 's/.*(GLIBC_\([^)]*\)).*/\1/p' | sort -Vu | tail -n 1)
mkdir -p "$out"
out=$(realpath -- "$out")
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
folder="$stage/$name"
mkdir -p "$folder/tools" "$folder/packaging/icons"
install -m 755 "$binary" "$folder/yamusic-rs"
install -m 755 "$root/tools/install-fkc-linux.sh" "$folder/tools/"
cp "$root"/packaging/icons/{16,32,48,64,128,256}.png "$folder/packaging/icons/"
cp "$root/LICENSE" "$root/FKC-LINUX.md" "$folder/"
cat > "$folder/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
exec bash "$root/tools/install-fkc-linux.sh" --binary "$root/yamusic-rs" "$@"
EOF
chmod 755 "$folder/install.sh"
cat > "$folder/INSTALL.txt" <<EOF
Яндекс Музыка RS — F_ckCensor $version ($arch)

Закройте текущий клиент. В распакованной папке запустите готовую сборку:
    ./yamusic-rs

Если хотите добавить приложение в меню, дополнительно выполните:
    bash install.sh
Скрипт скопирует приложение в постоянную папку и создаст ярлык.
Вход и настройки сохраняются. Запускайте от обычного пользователя.
Для возврата к обычному RS закройте модификацию и запустите оригинальную сборку.
Полная инструкция: FKC-LINUX.md.

Сборка: $platform, $arch, glibc $glibc и новее.
Нужны системные ALSA, Fontconfig, FreeType, libstdc++, X11/Wayland и xkbcommon.
Ubuntu/Debian:
 sudo apt install libasound2 libfontconfig1 libfreetype6 libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libwayland-cursor0 xdg-utils
Arch/Omarchy:
 sudo pacman -S --needed alsa-lib fontconfig freetype2 libx11 libxcursor libxi libxrandr libxkbcommon libxkbcommon-x11 wayland xdg-utils

Обновления: https://github.com/malinnary/F_ckCensor/releases
Исходники и лицензия GPL-3.0-only: https://github.com/malinnary/F_ckCensor/tree/rust-client
EOF
tar -czf "$out/$name.tar.gz" -C "$stage" "$name"
if [[ $platform == ubuntu22 ]]; then
    install -m 755 "$binary" "$out/yamusic-rs-linux-$arch"
fi
printf '%s\n' "$out/$name.tar.gz"
