#!/usr/bin/env bash
# Checks nix/bundle-hook.sh without a Nix build. A real ELF plugin library goes through a
# mock stdenv fixupPhase (same runHook order as nixpkgs): the bundle must hold the library
# as the last fixup hook left it, nix-support/runtime-dependencies must name the store
# paths its RUNPATH names and resolves to, and nothing else may stay in $out. Refusals,
# PE and Mach-O resolution run on fixtures and mock tools. Needs a C++ compiler,
# patchelf, strip and python3.
set -euo pipefail

nix_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source_dir=$(dirname "$nix_dir")
export hook="$nix_dir/bundle-hook.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export NIX_STORE="$work/store"
CXX=${CXX:-c++}

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

# Runs a command that must fail with a message containing $1.
expect_failure() {
    local message="$1"
    shift
    if (set -euo pipefail; "$@") > /dev/null 2> "$work/stderr"; then
        fail "expected failure: $*"
    fi
    grep -q -F -e "$message" "$work/stderr" || fail "expected '$message' from $*, got: $(cat "$work/stderr")"
    echo "refused as expected: $(tail -n 1 "$work/stderr")"
}

# Runs one roots helper as packRecklessBundle does: in a command substitution behind
# `|| exit 1`, where errexit does not apply inside the helper.
roots() {
    bash -c 'set -euo pipefail; source "$1"; roots=$("$2" "$3") || exit 1; printf "%s\n" "$roots"' \
        _ "$hook" "$@"
}

mock_tool() {
    mkdir -p "$(dirname "$1")"
    printf '#!/bin/sh\n%s\n' "$2" > "$1"
    chmod +x "$1"
}

# One Qt plugin metadata note (header 1, Qt 6.6, CBOR {2: IID}), a libstdc++ and a libc use.
cat > "$work/fixture.cpp" <<'EOF'
#include <stdexcept>
#include <unistd.h>
struct Note {
    unsigned name_size, desc_size, type;
    char name[12];
    unsigned char desc[32];
};
extern "C" __attribute__((used, section(".note.qt.metadata"), aligned(4))) const Note qt_metadata = {
    12, 32, 0x74510001, "qt-project!",
    {1, 6, 6, 0, 0xa1, 0x02, 0x78, 0x18, 'd', 'e', 'v', '.', 'r', 'e', 'c', 'k', 'l', 'e', 's', 's', '.',
     'I', 'P', 'l', 'u', 'g', 'i', 'n', '/', '1', '.', '0'}};
extern "C" void fixture_fail() { throw std::runtime_error("fixture"); }
extern "C" int fixture_pid() { return getpid(); }
EOF
"$CXX" -shared -fPIC -o "$work/probe.so" "$work/fixture.cpp"

# A fake store holding the runtime libraries the fixture needs, as the linker would
# reference them, plus an unused dependency and $out/lib for RPATH shrinking to remove.
# gcc-lib is a symlink join: its libraries live in another store path.
gcc_lib="$NIX_STORE/aaaaaaaa-gcc-lib/lib"
gcc_real="$NIX_STORE/iiiiiiii-gcc-real/lib"
glibc="$NIX_STORE/bbbbbbbb-glibc/lib"
unused="$NIX_STORE/cccccccc-unused/lib"
out="$NIX_STORE/dddddddd-fixture"
mkdir -p "$gcc_lib" "$gcc_real" "$glibc" "$unused" "$out/lib"
for needed in $(patchelf --print-needed "$work/probe.so"); do
    found=$("$CXX" -print-file-name="$needed")
    [ -e "$found" ] || found=$(ldconfig -p | sed -n "s|^\s*$needed (.*) => ||p" | head -n 1)
    [ -e "$found" ] || fail "cannot locate $needed"
    case "$needed" in
        libstdc++* | libgcc_s*)
            cp -L "$found" "$gcc_real/"
            ln -s "$gcc_real/$needed" "$gcc_lib/$needed"
            ;;
        *) cp -L "$found" "$glibc/" ;;
    esac
done
"$CXX" -shared -fPIC -g -Wl,--enable-new-dtags,-rpath,"$unused:$gcc_lib:$glibc:$out/lib" \
    -o "$out/lib/libfixture.so" "$work/fixture.cpp"

cat > "$work/fixture.json" <<'EOF'
{"id": "fixture", "name": "Fixture", "version": "1.0.0", "description": "Fixture plugin",
 "author": "Fixture", "capabilities": ["feed"]}
EOF
printf 'hello = Hello\n' > "$work/reckless_en.lang"

export out version=1.0.0
export bundleName=fixture.reckless bundleLibrary=libfixture.so bundleStage=lib
export bundleTargetOs=linux bundleScript="$source_dir/scripts/bundle.py"
export bundleMetadata="$work/fixture.json" bundleTranslations="$work/reckless_en.lang"
export bundleIid=dev.reckless.IPlugin/1.0 bundleQtVersion=6.6
export bundleHostQt="$NIX_STORE/qqqqqqqq-qt6-static-combined-6.6.3"

# The nixpkgs stdenv hook machinery (setup.sh runHook, _callImplicitHook, fixupPhase).
_eval() {
    if declare -F "$1" > /dev/null 2>&1; then "$@"; else eval "$1"; fi
}
_callImplicitHook() {
    local def="$1" hookName="$2"
    if declare -F "$hookName" > /dev/null; then
        "$hookName"
    elif [ -n "${!hookName:-}" ]; then
        eval "${!hookName}"
    else
        return "$def"
    fi
}
runHook() {
    local hookName="$1" hooksSlice="${1%Hook}Hooks[@]" hook
    shift
    for hook in "_callImplicitHook 0 $hookName" ${!hooksSlice+"${!hooksSlice}"}; do
        _eval "$hook" "$@"
    done
}
fixupPhase() {
    runHook preFixup
    prefix="$out" runHook fixupOutput
    runHook postFixup
}

# Hooks the stdenv and setup hooks register before any phase runs.
declare -a fixupOutputHooks=() postFixupHooks=()
fixupOutputHooks+=('find "$prefix/lib" -type f -exec strip -S {} +')
fixupOutputHooks+=('find "$prefix/lib" -type f -exec patchelf --shrink-rpath {} \;')
mockAutoPatchelf() {
    patchelf --set-soname libfixture-autopatchelf.so "$out/lib/libfixture.so"
}
postFixupHooks+=(mockAutoPatchelf)
postFixup='patchelf --set-soname libfixture-postfixup.so "$out/lib/libfixture.so"'
preFixup="source $hook"

fixupPhase

[ "${postFixupHooks[-1]}" = packRecklessBundle ] || fail "packRecklessBundle is not the last postFixupHooks entry"
contents=$(cd "$out" && find . -mindepth 1 | LC_ALL=C sort)
[ "$contents" = "$(printf '%s\n' ./fixture.reckless ./nix-support ./nix-support/runtime-dependencies)" ] \
    || fail "unexpected output files: $contents"
expected_roots=$(printf '%s\n' "$NIX_STORE/aaaaaaaa-gcc-lib" "$NIX_STORE/bbbbbbbb-glibc" \
    "$NIX_STORE/iiiiiiii-gcc-real")
[ "$(cat "$out/nix-support/runtime-dependencies")" = "$expected_roots" ] \
    || fail "runtime dependencies: $(cat "$out/nix-support/runtime-dependencies")"

python3 -I - "$out/fixture.reckless" "$work/payload.so" <<'EOF'
import json, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as bundle:
    assert bundle.namelist() == ["manifest.json", "payload/libfixture.so", "i18n/reckless_en.lang"], bundle.namelist()
    manifest = json.loads(bundle.read("manifest.json"))
    assert manifest["entry"]["compatibility"]["iid"] == "dev.reckless.IPlugin/1.0", manifest
    assert (manifest["entry"]["compatibility"]["qt_major"], manifest["entry"]["compatibility"]["qt_minor"]) == (6, 6)
    assert manifest["translations"] == ["i18n/reckless_en.lang"], manifest
    open(sys.argv[2], "wb").write(bundle.read("payload/libfixture.so"))
EOF
[ "$(patchelf --print-soname "$work/payload.so")" = libfixture-autopatchelf.so ] \
    || fail "the bundle was packed before the last postFixupHooks entry"
[ "$(patchelf --print-rpath "$work/payload.so")" = "$gcc_lib:$glibc" ] \
    || fail "the bundle was packed before RPATH shrinking: $(patchelf --print-rpath "$work/payload.so")"
if grep -q -a debug_info "$work/payload.so"; then fail "the bundle was packed before stripping"; fi
echo "linux fixup and pack: ok"

# Pack refusals on a fresh output: wrong native format, a host Qt store path.
pack_refused() {
    local refused="$NIX_STORE/rrrrrrrr-refused"
    rm -rf "$refused"
    mkdir -p "$refused/lib"
    cp "$1" "$refused/lib/libfixture.so"
    expect_failure "$2" bash -c 'set -euo pipefail; out="$2"; source "$1"; packRecklessBundle' _ "$hook" "$refused"
    if [ -e "$refused/fixture.reckless" ] || [ ! -f "$refused/lib/libfixture.so" ]; then
        fail "a refused library was packed"
    fi
}
printf 'not a library\n' > "$work/text.so"
pack_refused "$work/text.so" "is not a linux library"
{ cat "$work/payload.so"; printf '%s/include' "$bundleHostQt"; } > "$work/hostqt.so"
pack_refused "$work/hostqt.so" "references the host Qt"

# ELF refusals: an unresolved DT_NEEDED, a RUNPATH entry that is not a store dependency,
# an own Qt library, a failing patchelf and an empty DT_NEEDED list.
cp "$work/payload.so" "$work/refused.so"
patchelf --set-rpath "$gcc_lib" "$work/refused.so"
expect_failure 'no RUNPATH entry' roots recklessElfRoots "$work/refused.so"
patchelf --set-rpath "\$ORIGIN:$gcc_lib:$glibc" "$work/refused.so"
expect_failure 'is not a dependency store path' roots recklessElfRoots "$work/refused.so"
cp "$work/payload.so" "$work/qt.so"
patchelf --add-needed libQt6Core.so.6 "$work/qt.so"
expect_failure 'Qt comes from the Reckless process' roots recklessElfRoots "$work/qt.so"
mock_tool "$work/failing/patchelf" 'exit 3'
expect_failure '--print-rpath' env PATH="$work/failing:$PATH" bash -c "$(declare -f roots); roots recklessElfRoots $work/payload.so"
mock_tool "$work/needed-failing/patchelf" "[ \"\$1\" = --print-rpath ] && exec $(command -v patchelf) \"\$@\"; exit 3"
expect_failure '--print-needed' env PATH="$work/needed-failing:$PATH" bash -c "$(declare -f roots); roots recklessElfRoots $work/payload.so"
mock_tool "$work/empty/patchelf" 'exit 0'
expect_failure 'has no DT_NEEDED entry' env PATH="$work/empty:$PATH" bash -c "$(declare -f roots); roots recklessElfRoots $work/payload.so"

# PE: providers are followed transitively and matched case-insensitively, the host and
# system DLLs are not roots, a build input DLL (LINK_DLL_FOLDERS) is a provider.
gcc_dlls="$NIX_STORE/eeeeeeee-gcc-lib/x86_64-w64-mingw32/lib"
mcf_dlls="$NIX_STORE/ffffffff-mcfgthread/bin"
pthread_dlls="$NIX_STORE/pppppppp-pthreads/bin"
mkdir -p "$gcc_dlls" "$mcf_dlls" "$pthread_dlls" "$work/nomingw"
printf '%s\n' reckless.exe LIBSTDC++-6.DLL Kernel32.dll WS2_32.dll api-ms-win-core-synch-l1-2-0.dll \
    pthreadGC2.dll > "$work/libplugin.dll"
printf '%s\n' libgcc_s_seh-1.dll KERNEL32.dll msvcrt.dll libmcfgthread-1.dll > "$gcc_dlls/libstdc++-6.dll"
printf '%s\n' KERNEL32.dll msvcrt.dll libmcfgthread-1.dll > "$gcc_dlls/libgcc_s_seh-1.dll"
printf '%s\n' KERNEL32.dll ntdll.dll > "$mcf_dlls/libmcfgthread-1.dll"
printf '%s\n' KERNEL32.dll msvcrt.dll > "$pthread_dlls/pthreadGC2.dll"
mock_tool "$work/objdump" 'sed "s/^/\tDLL Name: /" "$2"'
export OBJDUMP="$work/objdump" bundleDllProviders="$gcc_dlls $mcf_dlls"
export LINK_DLL_FOLDERS="$NIX_STORE/pppppppp-pthreads/lib:$pthread_dlls"
pe_roots=$(roots recklessPeRoots "$work/libplugin.dll" | LC_ALL=C sort -u)
[ "$pe_roots" = "$(printf '%s\n' "$NIX_STORE/eeeeeeee-gcc-lib" "$NIX_STORE/ffffffff-mcfgthread" \
    "$NIX_STORE/pppppppp-pthreads")" ] || fail "PE roots: $pe_roots"
echo "windows DLL providers: ok"

# PE refusals: a missing MinGW runtime, an unknown DLL, a Qt DLL, a failing objdump and an
# empty import list.
expect_failure 'imports LIBSTDC++-6.DLL' env bundleDllProviders="$work/nomingw" \
    bash -c "$(declare -f roots); roots recklessPeRoots $work/libplugin.dll"
printf '%s\n' KERNEL32.dll libssl-3-x64.dll > "$work/unknown.dll"
expect_failure 'imports libssl-3-x64.dll' roots recklessPeRoots "$work/unknown.dll"
printf '%s\n' KERNEL32.dll Qt6Core.dll > "$work/qt.dll"
expect_failure 'Qt comes from the Reckless process' roots recklessPeRoots "$work/qt.dll"
expect_failure ' -p ' env OBJDUMP="$work/failing/patchelf" bash -c "$(declare -f roots); roots recklessPeRoots $work/libplugin.dll"
: > "$work/empty.dll"
expect_failure 'has no DLL import' roots recklessPeRoots "$work/empty.dll"

# Mach-O: system libraries only, no store path, rpath or own Qt; tool failures refused.
macho_roots() {
    mock_tool "$work/llvm-objdump" "cat '$1'"
    bundleObjdump="$work/llvm-objdump" roots recklessMachORoots lib.dylib
}
load_command() {
    printf 'Load command %s\n          cmd %s\n      cmdsize 56\n         %s %s (offset 24)\n' "$@"
}
{
    load_command 3 LC_ID_DYLIB name @rpath/libplugin.dylib
    load_command 12 LC_LOAD_DYLIB name /usr/lib/libc++.1.dylib
    load_command 13 LC_LOAD_DYLIB name /System/Library/Frameworks/Security.framework/Versions/A/Security
} > "$work/system.txt"
[ -z "$(macho_roots "$work/system.txt")" ] || fail "Mach-O system libraries must not be store roots"
{ cat "$work/system.txt"; load_command 14 LC_LOAD_DYLIB name "$gcc_lib/libc++.1.dylib"; } > "$work/store.txt"
expect_failure 'is not a macOS system library' macho_roots "$work/store.txt"
{ cat "$work/system.txt"; load_command 15 LC_RPATH path @loader_path; } > "$work/rpath.txt"
expect_failure 'LC_RPATH:@loader_path' macho_roots "$work/rpath.txt"
{ cat "$work/system.txt"; load_command 16 LC_LOAD_DYLIB name @rpath/QtCore.framework/Versions/A/QtCore; } > "$work/qt.txt"
expect_failure 'Qt comes from the Reckless process' macho_roots "$work/qt.txt"
load_command 3 LC_ID_DYLIB name @rpath/libplugin.dylib > "$work/none.txt"
expect_failure 'loads no library' macho_roots "$work/none.txt"
mock_tool "$work/llvm-objdump-failing" 'exit 3'
expect_failure '--private-headers' env bundleObjdump="$work/llvm-objdump-failing" bash -c "$(declare -f roots); roots recklessMachORoots lib.dylib"
echo "macos system libraries: ok"
