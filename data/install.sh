#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
name=io.github.LinuxLegionToolkit
bin=/usr/local/bin
share=/usr/local/share
app=$share/linux-legion-toolkit
unit=/etc/systemd/system/lltd.service
gpu_socket=/etc/systemd/system/lltd-gpu.socket
gpu_unit=/etc/systemd/system/lltd-gpu@.service
keys_unit=/etc/systemd/system/llt-keys.service
keys_activation=$share/dbus-1/system-services/$name.Keys.service
agent_unit=/etc/systemd/user/llt-agent.service
agent_start=/etc/xdg/autostart/llt-agent.desktop
agent_activation=$share/dbus-1/services/$name.Agent.service
bus_policy=/etc/dbus-1/system.d/$name.conf
activation=$share/dbus-1/system-services/$name.service
polkit=$share/polkit-1/actions/$name.policy
older_polkit=/usr/share/polkit-1/actions/$name.policy
launcher=$share/applications/$name.desktop
icon=$share/icons/hicolor/scalable/apps/$name.svg
replaced_curve=/var/lib/lltd/fan-curve-replaced.json

[ "$(id -u)" = 0 ] || { echo "run this with sudo" >&2; exit 1; }

needs() {
    command -v "$1" >/dev/null || { echo "$1 is missing, install $2 first" >&2; exit 1; }
}

check_system() {
    [ -d /run/systemd/system ] || { echo "this needs a system that was started with systemd" >&2; exit 1; }
    needs busctl systemd
    needs pkaction "polkit (polkitd on Debian and Ubuntu)"
    for folder in "$bin" "$share" /etc/systemd/system /etc/dbus-1/system.d; do
        mkdir -p "$folder" 2>/dev/null && [ -w "$folder" ] || {
            echo "nothing was installed, because $folder cannot be changed. docs/install.md tells what to do on read-only systems." >&2
            exit 1
        }
    done
}

check_fan_curve() {
    [ -e "$replaced_curve" ] || return 0
    echo "nothing was installed, because your own fan curve is still in use and this version cannot restore Lenovo's. Choose Quiet, Balance or Performance, then try again. If the driver legion_laptop is gone, delete $replaced_curve instead." >&2
    exit 1
}

reload() {
    systemctl daemon-reload
    busctl call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
}

caller=${SUDO_USER-}
[ -n "$caller" ] || [ -z "${PKEXEC_UID-}" ] || caller=$(id -nu "$PKEXEC_UID")

for_user() {
    [ -n "$caller" ] && [ "$caller" != root ] || return 0
    systemctl --user --machine="$caller@.host" "$@" || true
}

install_app() {
    rm -rf "$app"
    for module in gui/*.py; do
        case $module in gui/test_*) ;; *) install -Dm644 -t "$app" "$module" ;; esac
    done
    install -Dm644 -t "$app/qml" gui/qml/*
    install -Dm644 -t "$app/config" gui/config/*
    printf '#!/bin/sh\nexec /usr/bin/python3 -I %s/main.py "$@"\n' "$app" | install -Dm755 /dev/stdin "$bin/llt-gui"
    install -Dm644 "data/$name.desktop" "$launcher"
}

action=${1-install}
case $action in
install | services)
    check_system
    check_fan_curve
    for file in target/release/llt target/release/lltd target/release/llt-gpu target/release/llt-keys target/release/llt-agent; do
        [ -f "$file" ] || { echo "$file is missing, run: cargo build --release" >&2; exit 1; }
    done
    install -Dm755 target/release/llt "$bin/llt"
    install -Dm755 target/release/lltd "$bin/lltd"
    install -Dm755 target/release/llt-gpu "$bin/llt-gpu"
    sed "s|/usr/bin/lltd|$bin/lltd|" data/lltd.service | install -Dm644 /dev/stdin "$unit"
    sed "s|/usr/bin/llt-gpu|$bin/llt-gpu|" data/lltd-gpu@.service | install -Dm644 /dev/stdin "$gpu_unit"
    install -Dm644 data/lltd-gpu.socket "$gpu_socket"
    install -Dm755 target/release/llt-keys "$bin/llt-keys"
    sed "s|/usr/bin/llt-keys|$bin/llt-keys|" data/llt-keys.service | install -Dm644 /dev/stdin "$keys_unit"
    install -Dm644 "data/$name.Keys.service" "$keys_activation"
    install -Dm755 target/release/llt-agent "$bin/llt-agent"
    sed "s|/usr/bin/llt-agent|$bin/llt-agent|" data/llt-agent.service | install -Dm644 /dev/stdin "$agent_unit"
    sed "s|/usr/bin/llt-agent|$bin/llt-agent|" data/llt-agent.desktop | install -Dm644 /dev/stdin "$agent_start"
    install -Dm644 "data/$name.Agent.service" "$agent_activation"
    install -Dm644 "data/$name.conf" "$bus_policy"
    install -Dm644 "data/$name.service" "$activation"
    install -Dm644 "data/$name.policy" "$polkit"
    if [ -e "$older_polkit" ]; then
        install -m644 "data/$name.policy" "$older_polkit"
    fi
    install -Dm644 "data/$name.svg" "$icon"
    [ "$action" = services ] || install_app
    if command -v restorecon >/dev/null; then
        restorecon -Ri "$bin/llt" "$bin/lltd" "$bin/llt-gpu" "$bin/llt-keys" "$bin/llt-agent" "$bin/llt-gui" "$keys_unit" "$keys_activation" "$agent_unit" "$agent_start" "$agent_activation" "$app" "$unit" "$gpu_unit" "$gpu_socket" "$bus_policy" "$activation" "$polkit" "$older_polkit" "$launcher" "$icon"
    fi
    reload
    registered() { pkaction --action-id "$name.control" >/dev/null 2>&1 && pkaction --action-id "$name.type" >/dev/null 2>&1; }
    for verb in reload restart; do
        registered && break
        echo "$verb polkit so it finds the new permission rule"
        systemctl "$verb" polkit.service || true
    done
    if ! registered; then
        echo "this version of polkit needs its permission rule in /usr/share"
        install -Dm644 "data/$name.policy" "$older_polkit" || true
        systemctl restart polkit.service || true
    fi
    registered || { echo "polkit does not accept $polkit" >&2; exit 1; }
    systemctl enable lltd.service
    systemctl restart lltd-gpu.socket
    systemctl restart lltd.service
    systemctl stop llt-keys.service
    systemctl --global enable llt-agent.service
    for_user daemon-reload
    for_user restart llt-agent.service
    echo "installed, lltd is $(systemctl is-active lltd.service)"
    if [ "$action" = services ]; then
        exit 0
    elif [ -x /usr/bin/python3 ]; then
        /usr/bin/python3 -IB "$app/requirements.py" || true
    else
        echo "the app also needs python3" >&2
    fi
    ;;
uninstall)
    rm -f "$activation" "$keys_activation" "$agent_activation"
    busctl call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig || true
    systemctl disable --now lltd.service || true
    for_user stop llt-agent.service
    systemctl --global disable llt-agent.service || true
    systemctl stop llt-keys.service || true
    systemctl stop lltd-gpu.socket || true
    rm -f "$bin/llt" "$bin/lltd" "$bin/llt-gpu" "$bin/llt-keys" "$bin/llt-agent" "$bin/llt-gui" "$keys_unit" "$agent_unit" "$agent_start" "$unit" "$gpu_unit" "$gpu_socket" "$bus_policy" "$polkit" "$older_polkit" "$launcher" "$icon"
    rm -rf "$app" /var/lib/llt-keys /run/llt-keys
    reload
    for_user daemon-reload
    echo "uninstalled"
    if [ -d /var/lib/lltd ] && ! rmdir /var/lib/lltd 2>/dev/null; then
        echo "your presets are still in /var/lib/lltd, delete it if you do not need them"
    fi
    ;;
*)
    echo "usage: $0 [install|services|uninstall]" >&2
    exit 1
    ;;
esac
