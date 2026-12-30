# Installation

Linux Legion Toolkit is built from source. This takes a few minutes and three steps: get the build
tools, install the toolkit, and install the `legion_laptop` driver if it is missing.

## What you need

- A distribution with systemd, polkit and D-Bus. Any desktop will do.
- Rust 1.89 or newer and a C compiler.
- For the app: PySide6 6.8 and Kirigami 6.13 or newer. The installer names what is missing.

| Distribution | State |
|---|---|
| Fedora 45, Debian 13, Ubuntu 26.10, Arch | Installer and app tried |
| openSUSE Tumbleweed | Installer tried, app only tried in a container |
| Ubuntu 26.04 | App only tried in a container, installer not tried |
| Ubuntu 24.04 | No app, its packages are too old. Service, automation and `llt` install |
| Linux Mint 22, Debian 12 | Same as Ubuntu 24.04, not tried |
| Fedora Atomic desktops, SteamOS | Not tried, see [read-only systems](#read-only-systems) |
| NixOS, and distributions without systemd | Not supported |

Except for Fedora with KDE Plasma, all of these were tried in virtual machines and containers without
Legion hardware.

## Install

1. Install the build tools.

   | Distribution | Command |
   |---|---|
   | Fedora | `sudo dnf install cargo gcc git` |
   | Arch, CachyOS, Manjaro | `sudo pacman -S --needed rust gcc git` |
   | openSUSE Tumbleweed | `sudo zypper install cargo gcc git` |
   | Ubuntu 26.04 or newer | `sudo apt install cargo gcc git` |
   | Debian 13, Ubuntu 24.04 and others with an older Rust | `sudo apt install rustup gcc git`, then `rustup default stable` |

   If none of these fits, [rustup.rs](https://rustup.rs) installs Rust in your home folder.

2. Download the source with `git clone` or as an archive, open a terminal in its folder and run:

   ```sh
   cargo build --release
   sudo data/install.sh
   ```

   At the end, the installer lists the packages the app still needs and the command that installs
   them.

3. Open "Linux Legion Toolkit" from the application menu, or run `llt-gui`.

## The legion_laptop driver

These need the driver `legion_laptop` from
[LenovoLegionLinux](https://github.com/johnfanv2/LenovoLegionLinux):

- GPU Working Mode
- Windows Key Lock and Touchpad Lock
- temperatures
- the fan curve

Everything else uses drivers that Linux already has. The app and `llt status` tell you if the driver
is missing or too old.

On Arch, install `lenovolegionlinux-dkms-git` from the AUR. Elsewhere, install the build tools first:

| Distribution | Command |
|---|---|
| Fedora | `sudo dnf install kernel-devel dkms openssl mokutil make gcc git` |
| Debian, Ubuntu | `sudo apt install linux-headers-$(uname -r) dkms openssl mokutil make gcc git` |
| openSUSE | `sudo zypper install kernel-default-devel dkms openssl mokutil make gcc git` |

Then install the driver. DKMS builds it again for each new kernel.

```sh
git clone https://github.com/johnfanv2/LenovoLegionLinux
cd LenovoLegionLinux/kernel_module
sudo make dkms
sudo modprobe legion_laptop
```

The package `lenovolegionlinux-dkms` of Debian and Ubuntu is version 0.0.20, which is too old for the
fan curve. These steps come from the driver's own instructions and were not tried on every
distribution.

### Secure Boot

With Secure Boot, Linux only loads drivers signed with a key you trust. Register the key of DKMS once:

1. Run `sudo mokutil --import /var/lib/dkms/mok.pub`. On Ubuntu, the file is
   `/var/lib/shim-signed/mok/MOK.der`.
2. Choose a password and restart.
3. In the blue screen, pick "Enroll MOK" and enter the password.

## Your desktop

The app follows light and dark mode and looks the same everywhere. Some desktops need a little help:

| Desktop | What to do |
|---|---|
| KDE Plasma, XFCE, MATE, Cinnamon, LXQt | Nothing |
| GNOME | For a tray icon, install the extension AppIndicator Support. Ubuntu has it already |
| Sway, i3 | Add `exec llt-agent --start` to the configuration |
| Hyprland | Add `exec-once = llt-agent --start` to the configuration |
| labwc and other compositors | Run `llt-agent --start` at login |

- `llt-agent --start` starts automation and macros. Desktops that start the programs in
  `/etc/xdg/autostart` do it by themselves.
- For Autorun in Sway, Hyprland and similar, also run `llt-gui --background` at login.
- A tray icon in Sway, Hyprland and similar needs a bar with a tray, for example Waybar.
- Without a tray, closing the window quits the app, unless Autorun started it. Then it keeps running
  for its notifications.

The app was tried on Plasma, GNOME, XFCE, MATE, Sway, labwc, Hyprland and openbox. On Cinnamon only
its window was checked, and on niri only that it runs.

## Read-only systems

- **Fedora Atomic desktops** keep `/usr/local` writable, so the installer should work. Build in a
  toolbox.
- **SteamOS**: run `sudo steamos-readonly disable` first, and install again after each system update.

## Update

Quit the app, then run this in the source folder. Your presets and actions are kept.

```sh
git pull
cargo build --release
sudo data/install.sh
```

## Remove

1. Switch to a power mode other than Custom, so the laptop gets Lenovo's fan curve back.
2. If you edited keyboard effects, use "Restore original" on the Lighting page for each profile.
3. Run:

   ```sh
   sudo data/install.sh uninstall
   ```

Two things stay until you delete them:

- `/var/lib/lltd` holds your presets and the backups of Lenovo's fan curve and keyboard effects.
- `~/.config/linux-legion-toolkit` holds your own settings, actions and macros.

## If something does not work

| Problem | Where to look |
|---|---|
| A setting is missing | `llt status` prints a warning for every setting that could not be read |
| A change fails | `journalctl -u lltd -e` |
| The service does not run | `systemctl status lltd` |
| Automation or macros | `journalctl --user -u llt-agent -e` |
| A keyboard is not used for macros | `journalctl -u llt-keys -e` |

On distributions with TuneD, such as Fedora, the CPU stops following the power mode after about 90
switches. This is a bug in TuneD 2.29. `sudo systemctl restart tuned tuned-ppd` helps until the next
time.
