#!/bin/sh
# Picks the binary of this platform and replaces itself with it. Called as `sh <this file>`.
# The message texts are copies of the message catalog; a test compares them.
# Variables are prefixed: one that the user exported would reach the binary with a changed value.

argani_command=$1
case $0 in
*/*) argani_folder=${0%/*} ;;
*) argani_folder=. ;;
esac

# A hook must never block the action of the CLI agent, so it fails in silence.
silent_in_hook() {
    [ "$argani_command" != hook ] || exit 0
}

# Writes prefix $1 and text $2 to stderr, with the placeholder $3 of the text replaced by $4.
say() {
    argani_text=$2
    [ -z "$3" ] || argani_text=${2%%"$3"*}$4${2#*"$3"}
    printf '%s%s\n' "$1" "$argani_text" >&2
}

# On macOS starting a process takes milliseconds, and `sh` is a bash that already names a platform
# like arm64-apple-darwin24. Any other value, or a macOS before 11, is left to one call of `uname`.
case $MACHTYPE in
arm64-apple-darwin[2-9][0-9] | x86_64-apple-darwin[2-9][0-9])
    argani_uname="Darwin ${MACHTYPE##*darwin} ${MACHTYPE%%-*}"
    ;;
*) argani_uname=$(uname -srm 2>/dev/null) ;;
esac
argani_system=${argani_uname:+${argani_uname%% *} ${argani_uname##* }}
case $argani_system in
'Linux x86_64') argani_target=x86_64-unknown-linux-musl ;;
'Linux aarch64' | 'Linux arm64') argani_target=aarch64-unknown-linux-musl ;;
'Darwin x86_64') argani_target=x86_64-apple-darwin ;;
'Darwin arm64') argani_target=aarch64-apple-darwin ;;
*)
    silent_in_hook
    argani_supported='Linux x86_64, Linux aarch64, macOS x86_64, macOS aarch64'
    say 'Galat: ' 'Argani belum mendukung platform {platform}.' '{platform}' "$argani_system"
    say 'Langkah berikut: ' 'Platform yang didukung: {supported}. Pakai Argani di salah satunya.' '{supported}' "$argani_supported"
    say 'Error: ' 'Argani does not support the platform {platform} yet.' '{platform}' "$argani_system"
    say 'Next step: ' 'Supported platforms: {supported}. Use Argani on one of them.' '{supported}' "$argani_supported"
    exit 3
    ;;
esac

# Darwin 20 is macOS 11. A release that is not a number is taken as new enough.
case $argani_system in
Darwin*)
    argani_release=${argani_uname#* }
    argani_release=${argani_release% *}
    argani_major=${argani_release%%.*}
    case $argani_major in
    '' | *[!0-9]*) ;;
    *)
        if [ "$argani_major" -lt 20 ]; then
            silent_in_hook
            say 'Galat: ' 'Argani membutuhkan macOS 11 atau lebih baru; mesin ini memakai Darwin {found}.' '{found}' "$argani_release"
            say 'Langkah berikut: ' 'Perbarui macOS ke versi 11 atau lebih baru, lalu jalankan perintah Argani lagi.'
            say 'Error: ' 'Argani needs macOS 11 or later; this machine runs Darwin {found}.' '{found}' "$argani_release"
            say 'Next step: ' 'Update macOS to version 11 or later, then run the Argani command again.'
            exit 3
        fi
        ;;
    esac
    ;;
esac

argani_binary=$argani_folder/$argani_target/argani
# Extracting the package may drop the executable bit.
if [ -f "$argani_binary" ] && [ ! -x "$argani_binary" ]; then
    chmod u+x "$argani_binary" 2>/dev/null
fi
if [ ! -f "$argani_binary" ] || [ ! -x "$argani_binary" ]; then
    silent_in_hook
    say 'Galat: ' 'Paket Argani tidak lengkap: {path} tidak ada atau tidak bisa dijalankan.' '{path}' "$argani_binary"
    say 'Langkah berikut: ' 'Pasang ulang plugin: claude plugin uninstall argani@argani, lalu claude plugin install argani@argani.'
    say 'Error: ' 'The Argani package is incomplete: {path} is missing or cannot be run.' '{path}' "$argani_binary"
    say 'Next step: ' 'Reinstall the plugin: claude plugin uninstall argani@argani, then claude plugin install argani@argani.'
    exit 3
fi

exec "$argani_binary" "$@"
