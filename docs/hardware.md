# Hardware

How `lltd` talks to the laptop, and what was learned about Lenovo's firmware and drivers.

## Custom Mode

- Custom mode presets are in `/var/lib/lltd/custom-mode.json`. The file appears with
  the first saved or applied preset; until then `lltd` leaves custom mode alone.
- Applying a preset switches to custom mode, writes the limits, then the fan curve,
  and reads everything back. "Save and apply" only saves what could be applied. If a step fails, `lltd` returns to the previous power
  mode, or to `balance` if custom mode was already on, so the firmware controls the
  fans again.
- `lltd` applies the selected preset when Fn+Q or another program turns custom mode
  on, and again 3 seconds after waking up, because the firmware forgets it.
- The firmware keeps the last curve in every power mode, even after switching. `lltd`
  saves Lenovo's curve to `/var/lib/lltd/fan-curve.json` before its first write, uses
  it as the default, and writes it back when custom mode ends. If that curve breaks the
  rules above, no preset is applied, because the curve could not be written back. In extreme mode the
  firmware always reports `1 2 3 4 5 6 7 8 9 10`, whatever is stored, so `lltd` restores
  the curve before switching to it, or with the next other mode.
- `/var/lib/lltd/fan-curve-replaced.json` exists from before a preset's curve is written
  until Lenovo's is confirmed. `lltd` checks it at start, after waking up and with every
  change of the power mode, so a crash cannot leave a preset's curve behind.
- The temperatures under the graph are Lenovo's. No driver exposes them, so `lltd`
  reads the custom mode rows of `LENOVO_FAN_TABLE_DATA` from the DSDT, which only
  root can open. A row counts only if its fan speeds match the driver's exactly.
- The curve is written point by point because `legion_laptop` has no other way. The
  order keeps every intermediate curve rising.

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

- LLT's names differ from the driver's: fan 1, 2 and 4 are the CPU, GPU and System Fan,
  and the sensor `IC` is the motherboard, as in LLT's `SensorsController`. JSON output
  keeps the driver's names and the limit IDs.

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

## Keyboard with 4 zones

- A keyboard with 4 zones has vendor `048D`, a product ID `C9xx` and a 33-byte feature report `CC`.
  It never answers, so `/var/lib/lltd/rgb-keyboard.json` holds the presets and what was sent last,
  and the app calls it that. `lltd` sends it again at start and after waking up, but only if
  something was sent before. LLT also takes control of the light from the firmware (WMI
  `SetLightControlOwner`) and switches presets with Fn+Space. Linux offers neither, so the
  firmware may change the light with Fn+Space and the app does not notice.

## White backlight

- The white backlight is the LED `platform::kbd_backlight` of `ideapad_laptop`, or of
  `legion_laptop` if the first has none. `legion_laptop` also registers it on color keyboards,
  so it is hidden if one of those is found. LLT has two features for it; here it is one,
  `white-keyboard-backlight`, with `off`, `low`, `high` or `off`, `on`. LLT's Auto is missing,
  because the driver reports it as off and cannot set it.
- The desktop controls the same LED. `lltd` asks UPower to set it, so that Plasma's slider follows,
  and only writes it directly if that changed nothing. It never sets it by itself, so it does not
  work against the desktop dimming the keyboard. Older versions of
  UPower do not list each light; then Plasma's slider may show the earlier level until it is
  used again.

## Lid logo and port lights

- The lid logo switch is `platform::ylogo`: the firmware's on or off (EC `0xDA`), read
  back from the EC. `lltd` never writes the separate logo flag of the Spectrum keyboard
  (`0xA6`). The two can differ, so `llt lighting` shows that flag only with `--json`.
- `platform::ioport` is read as 1 for off and 2 for on, following the range noted in the
  `legion_laptop` source. No laptop with port lights has confirmed it. 0 means the
  firmware has no such light, although the driver still registers it (83KY), so the
  feature is hidden then.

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

## Battery and charger

- Battery values that no driver reports are left out. Power is positive while charging.
  `lltd` checks the battery every 30 seconds to know since when the laptop runs on it.
  If it was already unplugged when `lltd` started, the time is only a minimum.
- Conservation mode stops at 60% up to generation 6 and at 80% from generation 7. That
  comes from LLT's README; the firmware does not report it.
- A charger is weak if `isacfitforoc` or `powerchargemode` is not 1, as in LLT. On the 83KY both
  come from the same EC bits: 1 and 1 is Lenovo's full charger, 0 and 2 is any other, including
  USB-C. The battery level plays no part. `powerchargemode` 0 means that the firmware did not
  answer, so it is no warning, unlike in LLT.
- Weak has to last 10 seconds, because the EC may recognize a charger late. What is there when the
  service starts counts at once. `lltd` looks every 30 seconds and sends
  `LowWattageChargerConnected` once per connection, so the notification comes 10 to 40 seconds after
  plugging in. It has its own setting, `notify-weak-charger`, which is on by default.
  `llt status` shows the reading of that moment.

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

## Start settings

- Flip To Start is only offered through the driver's `flip_to_start`, so it is hidden on the 83KY.
  There LLT uses the firmware's feature `0x00030000`, which no Linux driver offers yet.
- Instant Boot is two driver flags, `instant_boot_ac` and `instant_boot_usb_pd`. If the second one
  is refused, the first one is set back.

## Service

- `ProtectKernelTunables` must stay off in `lltd.service`: it makes `/sys`
  read-only. `PrivateDevices` must stay off too: it hides the keyboard.
- polkit does not notice an actions directory created after it started, so the
  installer reloads it when the action is missing.
- `legion_laptop` inverts three firmware flags: `gsync=1` means hybrid, and
  `winkey=1` and `touchpad=1` mean enabled, while LLT's values are the locks.
