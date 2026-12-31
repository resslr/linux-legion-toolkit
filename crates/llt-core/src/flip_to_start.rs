use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
};

use rustix::fs::{IFlags, ioctl_getflags, ioctl_setflags};

use crate::{
    Error, Result, Sysfs,
    features::{OFF_ON, State},
};

const VARIABLE: &str = "firmware/efi/efivars/FBSWIF-d743491e-f484-4952-a87d-8d5dd189b70c";
const KEPT_AND_READABLE: [u8; 4] = [7, 0, 0, 0];
const SWITCH: usize = 4;
const LENGTH: usize = 8;

pub(crate) fn read(sys: &Sysfs) -> Result<State> {
    if !sys.exists(VARIABLE) {
        return Ok(None);
    }
    let content = content(sys)?;
    Ok(Some((
        OFF_ON[usize::from(content[SWITCH])],
        OFF_ON.to_vec(),
    )))
}

pub(crate) fn write(sys: &Sysfs, value: &str) -> Result<()> {
    let mut content = content(sys)?;
    let wanted = u8::from(value == "on");
    if content[SWITCH] == wanted {
        return Ok(());
    }
    content[SWITCH] = wanted;
    let path = sys.path(VARIABLE);
    replace(&path, &content).map_err(|source| Error::Io {
        path: path.display().to_string(),
        source,
    })
}

fn content(sys: &Sysfs) -> Result<[u8; LENGTH]> {
    let found = sys.read_bytes(VARIABLE)?;
    match <[u8; LENGTH]>::try_from(found.as_slice()) {
        Ok(content) if content.starts_with(&KEPT_AND_READABLE) && content[SWITCH] <= 1 => {
            Ok(content)
        }
        _ => Err(sys.bad_value(VARIABLE, format!("{found:02x?}"))),
    }
}

fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let protection = Protection::lift(path)?;
    let written = OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|mut file| file.write_all(content));
    protection.restore();
    written
}

struct Protection(Option<(File, IFlags)>);

impl Protection {
    fn lift(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        match ioctl_getflags(&file) {
            Ok(flags) if flags.contains(IFlags::IMMUTABLE) => {
                ioctl_setflags(&file, flags - IFlags::IMMUTABLE)?;
                Ok(Self(Some((file, flags))))
            }
            _ => Ok(Self(None)),
        }
    }

    fn restore(self) {
        if let Some((file, flags)) = self.0
            && let Err(e) = ioctl_setflags(&file, flags)
        {
            eprintln!("the UEFI variable stays unprotected until the next restart: {e}");
        }
    }
}
