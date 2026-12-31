.pragma library

const other = qsTr("Other")

const triggers = [
    {
        name: qsTr("Power"),
        kinds: {
            "charger-connected": { icon: "battery-full-charging", about: qsTr("When you plug in a charger, also a weak one.") },
            "charger-disconnected": { icon: "battery-good", about: qsTr("When the laptop starts to run on battery.") },
            "low-wattage-charger-connected": { icon: "battery-low-charging", about: qsTr("About 10 seconds after you plug in a charger that is too weak for full performance.") },
            "battery-below": { icon: "battery-low", about: qsTr("When the charge falls below the percentage you choose.") },
            "battery-above": { icon: "battery-full", about: qsTr("When the charge rises above the percentage you choose.") },
            "power-mode": { icon: "speedometer", about: qsTr("When it changes to the mode you choose, also with Fn+Q.") },
            "custom-preset": { icon: "document-properties", about: qsTr("When Custom Mode is on and starts to use the preset you choose.") },
            "gpu-mode": { icon: "monitor-symbolic", about: qsTr("When you first log in after changing to the mode you choose.") }
        }
    },
    {
        name: qsTr("Apps and games"),
        kinds: {
            "app-running": { icon: "window-new", about: qsTr("When one of the apps you name starts.") },
            "app-stopped": { icon: "window-close", about: qsTr("When none of the apps you name is open anymore.") },
            "game-running": { icon: "input-gaming", about: qsTr("When a game starts from Steam or with GameMode.") },
            "game-stopped": { icon: "media-playback-stop", about: qsTr("When no game from Steam or with GameMode is running anymore.") }
        }
    },
    {
        name: qsTr("Time"),
        kinds: {
            "time": { icon: "chronometer", about: qsTr("At the time you choose, every day or only on some days.") },
            "time-range": { icon: "view-calendar-day", about: qsTr("When a part of the day begins, for example from 22:00 to 06:00.") },
            "sunrise": { icon: "weather-clear", about: qsTr("Calculated for the main city of your time zone, so it can differ from where you are.") },
            "sunset": { icon: "weather-clear-night", about: qsTr("Calculated for the main city of your time zone, so it can differ from where you are.") },
            "daylight": { icon: "weather-few-clouds", about: qsTr("When the day begins, calculated for the main city of your time zone.") },
            "night": { icon: "weather-few-clouds-night", about: qsTr("When the night begins, calculated for the main city of your time zone.") },
            "periodic": { icon: "media-playlist-repeat", about: qsTr("Again and again, for example every 30 minutes.") }
        }
    },
    {
        name: qsTr("Session and lid"),
        kinds: {
            "startup": { icon: "system-run", about: qsTr("When you log in to the desktop.") },
            "screen-locked": { icon: "object-locked", about: qsTr("When the screen is locked, by you or by itself.") },
            "screen-unlocked": { icon: "object-unlocked", about: qsTr("When you unlock the screen.") },
            "user-inactive": { icon: "user-away-symbolic", about: qsTr("When you have not used the mouse or keyboard for a while.") },
            "user-active": { icon: "user-available-symbolic", about: qsTr("When you come back after at least 10 seconds.") },
            "sleep": { icon: "system-suspend", about: qsTr("Before the laptop goes to sleep. There are 5 seconds for all steps.") },
            "resume": { icon: "media-playback-start", about: qsTr("A few seconds after the laptop wakes up.") },
            "lid-opened": { icon: "computer-laptop-symbolic", about: qsTr("When you open the lid.") },
            "lid-closed": { icon: "computer-laptop-symbolic", about: qsTr("When you close the lid.") }
        }
    },
    {
        name: qsTr("Displays"),
        kinds: {
            "display-connected": { icon: "monitor-symbolic", about: qsTr("When you connect a monitor, TV or projector.") },
            "display-disconnected": { icon: "monitor-symbolic", about: qsTr("When no monitor, TV or projector is connected anymore.") },
            "displays-on": { icon: "video-display-brightness", about: qsTr("When the screen comes back after it was turned off.") },
            "displays-off": { icon: "video-off-symbolic", about: qsTr("When the screen is turned off, for example to save power.") },
            "hdr-on": { icon: "contrast-symbolic", about: qsTr("When a display starts to show HDR.") },
            "hdr-off": { icon: "contrast-symbolic", about: qsTr("When no display shows HDR anymore.") }
        }
    },
    {
        name: qsTr("Network and devices"),
        kinds: {
            "wifi-connected": { icon: "network-wireless-symbolic", about: qsTr("When the laptop joins a Wi-Fi network, any or one you name.") },
            "wifi-disconnected": { icon: "network-wireless-disconnected-symbolic", about: qsTr("When the laptop is in no Wi-Fi network anymore.") },
            "device-connected": { icon: "drive-removable-media-usb-symbolic", about: qsTr("When you plug in one of the USB devices you choose.") },
            "device-disconnected": { icon: "drive-removable-media-usb-symbolic", about: qsTr("When none of the USB devices you choose is plugged in anymore.") }
        }
    }
]

const steps = [
    {
        name: qsTr("Power"),
        kinds: {
            "power-mode": { icon: "speedometer", about: qsTr("Changes the performance mode, like Fn+Q.") },
            "custom-preset": { icon: "document-properties", about: qsTr("Turns on Custom Mode with the preset you choose.") },
            "cycle-custom-preset": { icon: "media-playlist-repeat", about: qsTr("Switches to your next Custom Mode preset. If Custom Mode is off, it stays off.") },
            "battery": { icon: "battery-good", about: qsTr("Chooses how the battery is charged.") },
            "always-on-usb": { icon: "drive-removable-media-usb-symbolic", about: qsTr("Whether USB devices are charged while the laptop is off or asleep.") },
            "instant-boot": { icon: "system-shutdown-symbolic", about: qsTr("Whether the laptop turns on when a charger is connected.") },
            "flip-to-start": { icon: "computer-laptop-symbolic", about: qsTr("Whether the laptop turns on when you open the lid.") }
        }
    },
    {
        name: qsTr("Display"),
        kinds: {
            "screen-brightness": { icon: "brightness-high", about: qsTr("Sets how bright the display is.") },
            "refresh-rate": { icon: "view-refresh", about: qsTr("How often the picture changes per second. High is smoother, low saves power.") },
            "resolution": { icon: "zoom-fit-best", about: qsTr("Changes the resolution of the built-in display.") },
            "dpi": { icon: "font-size-up", about: qsTr("Size of text and windows on the built-in display.") },
            "hdr": { icon: "contrast-symbolic", about: qsTr("More contrast and more accurate colors on the built-in display.") },
            "over-drive": { icon: "video-display-brightness", about: qsTr("Whether the built-in display responds faster to motion.") },
            "turn-off-displays": { icon: "video-off-symbolic", about: qsTr("Turns off all displays. Moving the mouse or pressing a key wakes them up.") }
        }
    },
    {
        name: qsTr("Sound"),
        kinds: {
            "speaker": { icon: "audio-volume-muted", about: qsTr("Mutes or unmutes all speakers and headphones.") },
            "speaker-volume": { icon: "audio-volume-high", about: qsTr("Sets the volume of all speakers and headphones.") },
            "microphone": { icon: "audio-input-microphone", about: qsTr("When off, all microphones are muted.") },
            "play-sound": { icon: "media-playback-start", about: qsTr("Plays a sound file, for example WAV, MP3 or OGG.") }
        }
    },
    {
        name: qsTr("Network"),
        kinds: {
            "wifi": { icon: "network-wireless-symbolic", about: qsTr("Turns Wi-Fi on or off. Network cables keep working.") },
            "airplane-mode": { icon: "network-wireless-disconnected-symbolic", about: qsTr("Turns off Wi-Fi, mobile network and Bluetooth, so a Bluetooth mouse or keyboard stops working too.") }
        }
    },
    {
        name: qsTr("Keyboard and lights"),
        kinds: {
            "keyboard-brightness": { icon: "brightness-high", about: qsTr("Sets how bright the keyboard is lit. 0 turns the light off.") },
            "lighting-profile": { icon: "input-keyboard-symbolic", about: qsTr("Switches to a profile of the Lighting page.") },
            "rgb-keyboard-preset": { icon: "input-keyboard-symbolic", about: qsTr("Switches to a preset of the Lighting page, or turns the light off.") },
            "white-keyboard-backlight": { icon: "input-keyboard-symbolic", about: qsTr("Turns the light of the keyboard on or off, or sets how bright it is.") },
            "panel-logo-backlight": { icon: "computer-laptop-symbolic", about: qsTr("Turns the light on the lid on or off.") },
            "ports-backlight": { icon: "drive-removable-media-usb-symbolic", about: qsTr("Turns the light of the ports on the back on or off.") },
            "fn-lock": { icon: "input-keyboard-symbolic", about: qsTr("Whether F1 to F12 use their second function without holding Fn.") },
            "win-key": { icon: "object-locked", about: qsTr("Whether the Windows key of the built-in keyboard is disabled.") },
            "touchpad-lock": { icon: "input-touchpad-symbolic", about: qsTr("Whether the touchpad is disabled.") },
            "camera": { icon: "camera-web-symbolic", about: qsTr("Connects or disconnects the built-in camera. Apps that use it lose the picture.") }
        }
    },
    {
        name: qsTr("Apps"),
        kinds: {
            "program": { icon: "system-run", about: qsTr("Starts an app, a script or a command.") },
            "close-app": { icon: "window-close", about: qsTr("Asks the apps you name to close. They may not save your work first.") },
            "show-app": { icon: "window-new", about: qsTr("Opens Linux Legion Toolkit.") }
        }
    },
    {
        name: other,
        kinds: {
            "delay": { icon: "chronometer", about: qsTr("Waits before the next step runs.") },
            "notification": { icon: "dialog-messages", about: qsTr("Shows a message on the desktop.") },
            "quick-action": { icon: "media-playback-start", about: qsTr("Runs all steps of one of your Quick Actions.") },
            "macro": { icon: "input-dialpad", about: qsTr("Turns macros on or off, or plays one of them. Record them on the Macro page.") }
        }
    }
]

function about(groups, type) {
    return groups.find(group => type in group.kinds)?.kinds[type].about ?? ""
}

function reason(entry, quickActions) {
    if (entry.type === "quick-action" && quickActions.length === 0)
        return qsTr("There is no other Quick Action yet.")
    return entry.unavailable ?? ""
}

function choices(groups, entries, quickActions) {
    const offered = entries.filter(entry => !entry.unsupported)
    const shown = (entry, group, details) => ({
        value: entry,
        name: entry.label,
        group: group,
        icon: details.icon,
        about: details.about,
        blocked: reason(entry, quickActions)
    })
    const known = [].concat(...groups.map(group => Object.keys(group.kinds)
        .map(type => offered.find(entry => entry.type === type))
        .filter(entry => entry)
        .map(entry => shown(entry, group.name, group.kinds[entry.type]))))
    const unknown = offered.filter(entry => !groups.some(group => entry.type in group.kinds))
    return [...known, ...unknown.map(entry => shown(entry, other, { icon: "system-run", about: "" }))]
}
