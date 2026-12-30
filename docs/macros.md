# Macros

Macros are played by `llt-keys`, a root service that `llt-agent` starts while macros are on.

## Files and limits

- Macros are in `~/.config/linux-legion-toolkit/macros.json`, with the same rules as
  `automation.json`. Keys are kernel key codes, so a macro presses the same keys in every layout.
  `macros.rs` in `llt-core` holds the limits: 2000 events, 60 seconds per delay, 5 minutes per pass.
  Every key that goes down must come up again in the same macro.

## Number pad keys

- `llt-keys` is a root service that only runs while macros are on. It needs no desktop portal, so
  macros work on every desktop, on Wayland and X11. The agent hands it the macros with `Start` of
  `Keys1`, and `End` or the agent's disappearance ends everything.
- For each digit that has a macro, `board.rs` changes the code of that key on each keyboard from
  `KEY_KPn` to an unused `KEY_MACROn` with `EVIOCSKEYCODE_V2`. The desktop no longer gets the digit,
  and Num Lock does not matter. All other keys go straight to the desktop and never pass through the
  toolkit.
- A desktop only accepts the keys a keyboard had when it opened it. So that a desktop that starts or
  returns from another user meanwhile does not lose a digit, the digit also moves to a place of the
  key table that has no key.
- `EVIOCSMASK` lets the kernel hand over only those codes. Other typing does not even wake the
  service, and `Keys1` has no method or signal that tells about keys, only which macro plays.
- The mask is set before a key is changed, and what was queued before is dropped by changing the
  event clock. The state of the keyboard (`EVIOCGKEY`), which has no mask, is never read. That is
  why `evdev::raw_stream` is used and not `evdev::Device`, which reads it.
- Two crates do the ioctls, because `unsafe` is forbidden here: `evdev` for keymaps and uinput, and
  `input-linux` for the event mask, which `evdev` lacks. `input-linux` alone cannot read a keymap by
  index.
- `/run/llt-keys/changed-keys.json` is written before a key is changed. `ExecStopPost` and each
  start use it to restore the keys, also after a crash. A keyboard that was unplugged forgets the
  change by itself, and a restart clears both.
- Each keyboard is watched and changed on its own, also when it is connected later. Virtual
  keyboards are left out, above all the toolkit's own; Bluetooth keyboards look virtual but are
  used. Codes a keyboard already uses are not chosen.
- A program that has grabbed a keyboard, such as keyd or Input Remapper, gets its keys alone. The
  service finds out by grabbing the keyboard for a moment, and leaves it alone if that fails.
  `occupied` in the status counts these, and `unusable` those whose driver takes no code above 255.
- A key that is held while its code changes can come back as a new press from its own repeat. So
  presses in the first 0.6 seconds are ignored.
- Laptops without a number pad often report one, so the page cannot tell that it is missing.

## Playing

- Macros are played with uinput. The device can only do what the macros need: without mouse events
  it is no mouse. The kernel releases its keys when the service ends. Events are at least 2
  milliseconds apart, because programs lose events that come faster.
- The desktop's pointer acceleration applies to recorded movement, so distances can differ.
- A rule goes on when its macro has ended, and its step fails if typing failed. A macro that was
  stopped is no failure. Rules wait 2 seconds at most for a macro to start.
- If the service stops, the agent starts it again by itself, three times at most. The count starts
  anew after a minute without a problem or when the user does something.
- While the state of the lock is unknown, nothing plays. A macro in a rule for "Before sleep" fails.
- `failed` and `interrupted` can pass, and `not-allowed` waits for the user.
- Recording again and Clear keep the earlier recordings in `history` of `MacroEditor.qml` until the
  editor is closed, so Undo and Redo lose nothing.
- Any key with a macro stops the one that is playing. Number pad digits cannot be part of a macro
  and keys pressed within 0.3 seconds after one are ignored, so macros cannot start each other.

## Security

- New contents need the password once, with the polkit action `io.github.LinuxLegionToolkit.type`.
  The service keeps the allowed event lists of each user in `/var/lib/llt-keys`, 20 at most,
  readable by root only. Repeat, ignoring delays, moving, deleting and undoing do not ask again, and
  neither does a login. polkit remembers the answer for a few minutes, for the agent only.
- Without a polkit agent nobody can be asked. The page then says so. Desktops start one themselves;
  with a bare window manager the user has to.
- What this protects: through the toolkit, a program of the same user cannot learn what is typed and
  cannot type anything the user has not allowed. It can play an allowed macro, through `Keys1` or
  through `SaveRules` and `RunRule` of `Agent1`. In the minutes after a password it can also save a
  new macro through the agent. X11 itself lets every program read keys and type.
- The service asks logind itself whether the caller's session is in front on this laptop and not
  locked. Remote sessions, other seats and users in the background are refused. Lock, sleep, a user
  switch and a recording stop a macro, release its keys and restore the number pad.
- A lock is known from `LockedHint` of logind and, in the agent, from `ActiveChanged` of the screen
  savers of KDE, GNOME, Cinnamon, MATE and XFCE. Lockers that use neither, such as `swaylock` or
  `i3lock` on their own, are not noticed, so a macro key also types into their password field.

## Recording

- The app records in `gui/macro_recorder.py` from the events of its own window, only while the
  dialog is open and the window has the focus. Qt's native scan code is the kernel's key code plus 8
  on X11 and Wayland. `SetRecording` gives the number pad back meanwhile.
- Differences from LLT: "Interrupt if another key was pressed" would need to hear every key, so it
  is missing. Pointer movement is relative, because apps do not know their place on the screen.
  Number pad digits and shortcuts of the desktop cannot be recorded. The step "Macro" can also play
  one; in LLT it only turns macros on and off.

## Testing

- Tests use fake keyboards. Never create a uinput device on a desktop in use, because it types
  there. Use a virtual machine for that.
