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

- Only use drivers of the kernel (`platform_profile`, `lenovo-wmi-*`, `ideapad_laptop`, `coretemp`,
  `k10temp`). Nothing may need a driver that users have to install.
- Feature names and values match LLT's CLI.
- Report unexpected firmware values; never guess.
- Code has no comments. Anything a reader must know goes in this folder.
- Rules about what may be changed live in `llt-core` (`Choice::blocked`), so the
  service, CLI and app always agree.
- **Never write to the fans.** The firmware controls them. A wrong write once left them stuck until the
  next restart.

## What is supported

- Read: power mode, battery mode, always-on USB, flip to start, Fn lock, touchpad lock, camera, custom
  mode limits, fan speeds, temperatures of CPU, RAM and SSDs, battery.
- Change: power mode, battery mode, always-on USB, flip to start, Fn lock, touchpad lock, camera.
- Custom mode (LLT's `godmode`): presets with power limits and temperature limits.

As in LLT, `performance`, `extreme` and `godmode` need the power adapter, and BIOS families
that mishandle a direct mode switch go through an intermediate mode.

- Keyboard lighting (Spectrum): brightness, profiles, effects and the logo on the lid, for keyboards
  lit per key, with 24 zones and with one zone. Aurora Sync is hidden, because it needs a picture of
  the screen. Any HID interface of vendor `048D` with a 960-byte feature report 7 is a
  candidate; the first one that answers the compatibility query is used.
- Keyboard lighting with 4 zones: LLT's four presets and Off. White backlight: two or three levels.
- Only the per-key keyboard of the 83KY has been tested. All other keyboards and the audio effects
  are only tested against the bytes LLT sends, the white backlight only against fake folders.
- NVIDIA GPU: state, readings, programs, and clock offsets. Changing offsets has only been
  tested against a fake driver.
- Flip To Start and Touchpad Lock were switched on the 83KY and read back. Whether the firmware follows
  Flip To Start is not confirmed. The logo on the lid is untested, because the 83KY has none.
- App: dashboard, custom mode, discrete GPU, lighting, battery, automation, macro and settings,
  a tray icon and notifications.

Known difference: LLT has three always-on USB states, `ideapad_laptop` only
exposes off and on.

Not supported anymore, because it was done with a driver outside the kernel: fan curves, GPU Working
Mode, Windows Key Lock, Instant Boot, Over Drive, port lights and the warning about weak chargers.
Up to 0.1.1 they used `legion_laptop`. `retired.rs` in `llt-agent` keeps the names of the removed
triggers and steps, because one unknown name would make the whole file with the user's actions
unreadable. They never start or change anything, and the app does not offer them for new ones.

Not ported from LLT's GPU window: voltage cap and lock, P-state lock and restarting the GPU.
