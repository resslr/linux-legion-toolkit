# The app

`llt-gui` is written in Python with PySide6 and Kirigami. It has no special rights and asks `lltd`
and `llt-agent` for everything.

## Interface rules

- Build pages from the shared parts in `gui/qml`: `ScrollPage`, `Group` (a bordered
  section under a `SectionTitle`), `Hint` (a quiet explanation), `SettingRow`, `ToggleRow`,
  `ChoiceRow`, `Segmented`, `LimitRow` (slider plus number box), `Notice`, `Reading`,
  `PageFooter`, `Question` (asks before something that cannot be undone, with the focus
  on Cancel) and `PickDialog` (a searchable list for long or growing choices, also in groups).
- Text from outside is always plain text: names of devices, apps, networks, presets and actions.
  KDE's `CheckBox`, `RadioButton`, `Button`, `MenuItem`, `ItemDelegate`, tooltips and combo box
  lists read HTML in their text and would even load pictures from the web. Use `PlainCheckBox`,
  `PlainComboBox` or a `Label` with `Text.PlainText`.
- A page is one entry in `pages` in `Main.qml` and gets `backend` and `active`. It sets
  `unsaved` while it holds changes, so quitting asks first.
- Errors and Undo of a page are a `PageNotice` in `notices`, which stays visible while the
  page scrolls. The mouse wheel only scrolls and never changes a value.
- On or off is a `StateSwitch`: it applies at once and goes back if the change is refused.
  Two to six fixed choices are a `Segmented`. Lists that grow are a combo box. Icon-only
  buttons are an `IconButton`, which shows its name as a tooltip.
- Anything with several values has Discard and Save in the footer, main button on the right.
- The accent color is the red of the logo and means selected or active. A problem is always a `Notice`
  with an icon and a sentence, never only a red area. Information is gray, warnings and readings that
  are too high or too low are orange, and all other meters are neutral.
- Errors go in a `Notice` and are shown as they arrive. The service sends complete sentences:
  what was not changed, why, and what to do. Paths and driver errors only go to the journal;
  `Error::explain` adds the first sentence and `Error::plain` hides the details.
- A blocked reason is a short phrase without a period, because it is put after a name.
- Titles are LLT's English names, letter for letter, with a short plain explanation below.
  They are in `Labels.js` for the app and `names.rs` for the service and `llt`;
  `gui/test_labels.py` compares both with the names in
  `gui/test_llt_names.txt`. A name that LLT has and that is new here is added to that file.
- Icons are single-color line icons from Breeze, never emojis, whatever the user's icon
  theme is. `gui/config/linux-legion-toolkitrc` tells KDE's icon loader. Prefer names that
  end in `-symbolic`; `gui/test_icons.py` checks that each icon exists.
- Removing something offers Undo. Ask first only when it cannot be undone.
- In an editor, Discard does what Escape does: `leave()` asks if something was edited.
- A blocked choice stays visible and says why. Nothing may shift when a value changes.
- Everything works with the keyboard, in light and dark, and at the minimum width.
- Colors, spacing and fonts come from Kirigami. Small text uses `Fonts.small(Kirigami.Theme)`,
  because Kirigami's own small font is as large as the normal one outside Plasma. Text is short, plain and in `qsTr`.

## How it works

- `Backend` in `gui/main.py` reads the status and combines the areas, each a `QObject` in its
  own file: `keyboard.py`, `custom_mode.py`, `gpu.py`, `automation.py`, `macros.py`,
  `settings.py`, `autostart.py`, `session.py`, `driver.py` and `about.py`. They wait for D-Bus
  answers with `call` in `gui/calls.py`.
- `gui/values.py` is for objects whose properties change one by one. Each value `x` needs a
  signal `xChanged`, so a page is only updated where something changed.
- `gui/gpu_system.py` reads `/sys` and `/proc` for the GPU page and asks programs to close.
- A page that edits something keeps what it showed last. A change from elsewhere replaces
  it only while the user has not edited it. `gui/test_pages.py` loads pages without a window.
- `gui/settings.py` keeps the settings of each user in
  `~/.config/linux-legion-toolkit/settings.ini`. A new setting is one line in `DEFAULTS`,
  read with `backend.settings.values[name]` and changed with `backend.settings.set`.
- `gui/programs.py` lists the installed apps for "Choose an app" from their desktop files, and
  the apps that are running.

### Window, tray icon and notifications

- Autorun writes `~/.config/autostart/io.github.LinuxLegionToolkit.desktop`, which runs
  `llt-gui --background`. The window is only loaded when it is first opened, and closing
  it leaves the app in the tray.
- A second start calls `Activate` on `io.github.LinuxLegionToolkit.App` on the session bus
  and hands over its Wayland activation token.
- Without a window nothing is polled. `lltd` sends `PowerModeChanged(s)`, also after Fn+Q,
  `LowWattageChargerConnected` for a weak charger, and UPower tells when the power adapter is
  connected or removed.
- The tray icon is created when `org.kde.StatusNotifierWatcher` appears, because Qt
  remembers the first answer and the app can start before the panel. On X11 without it, the app
  looks for an older tray for a minute.
- Without a tray, as in GNOME, closing the window quits the app unless autorun started it. Then it
  stays for the notifications, and starting it again brings the window back.
- Notifications use the icon names of the desktop's theme, or the app icon if it lacks one. GNOME
  removes a notification with `desktop-entry` as soon as `notify-send` ends, so it gets none.

### Desktops

- `gui/requirements.py` runs before anything from PySide6 is loaded. It names missing parts and
  the command for this distribution, in a window if possible. `data/install.sh` runs it too.
- `gui/appearance.py` follows `color-scheme` of the settings portal, or Qt if there is no portal. The
  colors are in `gui/config`: those of Breeze with the red of the logo as the accent. They are used on
  Plasma too, instead of the user's color scheme.
- `gui/session.py` asks to restart with the dialog of GNOME or Plasma. Other desktops get the
  app's own question, and logind restarts, so programs that block a restart are respected.

### Version

- `gui/identity.py` holds the version. A test compares it with `Cargo.toml`.

### Automation page

- `gui/automation.py` keeps the rules of the Automation page and sends all of them with
  `SaveRules`. The editor works on a draft in which lists are text: apps are separated by
  commas and a command is quoted as in a shell. The page builds its fields from `GetCatalog`,
  and `AutomationCatalog.js` holds the group, icon and one-sentence explanation of every trigger and step.
  `gui/automation_text.py` turns lists into text and rules into sentences.
- People read "action" where the code, the file and D-Bus say "rule".
- The editor sends each change of the draft to `CheckRule` and shows the answer next to the step it
  is about, or under "Run when". The hints are only written once, in `advice.rs`.
