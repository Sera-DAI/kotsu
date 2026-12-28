#!/bin/sh
# Kotsu installer for Linux (64-bit PC). No administrator, no Python.
#   curl -fsSL https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.sh | sh
# To update, run it again. To remove (your data stays):
#   curl -fsSL https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.sh | sh -s -- --remove
set -eu

# Everything is inside a function, so a download cut in the middle runs nothing.
main() {
    from="${KOTSU_FROM:-https://github.com/Sera-DAI/kotsu/releases/latest/download}"
    share="${XDG_DATA_HOME:-$HOME/.local/share}"
    bin="$HOME/.local/bin"
    program="$bin/kotsu"
    menu="$share/applications/kotsu.desktop"
    icon="$share/icons/hicolor/scalable/apps/kotsu.svg"

    # The old terminal version, installed by pipx, uses the same command.
    if [ -L "$program" ]; then
        echo "The old terminal version of Kotsu is installed. Remove it first:" >&2
        echo "  pipx uninstall kotsu-cli" >&2
        echo "Your data stays, and the new version uses it. Then run this again." >&2
        exit 1
    fi
    if [ "${1:-}" = "--remove" ]; then
        rm -f "$program" "$menu" "$icon"
        echo "Kotsu was removed. Your data stays in $share/kotsu."
        exit 0
    fi
    if [ "$(uname -s)-$(uname -m)" != "Linux-x86_64" ]; then
        echo "There is no Kotsu for this system yet: only Linux and Windows, 64-bit PC." >&2
        exit 1
    fi

    mkdir -p "$bin" "$(dirname "$menu")" "$(dirname "$icon")"
    # Next to its destination, so putting it in place is a single step.
    folder=$(mktemp -d "$bin/.kotsu-XXXXXX")
    trap 'rm -rf "$folder"' EXIT
    trap 'exit 1' INT TERM
    echo "Downloading Kotsu..."
    for file in kotsu-linux-x64 kotsu.svg SHA256SUMS; do
        curl -fsSL --retry 2 -o "$folder/$file" "$from/$file"
    done
    for file in kotsu-linux-x64 kotsu.svg; do
        if ! (cd "$folder" && grep " $file\$" SHA256SUMS | sha256sum -c - >/dev/null 2>&1); then
            echo "The download of $file is damaged. Nothing was installed: try again." >&2
            exit 1
        fi
    done
    chmod 755 "$folder/kotsu-linux-x64"
    version=$("$folder/kotsu-linux-x64" --version)
    mv -f "$folder/kotsu.svg" "$icon"
    mv -f "$folder/kotsu-linux-x64" "$program"
    cat > "$menu" <<END
[Desktop Entry]
Type=Application
Name=Kotsu
Comment=Personal finance, offline
Exec="$program"
Icon=kotsu
StartupWMClass=kotsu
Categories=Office;Finance;
END
    echo "Installed: $version. Open Kotsu from the menu."
    case ":$PATH:" in
        *":$bin:"*) echo "In the terminal: kotsu" ;;
    esac
}

main "$@"
