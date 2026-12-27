#!/bin/bash
# Build into a fresh directory. No installation, global overrides or downloads.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
: "${TARBALLS:?Directory of upstream .tar.xz releases}" "${OUT:?New build directory}"
mkdir "$OUT"
out=$(realpath "$OUT")
mkdir "$out/lib"
export CFLAGS="${CFLAGS:--O2}"
build_library() {
    local src=$1 series=$2 name=$3
    shift 3
    tar -xJf "$TARBALLS/$src.tar.xz" -C "$out"
    for patchfile in "$root/patches/$series/"*.patch; do
        patch -d "$out/$src" -Np1 -i "$patchfile"
    done
    meson setup "$out/$series-build" "$out/$src" --prefix=/usr --buildtype=plain \
        --wrap-mode=nofallback -Ddefault_library=shared "$@"
    ninja -C "$out/$series-build" -j"${JOBS:-4}" "$name"
    ln -s "$out/$series-build/$name" "$out/lib/$(basename "${name%.*.*}")"
}
build_library freetype-2.15.0 freetype2 libfreetype.so.6.20.7 \
    -Derror_strings=true -Dharfbuzz=dynamic -Dhvf=disabled
build_library cairo-1.18.6 cairo src/libcairo.so.2.11806.6 \
    -Ddwrite=disabled -Dgtk_doc=false -Dspectre=disabled -Dsymbol-lookup=disabled -Dtests=disabled
CFLAGS="$CFLAGS -DG_DISABLE_CAST_CHECKS" build_library gtk-4.24.2 gtk4 gtk/libgtk-4.so.1.2400.2 \
    -Ddocumentation=false -Dman-pages=false -Dbuild-demos=false -Dbuild-examples=false \
    -Dbuild-tests=false -Dbuild-testsuite=false -Dintrospection=disabled -Dvulkan=enabled
