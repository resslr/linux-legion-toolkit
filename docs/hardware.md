# Hardware

How `lltd` talks to the laptop, and what was learned about Lenovo's firmware and drivers.

## Custom Mode

- Custom mode presets are in `/var/lib/lltd/custom-mode.json`. The file appears with
  the first saved or applied preset; until then `lltd` leaves custom mode alone.
- Applying a preset switches to custom mode, writes the limits
  and reads everything back. "Save and apply" only saves what could be applied. If a step fails, `lltd` returns to the previous power
  mode, or to `balance` if custom mode was already on.
- `lltd` applies the selected preset when Fn+Q or another program turns custom mode
  on, and again 3 seconds after waking up, because the firmware forgets it.
- Presets of 0.1.1 and older can hold a `fan_curve`, which is ignored. Those versions wrote it with
  `legion_laptop`, and the firmware keeps the last curve in every power mode. While one is in use,
  `/var/lib/lltd/fan-curve-replaced.json` exists, and the installer stops: only the old service can
  give back Lenovo's curve.

## Power modes

- Quiet, Balance and Performance are set through `net.hadess.PowerProfiles` (TuneD on
  Fedora) and only written directly if that changed nothing. TuneD restores the old mode for
  a moment while it switches and ignores its own writes for 0.1 seconds, unless a program
  opens `platform_profile` meanwhile. Half of all direct changes jumped back because of
  this, so `lltd` also waits 0.3 seconds before it reads a change.
- TuneD 2.29 stops applying anything after about 90 switches, because it adds a device filter
  with each one and never removes it. `lltd` then writes the mode itself, so modes still work,
  but the CPU governor no longer follows until `sudo systemctl restart tuned tuned-ppd`.
- `/sys/firmware/acpi/platform_profile` refuses `custom`; `lltd` writes it to
  `/sys/class/platform-profile/*/profile`.

## Names

- LLT's names differ from the driver's: fan 1, 2 and 4 are the CPU, GPU and System Fan. JSON output
  keeps the driver's names and the limit IDs.
- The CPU temperature is the one of the whole processor: `Package id 0` of `coretemp` on Intel, `Tctl`
  of `k10temp` on AMD. The GPU's is on its own page, because reading it wakes the GPU.
- RAM is the warmest module that `spd5118` (DDR5) or `jc42` (DDR4) reports, SSD the first sensor of
  each `nvme` drive, in the order of `/dev/nvme*`. A reading is marked from 10 °C below the `crit` of
  its sensor, or from 95 °C if that is missing or implausible.

## Keyboard with a Spectrum backlight

- Before its first lighting edit, `lltd` saves all six profiles to
  `/var/lib/lltd/keyboard-lighting.json`. Without that backup it edits nothing.
  `llt lighting restore <profile>` writes the saved effects back.
- The keyboard can return the answer to an earlier query. An answer counts only if
  its operation, profile and key row match the question. Before checking a write,
  `lltd` asks an unrelated question so that an old answer cannot pass as the new state.
- Every lighting change is read back and reported as an error if it did not stick. Only keyboards
  with 4 zones cannot report anything, see below.
- `gui/qml/KeyboardLayouts.js` holds the key positions from LLT's Spectrum XAML
  controls: key code, x, y, width, height. `arrangement` in the lighting data says which lights
  surround the keys; `layoutOf` moves the keys and adds those lights.
- Which Spectrum keyboard it is follows LLT's lists of machine types in `lighting/family.rs`. LLT
  takes a new model that is in no list for a keyboard with one zone. Here its key map must agree:
  if it reports more keys, it is treated as lit per key. With one zone there are three profiles
  with one effect each, Always or Color Pulse.
- Audio Bounce and Audio Ripple light everything, so as in LLT they replace all other effects. LLT
  only sends their code and never any sound data, so the keyboard has to get the sound inside
  the laptop. Whether it does on Linux is not confirmed: on a Legion 7 16ACHg6 it was reported
  to depend on how the Windows driver sets up the sound chip. The app says so in the editor.

- The light of the logo on the lid is a switch of the same controller: operation `A6` sets it and `A5`
  reads it. LLT offers it only for the full set of lights, a key map of 22 by 9, and so does the
  toolkit. The color comes from the effects of the profile. The 83KY has
  no such light, although its controller reports one and confirms each change, so its switch and its
  zone are hidden there. No laptop with the light has been tested.
- Effects a profile already has are not written again, so an action can import a file often without
  wearing out the memory of the keyboard.

## Keyboard with 4 zones

- A keyboard with 4 zones has vendor `048D`, a product ID `C9xx` and a 33-byte feature report `CC`.
  It never answers, so `/var/lib/lltd/rgb-keyboard.json` holds the presets and what was sent last,
  and the app calls it that. `lltd` sends it again at start and after waking up, but only if
  something was sent before. LLT also takes control of the light from the firmware (WMI
  `SetLightControlOwner`) and switches presets with Fn+Space. Linux offers neither, so the
  firmware may change the light with Fn+Space and the app does not notice.

## White backlight

- The white backlight is the LED `platform::kbd_backlight` of `ideapad_laptop`. It is hidden if a color
  keyboard is found. LLT has two features for it; here it is one,
  `white-keyboard-backlight`, with `off`, `low`, `high` or `off`, `on`. LLT's Auto is missing,
  because the driver reports it as off and cannot set it.
- The desktop controls the same LED. `lltd` asks UPower to set it, so that Plasma's slider follows,
  and only writes it directly if that changed nothing. It never sets it by itself, so it does not
  work against the desktop dimming the keyboard. Older versions of
  UPower do not list each light; then Plasma's slider may show the earlier level until it is
  used again.

## Camera

- The switch is `authorized` of the USB device: the kernel disconnects the camera from its driver, so
  no app finds it. It does not use `camera_power` of `ideapad_laptop`, because that reads 0 on the
  83KY while the camera works.
- A camera counts as built in if `removable` is `fixed` and `descriptors` contains a video interface.
  The interfaces themselves are gone while the camera is off, the descriptors stay. All built-in
  cameras are switched together, and one that is on means on.
- Nothing is stored, so the camera is on again after a restart. It can also come back if the laptop
  connects it anew, for example after sleep.
- It is a convenience and no protection from programs of the user, because they may ask `lltd` to
  turn it on again without a password, like every other setting.

## Touchpad Lock

- The switch is `inhibited` of the input device in `/sys/class/input`, part of Linux since 5.11. The
  kernel then sends nothing from the touchpad, on every desktop. LLT asks the firmware or Windows.
- A touchpad counts as built in if it is on an internal bus such as I2C, so one on USB or Bluetooth is
  never locked. It is told from pens and touchscreens by the same capabilities udev looks at.
- Nothing is stored, so the touchpad works again after a restart.

## Flip To Start

- The switch is the first byte of the UEFI variable `FBSWIF`, as in LLT. Linux shows it in `efivarfs`,
  with four bytes of attributes before it. If the length, the attributes or the value differ from what
  is known, nothing is written.
- LLT prefers the firmware's feature `0x00030000` where it exists, as on the 83KY, and no Linux driver
  offers that. The 83KY has the variable too, but whether its firmware follows it is not confirmed.
- The kernel protects such variables with the immutable flag. `lltd` has `CAP_LINUX_IMMUTABLE` only to
  lift it for one write and sets it again. It does not write a value that is already there, because the
  variable is in the flash memory of the mainboard.

## Battery

- Battery values that no driver reports are left out. Power is positive while charging.
  `lltd` checks the battery every 30 seconds to know since when the laptop runs on it.
  If it was already unplugged when `lltd` started, the time is only a minimum.
- Conservation mode stops at 60% up to generation 6 and at 80% from generation 7. That
  comes from LLT's README; the firmware does not report it.

## NVIDIA GPU

- The driver lets the NVIDIA GPU sleep after about 5 to 10 idle seconds, and every NVML call
  starts that time again. So the app looks at `runtime_status` first and only then runs
  `llt-gpu status`, every 4 seconds while the GPU works and every 30 seconds while it idles.
- An open `/dev/nvidia0` does not keep the GPU awake by itself. A program that had it open
  while the GPU slept is shown as harmless; NVML reporting activity, or an open
  `/dev/nvidia-uvm` (CUDA), means it keeps the GPU awake. Anything else is shown as "might".
- Programs are closed by the app, never by `lltd`: SIGTERM through a pidfd, after the start
  time, owner and role of the process were checked again.
- Clock offsets need `CAP_SYS_ADMIN`, because the NVIDIA kernel module asks for it. `lltd`
  does not get it. It sends two numbers to `/run/lltd-gpu.sock` (root only), and systemd
  starts `lltd-gpu@.service` for that one request, with that capability and `/dev/nvidiactl`
  and `/dev/nvidia0` but without network, home folders or a writable system.
- Offsets are set for P0, as in LLT. The range is the driver's, but at most LLT's 500 MHz for
  the core and 3000 MHz for the memory. Whether NVML counts memory offsets like NVAPI is
  not confirmed. If the driver does not read back the wanted offsets, both go back to zero.
- `/var/lib/lltd/gpu-clocks.json` is marked before each change and marked as ended well when
  logind announces a shutdown. Offsets return 20 seconds after a restart only if the user
  asked for it and that mark is there; after a freeze they stay off until applied again.

## Service

- `ProtectKernelTunables` must stay off in `lltd.service`: it makes `/sys`
  read-only. `PrivateDevices` must stay off too: it hides the keyboard.
- polkit does not notice an actions directory created after it started, so the
  installer reloads it when the action is missing.
