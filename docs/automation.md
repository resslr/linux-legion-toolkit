# Automation

Automation runs in `llt-agent`, a service of the logged-in user.

## Service and files

- `llt-agent` is a systemd user service, so rules never run as root. It changes hardware only
  through `lltd` and has no more rights than the user. `lltd` cannot start programs.
- Rules are in `~/.config/linux-legion-toolkit/automation.json`, mode 0600. The file is
  ignored if others may write to it. A file that is not valid is kept as
  `automation.broken.json` when new rules are saved. Once it is repaired, the next look
  at the rules uses it again.

## Triggers and steps in the code

- `trigger.rs` and `step.rs` each have a table `kinds()` with the name, label, fields and
  limits of every trigger and step, and how to read it. Checks, `GetCatalog` and the app
  follow from it; `spec.rs` holds the types of fields.
- A new step needs an entry in that table, a variant of `Step` and its action in
  `Laptop::carry_out`, which returns a sentence for the run's `result` if there is something to
  tell, such as a state it read back. Steps that only concern the desktop are in
  `desktop_step.rs`. A new feature of `lltd` is a step once `Input::value_of` knows its values.
- A new trigger needs an entry in its table, a variant of `Trigger` and a line in
  `Trigger::holds`. If it depends on something new, add a field to `World`; the compiler then
  asks for its line in `without_each_change`. A watcher in `watch.rs` reports the value with
  `Message::saw`. Values that must be polled also need a line in `Needs`.
- Every trigger and step also needs a group, icon and explanation in `gui/qml/AutomationCatalog.js`.
  A test compares it with the tables.
- `trigger_choices` and `step_choices` of `catalog.rs` say what is not available. `unavailable` is the
  reason. `unsupported` means for good, because the hardware or driver lacks it: the app hides it. For
  anything else, such as a service that is not running, the app shows the entry disabled with its reason.
- `advice.rs` finds what is allowed but probably not wanted: triggers that never apply together, and
  steps that are skipped or undone. Nothing is refused for it. `SaveRules` and `GetWarnings` return it
  for all rules, `CheckRule` for one that is not saved. Each warning has `notes` with the `part`
  (`steps` or `match`) and the place, counted from 0. `CheckRule` accepts unfinished rules.
- `DevicesChanged` is sent when a USB device comes or goes, so an open editor can read the list again.
- The step for keyboards with 4 zones is `rgb-keyboard-preset`, with `off` or `1` to `4`. Brightness
  and profile are only for Spectrum keyboards. A profile above 3 is refused by keyboards with one
  zone when the rule runs, because the agent cannot tell them apart.
- Overclocking is no step:
  offsets that freeze the laptop would come back at every start through a rule, past the
  check for freezes in `lltd`.

## When a rule runs

- A trigger fires when its condition becomes true, never because it already is. With "all",
  one trigger fires and the others must hold. As in LLT, an exclusive rule (the default)
  ends the list for that event. Values that change together are taken over at once, then
  each one fires its rules, so a rule never sees half of a change and runs once at most.
  `run_on_startup` also runs a rule at login if its
  triggers hold then.
- Steps run one at a time, but a delay does not hold up other rules. A run stops when its
  triggers no longer hold, when its rule starts again, or when the rule is turned off. LLT
  means to cancel older runs as well, but its lock lets each one finish first.
- After a step that can change the power mode, the mode is read again and a change counts as
  caused by that rule. A rule never runs because of a change it caused, also not through
  other rules. A rule that runs 10 times within a minute or 20 times within 10 minutes pauses for
  10 minutes, which ends fights with other programs. The slower limit does not count runs that a
  period or the user's inactivity started, because those may repeat that often.
- After "Close App" and "Run", the end or start of a named app counts as caused by that rule if one of
  the next three looks at `/proc` finds it (`causes.rs`). It counts once, and only for apps that
  were open or closed before, so what the user does with an app afterwards still starts rules. An app
  belongs to "Run" if the command contains its name or if it runs in the unit the agent started.
  An app that takes longer, or that a program outside that unit starts, is left to the limits above.
- As in LLT, turning off displays, Wi-Fi, airplane mode and closing apps are skipped when a rule
  runs on startup, so a wrong rule cannot repeat itself with every login.
- `/run/user/*/llt-agent/started` survives a restart of the service but not a logout, so
  startup rules run once per login.

## Where changes are noticed

- Chargers and displays are kernel uevents, the power mode is `PowerModeChanged` from `lltd`,
  sleep, lid and lock come from logind, and games from GameMode. Only when a rule needs it,
  `/proc` is read every 5 seconds (apps, and Steam's `reaper SteamLaunch`), the battery every
  60 seconds and the clock at each full minute or period.
- logind waits up to 5 seconds for rules that run before sleep. Rules after waking up start
  4 seconds later, once `lltd` has applied its preset.
- Special keys, such as the star key or Fn+R, are read by `lltd` from the kernel's "Ideapad extra
  buttons" and announced as `SpecialKeyPressed`. It opens no other input device, so it never sees what
  is typed, and passes on only the keys in `special_keys.rs` of llt-core. Keys that the desktop or the
  firmware already handles, such as the microphone key, are left out. The driver lists keys for all
  models, so a key in the list may be missing on a laptop; in the editor, pressing a key chooses it.
  Keys do nothing while the screen is locked or another user is in front of the laptop. They are not
  counted by the limits on runs above, because only a person can press them.
- Wi-Fi connections are signals of NetworkManager, or of iwd where that runs alone, and USB devices are kernel uevents. A USB device is
  known by its vendor and product number, so two of the same model count as one. Of a list of
  devices or networks, one is enough.
- Inactivity comes straight from the desktop, because `GetSessionIdleTime` and logind's `IdleHint` are
  not set everywhere. It counts mouse and keyboard only, so somebody who reads or watches a video is
  inactive. Version 1 of `ext-idle-notify` cannot tell and lets a video count.
  The client speaks the few messages it needs itself: the
  code generated for the usual Wayland crates is not free of `unsafe`. It connects only while a
  rule needs it. If the compositor restarts while the user is away, the user stays away until there
  is input or until 12 seconds pass without a new report of inactivity.
- Not every desktop sets logind's `LockedHint`. `locks.rs` also listens to the screen savers of
  GNOME, Cinnamon, MATE and XFCE and to the one of freedesktop. Lockers without any interface, such as
  `swaylock` or `i3lock`, are found among the processes every 5 seconds if a rule needs it.
- Sunrise and sunset are calculated in `sun.rs` for the city of the time zone in
  `/usr/share/zoneinfo`. LLT asks a website for the place, this never uses the network. The
  farther you are from that city, the more the times differ. Where the sun does not rise or set
  that day, nothing fires.
- When the clock is set back, a time that already passed does not start its rules again. When it is
  set forward, the skipped times start theirs right after the gap. Time ranges follow the clock on
  the wall, so a range inside the repeated hour applies twice that day.
- Periods are aligned to midnight, as in LLT, and start at 10 seconds instead of 1, because of
  the pause after 10 runs within a minute.
- `PresetChanged` of `lltd` tells that another Custom Mode preset is in use. `lltd` sends it before
  others can change the mode, so it comes before `PowerModeChanged`. `GetCustomMode` waits until a
  preset is applied. The agent asks it whenever Custom Mode turns on, so the order of events does
  not matter and the rule of the previous preset does not run.
- A change of Wi-Fi, HDR or the displays within 10 seconds after a step that changes them counts
  as caused by that rule, like the power mode.

## Starting with the desktop

- `llt-agent --start` gives the user's systemd the display variables of the desktop it runs in and
  starts the service. It leaves everything alone if another desktop of the user is still running, so a
  nested compositor does not take the service over, and it does not start a service that is disabled.
  The service ends with code 3 where there is no desktop, and systemd does not start it again then.

## Displays

- `session.rs` is the only part that knows how desktops differ. It chooses by what is offered, never by
  the name of the desktop. The steps and `watch.rs` ask it for the built-in display, for turning
  displays off, for `support` (what is offered, or what is missing here) and for changes to follow.

  | Desktop | Refresh rate, resolution, scale | Displays off | Inactivity | Displays on or off |
  |---|---|---|---|---|
  | KDE Plasma | `kscreen-doctor` | `org_kde_kwin_dpms` | `ext-idle-notify` | `org_kde_kwin_dpms` |
  | GNOME | Mutter's DisplayConfig | the same | Mutter's IdleMonitor | the same |
  | Sway, Hyprland, labwc, Budgie, COSMIC | `wlr-output-management` | `wlr-output-power-management` | `ext-idle-notify` | kernel |
  | niri | `wlr-output-management` | its own socket | `ext-idle-notify` | kernel |
  | X11 | RandR, no scale; Muffin's DisplayConfig on Cinnamon | DPMS | IDLETIME counter | DPMS |

- Changes concern only the built-in display, only what it offers, and are read back. As in LLT,
  resolutions below 1000 pixels are left out. A scale must leave 600 pixels in height, which gives the
  choices Windows has; a smaller resolution lowers the scale with it, so the desktop stays usable.
- The dashboard uses the same code through `GetDisplay`, `SetDisplay` and `TurnOffDisplays` of the agent
  (`display.rs`). It shows only settings with more than one choice.
- "Cycle refresh rate" goes to the next higher rate and from the highest to the lowest. With the
  refresh rate key as its trigger, it does what Fn+R does in Windows.
- KDE and COSMIC remember a change after the next login, because they save whatever is set. Everywhere
  else it lasts until logout, and nothing in the user's settings is overwritten.
- HDR can be switched on Plasma and GNOME. Other desktops have no interface for it. A "Run" step can
  call the command of the compositor.
- "Displays on or off" watches the kernel on wlroots, every 3 seconds, because only one program at a
  time may use `wlr-output-power-management` for a display. Holding it would stop others from turning
  displays off. X servers without DPMS 1.2 are asked every 2 seconds.
- Turning displays off first waits up to 10 seconds until the mouse and keyboard rest for a second,
  because any movement turns them on again. KWin does so even while it still fades them out.
- Display brightness goes through KDE, or logind on other desktops. It is read back.

## Sound, Wi-Fi and apps

- Speaker, volume and microphone go through `pactl`, which works with PipeWire and PulseAudio. If it is
  missing or finds no server, `pw-dump` and `wpctl` do the same for PipeWire.
  As in LLT they apply to every device, but not to virtual ones (effects, AirPlay): a volume set
  there as well would count twice. The balance is kept, except by `wpctl`.
- Wi-Fi is NetworkManager's `WirelessEnabled`, which leaves wired connections alone. Airplane mode
  turns off Wi-Fi, the mobile network and Bluetooth, and later brings back what was on. Without
  NetworkManager both use `/dev/rfkill`, which the user at the laptop may write to.
  The agent forgets that when it restarts; then all of them come back.
- "Close App" sends SIGTERM through a pidfd and waits 3 seconds. It never sends SIGKILL. LLT's step
  of that name closes LLT itself; here it closes the apps you name. Only programs of the user in
  systemd's `app.slice` count, or in the login session of the running compositor on desktops that do
  not use it. Never the desktop (`session.slice`, the compositor or X server with everything that
  started it, and the names in `closing.rs`), a terminal multiplexer, the agent or the app. If it is
  unclear where a program belongs, it is not closed and the run says so. Helpers are left to the app that started them.
- "Play sound" starts `pw-play` or `paplay` and does not wait for the end. A new sound ends the
  earlier one.
- Programs start through `StartTransientUnit` of the user's systemd with `no-env-expand`, so
  no shell or variable is involved, and they do not inherit the limits of `llt-agent.service`.

## Custom Mode

- "Cycle Custom Mode preset" is `CyclePreset` of `lltd`, so that choosing and applying is one
  change. Outside Custom Mode it only selects the preset, as LLT does.
- "Fan Max Speed" is no step, see the rule about `fan_fullspeed` in [development.md](development.md).
