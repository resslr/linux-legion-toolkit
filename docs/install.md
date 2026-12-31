# Installation

Use the AppImage, install the ready-made release or build the toolkit from source. Then install the
`legion_laptop` driver if it is missing.

## What you need

- A distribution with systemd, polkit and D-Bus. Any desktop will do.
- For the AppImage and the ready-made release: a 64-bit Intel or AMD laptop and glibc 2.36 or newer, which every
  distribution below has.
- To build from source: Rust 1.89 or newer and a C compiler.
- For the app: PySide6 6.8 and Kirigami 6.13 or newer. The installer names what is missing. The
  AppImage brings its own.

| Distribution | State |
|---|---|
| Fedora 45, Debian 13, Ubuntu 26.10, Arch | Installer and app tried |
| openSUSE Tumbleweed | Installer tried, app only tried in a container |
| Ubuntu 26.04 | App only tried in a container, installer not tried |
| Ubuntu 24.04, Debian 12 | AppImage tried. Without it there is no app, because the packages are too old |
| Linux Mint 22 | Same as Ubuntu 24.04, not tried |
| Fedora Atomic desktops, SteamOS | Not tried, see [read-only systems](#read-only-systems) |
| NixOS, and distributions without systemd | Not supported |

Except for Fedora with KDE Plasma, all of these were tried in virtual machines and containers without
Legion hardware. On Fedora, Arch and openSUSE Tumbleweed, the window of the AppImage was also checked in
containers.

## Use the AppImage

The AppImage is one file with the app, everything it needs, and the services. It also runs on
distributions whose packages are too old for the app.

1. Download `linux-legion-toolkit-<version>-x86_64.AppImage` from the
   [releases](https://github.com/resslr/linux-legion-toolkit/releases) and put it where it can stay,
   for example in `~/Applications`.
2. Allow it to run, in the properties of the file or with:

   ```sh
   chmod +x linux-legion-toolkit-*-x86_64.AppImage
   ```

3. Open it and choose "Install services". This needs an administrator's password.

The services are copied to `/usr/local`, because they must run while the app is closed. The app itself
stays in the file.

- If no password dialog appears, run the file in a terminal with `sudo` and `--install-services`.
- If the file does not open at all, install `fuse3`, or run it with `--appimage-extract-and-run`.
- Autorun starts the file from where it is. If you move it, open it once so that Autorun finds it.
- The automation step that opens the app only works with an installed app, or while the app is running.

## Install the ready-made release

1. Download `linux-legion-toolkit-<version>-x86_64.tar.gz` and `SHA256SUMS` from the
   [releases](https://github.com/resslr/linux-legion-toolkit/releases).
2. Open a terminal in the download folder, check the file and unpack it:

   ```sh
   sha256sum -c SHA256SUMS
   tar -xf linux-legion-toolkit-*-x86_64.tar.gz
   cd linux-legion-toolkit-*/
   ```

3. Install it:

   ```sh
   sudo data/install.sh
   ```

   At the end, the installer lists the packages the app still needs and the command that installs
   them.

4. Open "Linux Legion Toolkit" from the application menu, or run `llt-gui`.

Keep the folder if you want to remove the toolkit with it later.

## Build from source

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

3. Install what the installer lists at the end, then open the app from the application menu.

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

Quit the app first. Your presets and actions are kept.

With the AppImage, replace the file and open it. If its services are newer, the app offers to install
them.

With a ready-made release, download the new one and install it the same way. If you built from source,
run this in the source folder:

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

   With the AppImage, use "Remove" under System services on the Settings page instead, or run the file
   with `sudo` and `--remove-services`. Do this before you delete it: the services stay otherwise.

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
