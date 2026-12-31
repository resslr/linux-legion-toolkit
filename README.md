<div align="center">
  <img src="data/io.github.LinuxLegionToolkit.svg" width="128" alt="">
  <h1>Linux Legion Toolkit</h1>
  <p>Power modes, power limits, keyboard lighting, automation and macros<br>for Lenovo Legion laptops on Linux.</p>
</div>

![The dashboard with power mode, battery mode, input and display settings](docs/images/dashboard.png)

> [!WARNING]
> This is a beta. It has only been tested on one laptop, a **Legion 7 16IAX10 (83KY)**. It changes
> power limits, so watch your temperatures at first, above all on another model.

## What it does

- **Power Mode**: Quiet, Balance, Performance, Extreme and Custom, in step with Fn+Q.
- **Custom Mode**: presets with power limits and temperature limits, within the ranges of Lenovo's
  firmware. The fans stay under the firmware's control.
- **Battery**: Conservation and Rapid Charge, health and power use.
- **Lighting**: brightness, profiles and effects for each key, color zones, the logo on the lid and
  white backlights.
- **Discrete GPU**: what keeps the NVIDIA GPU awake, and overclocking.
- **Automation**: actions that run by themselves, for example Quiet when you unplug the charger.
- **Macro**: number pad keys that play recorded keys, clicks and pointer movements.
- **Keyboard, touchpad and startup**: Fn Lock, Touchpad Lock, Always on USB and Flip To Start.
- **Display**: refresh rate, resolution, scaling and HDR, and turning the displays off.
- **Special keys**: the star key and other extra keys can start your actions.
- **Camera**: disconnect the built-in camera, by hand or with an action.
- **Tray icon and command line**: change modes without opening the window, or with `llt`.

It only uses drivers that are part of Linux and hides settings that your laptop does not support.

| | |
|---|---|
| ![Custom Mode with its limits](docs/images/custom-mode.png) | ![A keyboard with one color for each key](docs/images/lighting.png) |
| ![Actions that run when something changes](docs/images/automation.png) | ![The dashboard in light mode](docs/images/dashboard-light.png) |

## Supported laptops

| Laptop | State |
|---|---|
| Legion 7 16IAX10 (83KY) | Tested |
| Other Legion laptops | Not tested. What works depends on the laptop and its kernel |

Even on the tested laptop, overclocking and Flip To Start have not been confirmed yet. Keyboards with
4 zones and white backlights have only been tested without the hardware.

If you try another model, open Settings in the app and choose "Create report". It helps to add your
model to this list.

## Install

You need a 64-bit Intel or AMD laptop and a distribution with systemd.

The AppImage is the easiest way and also runs on older distributions:

1. Download `linux-legion-toolkit-<version>-x86_64.AppImage` from the [releases](https://github.com/resslr/linux-legion-toolkit/releases).
2. Allow it to run with `chmod +x`, then open it.
3. Choose "Install services" and enter an administrator's password.

Or install the app with the packages of your distribution:

1. Download `linux-legion-toolkit-<version>-x86_64.tar.gz` from the [releases](https://github.com/resslr/linux-legion-toolkit/releases).
2. Unpack it, open a terminal in its folder and run `sudo data/install.sh`.
3. Open "Linux Legion Toolkit" from the application menu.

The [installation guide](docs/install.md) also covers building from source, and how to update and
remove the toolkit.

It works on KDE Plasma, GNOME, XFCE, MATE, Sway, Hyprland, labwc and others, on Wayland and X11. The
app needs newer packages than Ubuntu 24.04, Linux Mint 22 and Debian 12 have, so use the AppImage there.

## Command line

```sh
llt status                          # everything about this laptop
llt feature set power-mode quiet    # change a setting
llt custom --help                   # Custom Mode presets
llt automation export > rules.json  # save your actions
```

## Safety and privacy

- The app runs without special rights. A small root service makes the changes, and only the user at
  the laptop may ask it to without a password.
- It never controls the fans. Lenovo's firmware does, also in Custom Mode.
- Changes are read back wherever the hardware allows it, and you are told if one did not work.
- Macros ask for your password when you record something new, and never read your other typing.
- No accounts, no telemetry, and it never connects to the internet by itself.

## Help and contribute

- [Installation and troubleshooting](docs/install.md)
- [How to contribute](CONTRIBUTING.md)
- [How it works inside](docs/development.md)

## License and credits

Copyright © 2026 resslr. Linux Legion Toolkit is free software under the
[GNU General Public License, version 3](LICENSE), without any warranty.

It is the Linux version of
[Lenovo Legion Toolkit](https://github.com/LenovoLegionToolkit-Team/LenovoLegionToolkit) for Windows,
made with the permission of its team. Tux was drawn by Larry Ewing with The GIMP. [NOTICE](NOTICE) has the details.

This project is not affiliated with Lenovo. Lenovo and Legion are trademarks of Lenovo.
