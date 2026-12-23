#!/usr/bin/env bash
# Opens Octopus from the official CachyOS ISO:
#
#   curl -fsSL https://github.com/raokz/octopus/releases/latest/download/install.sh | bash
#
# It checks, downloads, verifies and opens the program. It never touches a disk
# and installs nothing here. Everything is inside of a function that is called
# at the very end, so that a download cut halfway runs nothing.

VERSION=dev

fail() {
    printf '%s\n' "$@" >&2
    exit 1
}

download() {
    local said
    # the network may still be starting
    said=$(curl --fail --silent --show-error --location --proto "$protocols" \
        --retry 5 --retry-connrefused --retry-all-errors --max-time 120 \
        --output "$folder/$1" "$address/$1" 2>&1) ||
        fail 'No se pudo bajar Octopus. ¿Hay internet?' "$address/$1" "${said##*$'\n'}"
}

main() {
    set -euo pipefail
    local repository=https://github.com/raokz/octopus
    # both are only for the tests
    local root=${OCTOPUS_ROOT:-} base=${OCTOPUS_URL:-}
    local argument demo="" version folder address protocols='=https' code=0
    local run=(sudo)

    { : </dev/tty; } 2>/dev/null || fail 'Hace falta una terminal.'
    version=${OCTOPUS_VERSION:-$VERSION}
    version=${version#v}
    [ "$version" != dev ] ||
        fail 'Este es el código fuente. Para abrir Octopus:' \
            "curl -fsSL $repository/releases/latest/download/install.sh | bash"
    [ "$(uname -m)" = x86_64 ] || fail 'Octopus es solo para PC de 64 bits (x86-64).'
    for argument in "$@"; do
        [ "$argument" != --demo ] || demo=yes
    done
    if [ -z "$demo" ]; then
        [ -d "$root/run/archiso" ] ||
            fail 'Esto no parece la ISO de CachyOS. Octopus se usa desde ahí, para no tocar un sistema instalado. Para ver un ejemplo, agregá al final del comando: -s -- --demo'
        [ -d "$root/sys/firmware/efi" ] ||
            fail 'La PC arrancó en modo BIOS. Elegí la entrada UEFI del pendrive.'
    fi
    if [ -n "$demo" ] || [ "$EUID" -eq 0 ]; then
        run=()
    fi

    # Never "latest": the program has to be the one this script was made for.
    address=$repository/releases/download/v$version
    if [ -n "$base" ]; then
        address=$base/v$version
        protocols='=http,https'
    fi
    folder=$(mktemp -d /tmp/octopus.XXXXXX)
    # shellcheck disable=SC2064 # the name is known now
    trap "rm -r '$folder'" EXIT
    printf 'Bajando Octopus %s…\n' "$version"
    download SHA256SUMS
    download octopus
    (cd "$folder" && sha256sum --check --ignore-missing --status SHA256SUMS 2>/dev/null) ||
        fail 'La descarga llegó dañada. Probá de nuevo.'
    chmod +x "$folder/octopus"

    # The input of this script is the script itself.
    "${run[@]}" "$folder/octopus" "$@" </dev/tty || code=$?
    case $code in
        1 | 2 | 126 | 127) ;; # it did not get to open, and said why
        *)
            trap - EXIT
            printf 'Para volver a entrar: %s\n' "${run[*]:+sudo }$folder/octopus"
            ;;
    esac
    exit "$code"
}

{ main "$@"; }
