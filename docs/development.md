# Development

How the project is built and the rules its code follows. Each part has its own notes:
[app](app.md), [automation](automation.md), [macros](macros.md) and [hardware](hardware.md).

## Parts

| Part | Location | Role |
|---|---|---|
| `llt-core` | `crates/llt-core` | Hardware access, models, feature logic |
| `lltd` | `crates/lltd` | Root service on the system D-Bus |
| `llt` | `crates/llt-cli` | Command line |
| `llt-gpu` | `crates/llt-gpu` | The only part that loads NVIDIA's NVML library |
| `llt-keys` | `crates/llt-keys` | Root service that listens to macro keys and plays macros, only while they are on |
| `llt-agent` | `crates/llt-agent` | Automation and macros, runs as the user on the session D-Bus |
| `llt-gui` | `gui` | Unprivileged Qt/Kirigami app, talks to `lltd` |

## Build and test

```sh
cargo test
cd gui && QT_QPA_PLATFORM=offscreen python3 -m unittest
cargo run --bin llt -- status
cargo run --bin lltd -- --session   # service on the session bus, no root
cargo run --bin llt-agent -- --session   # automation that uses that service
python3 gui/main.py --session       # app using that service
```

The packages of the app for each distribution are in `gui/requirements.py`. It sends
notifications with `notify-send` from `libnotify`; PySide6 cannot send the unsigned number
that replaces an earlier one. Without `notify-send` the tray icon shows them, unreplaced.

The session bus service is read-only and has no lighting access, because polkit
identifies callers by their system bus name. For everything else, install it:

```sh
cargo build --release
sudo data/install.sh             # sudo data/install.sh uninstall
llt feature set power-mode quiet
```

The logged-in user may change settings without a password; anyone else needs an
administrator's. The rule is in `data/io.github.LinuxLegionToolkit.policy`.

The Rust tests need `dbus-daemon` and must not run as root. The app tests need PySide6 and Kirigami.
Before sending a change, also run `cargo fmt --check`
and `cargo clippy --all-targets`.

## AppImage

```sh
packaging/appimage/build.sh      # needs podman, writes to target/appimage
```

- Everything is built in Debian 12, because its glibc 2.36 is the oldest one supported. Qt comes from
  Qt's own builds, the KDE libraries are compiled for exactly that version. `QT_VERSION` in the
  `Containerfile` must be the version of PySide6 too, because Kirigami uses private parts of Qt.
- `frameworks.sha256` holds the checksums of the KDE sources. Replace it when `KDE_VERSION` changes.
- `assemble.sh` leaves out the parts of Qt that nothing in the app links to.
- The files inside are laid out like this repository, so `data/install.sh services` works from there.
- Debian 12 has a polkit that only reads `/usr/share/polkit-1`, so there the installer also puts the
  permission rule in that folder.
- Root cannot read the mounted file of another user. The app therefore sends the services as an archive
  to `pkexec`, which unpacks them in a folder only root can change and runs the installer.

## Rules

- Prefer in-kernel drivers (`platform_profile`, `lenovo-wmi-*`, `ideapad_laptop`).
  Use `legion_laptop` from
  [LenovoLegionLinux](https://github.com/johnfanv2/LenovoLegionLinux) only for
  what they lack.
- Feature names and values match LLT's CLI.
- Report unexpected firmware values; never guess.
- Code has no comments. Anything a reader must know goes in this folder.
- Rules about what may be changed live in `llt-core` (`Choice::blocked`), so the
  service, CLI and app always agree.
- Fan curves hold level indexes from 1 to 10, as in LLT. The `legion_laptop` source
  links writing percentages on EC `0x5508` to thermal shutdowns, so `llt-core` only
  touches a curve when the driver reports the unit `level`, never goes below LLT's
  minimum (`1 1 1 1 1 1 1 1 3 5`) and refuses a curve that slows down with heat.
- **Never turn `fan_fullspeed` on.** A wrong write left fans stuck until reboot.
  Applying a preset turns it off, as LLT does: the flag can already be on, and then
  the fans ignore the curve and run flat out as soon as custom mode starts. It is
  cleared before anything else, because the fans need about a minute to slow down.

## What is supported

- Read: power mode, battery mode, hybrid mode, always-on USB, instant boot, flip to start,
  over drive, Fn lock, Windows key lock, touchpad lock, camera, lid logo and port lights, custom mode
  limits, fans, temperatures, battery.
- Change: power mode, battery mode, always-on USB, instant boot, flip to start, over drive,
  Fn lock, Windows key lock, touchpad lock, camera, lid logo and port lights, and GPU mode between Hybrid
  and dGPU (after a restart).
- Custom mode (LLT's `godmode`): presets with power limits, temperature limits and
  a fan curve.

As in LLT, `performance`, `extreme` and `godmode` need the power adapter, and BIOS families
that mishandle a direct mode switch go through an intermediate mode.

- Keyboard lighting (Spectrum): brightness, profiles and effects, for keyboards lit per key, with
  24 zones and with one zone. Aurora Sync is hidden, because it needs a picture of the screen.
  Any HID interface of vendor `048D` with a 960-byte feature report 7 is a
  candidate; the first one that answers the compatibility query is used.
- Keyboard lighting with 4 zones: LLT's four presets and Off. White backlight: two or three levels.
- Only the per-key keyboard of the 83KY has been tested. All other keyboards and the audio effects
  are only tested against the bytes LLT sends, the white backlight only against fake folders.
- NVIDIA GPU: state, readings, programs, and clock offsets. Changing offsets has only been
  tested against a fake driver.
- App: dashboard, custom mode, discrete GPU, lighting, battery, automation, macro and settings,
  a tray icon and notifications.

Known difference: LLT has three always-on USB states, `ideapad_laptop` only
exposes off and on.

Hybrid-iGPU and Hybrid-Auto are blocked on purpose. The firmware sends an eject
request for the GPU, at once if it is asleep (`HTPL` in the DSDT), and the kernel then
removes it even while programs have it open. Hybrid already lets it reach D3cold.
The mux (`gsync`) is a BIOS setting: it reads back the old value until the restart, so
`lltd` notes the request with the boot ID in `/var/lib/lltd/gpu-mode.json`.

Flip To Start, Over Drive and Instant Boot have only been tested against fake folders, and the
low wattage warning without such a charger.

Not ported from LLT's GPU window: voltage cap and lock, P-state lock and restarting the GPU.
