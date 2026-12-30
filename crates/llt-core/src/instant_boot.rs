use crate::{
    Result, Sysfs,
    features::{Flag, LEGION, State},
};

const ON_AC: Flag = Flag::new(LEGION, "instant_boot_ac", false);
const ON_USB_PD: Flag = Flag::new(LEGION, "instant_boot_usb_pd", false);
const OFF: &str = "off";
const AC_ADAPTER: &str = "acadapter";
const USB_PD: &str = "usbpowerdelivery";
const BOTH: &str = "acadapterandusbpowerdelivery";

pub(crate) fn read(sys: &Sysfs) -> Result<State> {
    if !ON_AC.exists(sys) || !ON_USB_PD.exists(sys) {
        return Ok(None);
    }
    let value = match (ON_AC.is_on(sys)?, ON_USB_PD.is_on(sys)?) {
        (false, false) => OFF,
        (true, false) => AC_ADAPTER,
        (false, true) => USB_PD,
        (true, true) => BOTH,
    };
    Ok(Some((value, vec![OFF, AC_ADAPTER, USB_PD, BOTH])))
}

pub(crate) fn write(sys: &Sysfs, value: &str) -> Result<()> {
    let before = ON_AC.is_on(sys)?;
    ON_AC.turn(sys, matches!(value, AC_ADAPTER | BOTH))?;
    ON_USB_PD
        .turn(sys, matches!(value, USB_PD | BOTH))
        .inspect_err(|_| {
            if let Err(e) = ON_AC.turn(sys, before) {
                eprintln!("Instant Boot is half changed: {e}");
            }
        })
}
