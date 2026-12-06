#!/usr/bin/env bash
set -euo pipefail

# Запускается от обычного пользователя. Администратор нужен только для удаления
# системного пакета, когда пользователь явно выбрал полную замену.
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
prefix="$HOME/.local"
mode=""
binary=""
while (($#)); do
    case "$1" in
        --mode) mode=${2:?Укажите режим}; shift 2 ;;
        --binary) binary=${2:?Укажите исполняемый файл}; shift 2 ;;
        --prefix) prefix=${2:?Укажите папку}; shift 2 ;;
        --help)
            printf '%s\n' 'Установка F_ckCensor: install-fkc-linux.sh [--mode install|side-by-side|replace] [--binary ФАЙЛ] [--prefix ~/.local]'
            exit 0 ;;
        *) printf 'Неизвестный параметр: %s\n' "$1" >&2; exit 1 ;;
    esac
done
case "$mode" in ''|install|side-by-side|replace) ;; *) printf 'Неизвестный режим: %s\n' "$mode" >&2; exit 1 ;; esac
case "$prefix" in "$HOME"/*) ;; *) printf '%s\n' 'Папка установки должна находиться внутри домашней папки пользователя.' >&2; exit 1 ;; esac

appdir="$prefix/lib/yamusic-rs-fkc"
apps="$prefix/share/applications"
if [[ -z $binary ]]; then
    for candidate in "$root/target/release/yamusic-rs" "$root/target/fast/yamusic-rs" "$root/yamusic-rs"; do
        if [[ -x $candidate ]]; then binary=$candidate; break; fi
    done
fi
[[ -x $binary ]] || { printf '%s\n' 'Не найден исполняемый файл. Сначала соберите клиент или укажите --binary.' >&2; exit 1; }
binary=$(realpath -- "$binary")

find_original() {
    local system=${FKC_SYSTEM_BINARY:-/usr/bin/yamusic-rs} candidate
    if [[ -x $system ]]; then printf '%s\n' "$system"; return; fi
    # Явная подстановка используется изолированными тестами установщика.
    if [[ ${FKC_SYSTEM_BINARY+x} ]]; then return; fi
    candidate=$(command -v yamusic-rs || true)
    case "$candidate" in ''|"$prefix/bin/yamusic-rs"|"$appdir/yamusic-rs") return ;; esac
    [[ ! -x $candidate ]] || printf '%s\n' "$candidate"
}
original=$(find_original)
if [[ -z $mode && -f $appdir/install-mode ]]; then
    saved=$(cat "$appdir/install-mode")
    case "$saved" in install|side-by-side|replace) mode=$saved ;; esac
fi
if [[ -z $mode && -n $original ]]; then
    printf 'Найден обычный клиент: %s\n' "$original"
    printf '%s\n' '1) Оставить оригинал и установить F_ckCensor рядом' '2) Полностью заменить оригинал сборкой F_ckCensor'
    if [[ ! -t 0 ]]; then
        printf '%s\n' 'В неинтерактивном запуске укажите --mode side-by-side или --mode replace.' >&2
        exit 1
    fi
    read -r -p 'Выберите вариант [1/2]: ' choice
    case "$choice" in 1) mode=side-by-side ;; 2) mode=replace ;; *) printf '%s\n' 'Установка отменена: вариант не выбран.' >&2; exit 1 ;; esac
fi
mode=${mode:-install}
if [[ $mode == install && -n $original ]]; then
    printf '%s\n' 'Уже есть обычный клиент: выберите side-by-side или replace.' >&2
    exit 1
fi

remove_original() {
    local package=""
    if command -v pacman >/dev/null && package=$(pacman -Qoq -- "$original" 2>/dev/null); then
        case "$package" in yamusic-rs|yamusic-rs-bin|yamusic-rs-git) ;; *) printf 'Отказ от удаления постороннего пакета: %s\n' "$package" >&2; return 1 ;; esac
        printf 'Будет удалён пакет %s. Вход, настройки и пользовательские данные сохранятся.\n' "$package"
        sudo pacman -R --noconfirm -- "$package"
    elif command -v dpkg-query >/dev/null && package=$(dpkg-query -S "$original" 2>/dev/null); then
        package=${package%%: /*}
        case "$package" in yamusic-rs|yamusic-rs:amd64|yamusic-rs:arm64) ;; *) printf 'Неизвестный пакет: %s\n' "$package" >&2; return 1 ;; esac
        sudo apt-get remove -y -- "$package"
    elif [[ $original == "$HOME/"* && ! -L $original ]]; then
        backup="$original.before-fkc"
        [[ ! -e $backup ]] || backup="$backup-$(date +%Y%m%d-%H%M%S)"
        mv -- "$original" "$backup"
    else
        printf '%s\n' 'Не удалось безопасно определить пакет оригинала. Удалите его штатным менеджером или выберите установку рядом.' >&2
        return 1
    fi
}

# Сначала подготовка, затем административное действие и атомарная замена файла.
install -d "$appdir" "$prefix/bin" "$apps"
install -m 755 "$binary" "$appdir/yamusic-rs.new"
trap 'rm -f -- "$appdir/yamusic-rs.new"' EXIT
if [[ $mode == replace && -n $original ]]; then remove_original; fi
mv -- "$appdir/yamusic-rs.new" "$appdir/yamusic-rs"
for size in 16 32 48 64 128 256; do
    icon="$root/packaging/icons/$size.png"
    if [[ -f $icon ]]; then
        folder="$prefix/share/icons/hicolor/${size}x${size}/apps"
        install -d "$folder"
        install -m 644 "$icon" "$folder/yamusic-rs.png"
    fi
done
write_launcher() {
    printf '#!/usr/bin/env bash\n# YAMUSIC_FKC_LAUNCHER\nexec "%s/yamusic-rs" "$@"\n' "$appdir" > "$1"
    chmod 755 "$1"
}
write_launcher "$prefix/bin/yamusic-rs-fkc"
desktop=yamusic-rs-fkc.desktop
if [[ $mode == replace ]]; then
    write_launcher "$prefix/bin/yamusic-rs"
    desktop=yamusic-rs.desktop
    if [[ -f $apps/yamusic-rs-fkc.desktop ]]; then rm -- "$apps/yamusic-rs-fkc.desktop"; fi
fi
cat > "$apps/$desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Яндекс Музыка RS — F_ckCensor
Comment=Оригинальные версии из баз F_ckCensor
Exec="$prefix/bin/yamusic-rs-fkc"
Icon=yamusic-rs
Terminal=false
Categories=AudioVideo;Audio;Player;
Keywords=music;yandex;fkc;музыка;яндекс;
StartupWMClass=yamusic-rs
EOF
printf '%s\n' "$mode" > "$appdir/install-mode"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
printf 'Установлено: Яндекс Музыка RS — F_ckCensor (режим: %s). Перезапустите клиент.\n' "$mode"
