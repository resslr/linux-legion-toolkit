#!/bin/sh
set -eu
name=io.github.LinuxLegionToolkit
root=/AppDir
packages=$root/python/lib/python3.13/site-packages
pyside=$packages/PySide6
qt=$pyside/Qt

mkdir -p "$root/target/release" "$root/share/icons" "$root/gui/qml" "$root/gui/config"
for program in llt lltd llt-gpu llt-keys llt-agent; do
    install -m755 "/build/services/$program" "$root/target/release/$program"
done
cp -r /build/data "$root/data"
for module in /build/gui/*.py; do
    case $module in */test_*) ;; *) install -m644 -t "$root/gui" "$module" ;; esac
done
install -m644 -t "$root/gui/qml" /build/gui/qml/*
install -m644 -t "$root/gui/config" /build/gui/config/*
install -m755 /build/packaging/appimage/AppRun "$root/AppRun"
sed 's/^Exec=.*/Exec=AppRun/' "/build/data/$name.desktop" > "$root/$name.desktop"
cp "/build/data/$name.svg" "$root/$name.svg"
ln -s "$name.svg" "$root/.DirIcon"

mkdir -p "$root/licenses"
cp /build/LICENSE /build/NOTICE "$root/licenses/"
cp -r /opt/kde/licenses/. "$root/licenses/"
cp "$root/python/lib/python3.13/LICENSE.txt" "$root/licenses/python.txt"
mkdir -p "$root/licenses/qt"
cp /usr/share/common-licenses/LGPL-3 /usr/share/common-licenses/GPL-3 "$root/licenses/qt/"
for package in libxcb-cursor0 libxcb-icccm4 libxcb-image0 libxcb-keysyms1 libxcb-render-util0 \
    libxcb-util1 libxcb-xkb1 libxkbcommon0 libxkbcommon-x11-0 libglib2.0-0; do
    cp "/usr/share/doc/$package/copyright" "$root/licenses/$package.txt"
done

cp -r /opt/kde/share/icons/breeze "$root/share/icons/breeze"
cp -r /opt/kde/qml/org "$qt/qml/"
mkdir -p "$qt/plugins/kf6"
cp -r /opt/kde/lib/plugins/kf6/kirigami "$qt/plugins/kf6/"
for library in /opt/kde/lib/libK*.so.6 /opt/kde/lib/libKirigami*.so.6; do
    cp -L "$library" "$qt/lib/"
done
for library in xcb-cursor xcb-icccm xcb-image xcb-keysyms xcb-render-util xcb-util xcb-xkb xkbcommon xkbcommon-x11; do
    cp -L /usr/lib/x86_64-linux-gnu/lib$library.so.[0-9] "$qt/lib/"
done
cp -L /usr/lib/x86_64-linux-gnu/libgthread-2.0.so.0 "$qt/lib/"

cd "$pyside"
rm -rf doc examples glue include support scripts typesystems qmlls qmlformat qmllint svgtoqml \
    assistant* designer* linguist* lupdate lrelease lconvert rcc uic qsb balsam* \
    qmlcachegen qmlimportscanner qmltyperegistrar qtpy2cpp* metaobjectdump* project* ./*.pyi
for module in Qt*.abi3.so; do
    case $module in
    QtCore.* | QtDBus.* | QtGui.* | QtNetwork.* | QtOpenGL.* | QtQml.* | QtQuick.* | QtQuickControls2.* | QtWidgets.*) ;;
    *) rm "$module" ;;
    esac
done
rm -rf Qt/libexec Qt/metatypes Qt/translations Qt/resources
cd "$qt/plugins"
rm -rf designer egldeviceintegrations generic printsupport qmltooling sqldrivers \
    vectorimageformats wayland-graphics-integration-server networkinformation tls
cd platforms
rm -f libqeglfs.so libqlinuxfb.so libqminimal.so libqminimalegl.so libqvkkhrdisplay.so libqvnc.so
rm -f ../platformthemes/libqgtk3.so ../imageformats/libqpdf.so \
    ../platforminputcontexts/libqtvirtualkeyboardplugin.so
cd "$qt/qml"
rm -rf QtTest QtWayland
keep() {
    folder=$1
    shift
    for entry in "$folder"/*/; do
        case " $* " in *" $(basename "$entry") "*) ;; *) rm -rf "$entry" ;; esac
    done
}
keep Qt/labs folderlistmodel
keep QtQml Models WorkerScript
keep QtQuick Controls Dialogs Effects Layouts Shapes Templates Window
keep QtQuick/Controls Basic Fusion impl
cd "$root/python"
rm -rf include share lib/pkgconfig lib/tcl* lib/tk* lib/itcl* lib/thread* lib/libtcl* lib/libtk*
find bin -mindepth 1 ! -name python3 ! -name python3.13 -delete
cd lib/python3.13
rm -rf test idlelib ensurepip tkinter turtledemo pydoc_data lib2to3 config-* lib-dynload/_tkinter* site-packages/pip*

lib_from() {
    realpath --relative-to="$(dirname "$1")" "$qt/lib"
}
for file in "$qt"/lib/libK*.so.6 "$qt"/lib/libxcb-* "$qt"/lib/libxkbcommon*; do
    patchelf --remove-needed libOpenGL.so.0 --set-rpath "\$ORIGIN" "$file"
done
find "$qt/qml/org" "$qt/plugins/kf6" -name '*.so' | while read -r file; do
    patchelf --remove-needed libOpenGL.so.0 --set-rpath "\$ORIGIN/$(lib_from "$file")" "$file"
done

find "$pyside" "$packages/shiboken6" -name '*.so*' ! -path "$qt/lib/*" -type f -print0 \
    | xargs -0 ldd > /tmp/needed 2>/dev/null || true
awk -v folder="$root/" 'index($3, folder) == 1 {print $3}' /tmp/needed \
    | sort -u | xargs realpath | sort -u > /tmp/kept
for library in "$qt"/lib/*; do
    grep -qxF "$(realpath "$library")" /tmp/kept || rm -rf "$library"
done
find "$root" -name '*.qmltypes' -delete
find "$root" -type d -name __pycache__ -prune -exec rm -rf {} +
"$root/python/bin/python3" -m compileall -q --invalidation-mode unchecked-hash "$root/python/lib" "$root/gui"

find "$root" -type f \( -name '*.so*' -o -path '*/bin/python3*' \) -exec sh -c '
    for file; do
        ldd "$file" 2>&1 | grep "not found" | sed "s|^|$file:|"
    done' sh {} + > /tmp/missing
if [ -s /tmp/missing ]; then
    cat /tmp/missing >&2
    exit 1
fi
mksquashfs "$root" /tmp/root.squashfs -all-root -no-progress -quiet -comp zstd -Xcompression-level 19 -b 256K
mkdir -p /out
cat /build/runtime "/tmp/root.squashfs" > "/out/$1"
chmod 755 "/out/$1"
