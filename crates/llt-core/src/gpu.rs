use std::path::PathBuf;

use crate::Sysfs;

const DEVICES: &str = "bus/pci/devices";
const NVIDIA: &str = "0x10de";
const DISPLAY_CLASS: &str = "0x03";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub address: String,
    dir: PathBuf,
}

pub fn find(sys: &Sysfs) -> Option<Gpu> {
    let dir = nvidia_devices(sys).next()?;
    Some(Gpu {
        address: dir.file_name()?.to_str()?.to_owned(),
        dir,
    })
}

pub(crate) fn nvidia_devices(sys: &Sysfs) -> impl Iterator<Item = PathBuf> {
    sys.children(DEVICES).into_iter().filter(|dir| {
        sys.read(dir.join("vendor")).is_ok_and(|v| v == NVIDIA)
            && sys
                .read(dir.join("class"))
                .is_ok_and(|c| c.starts_with(DISPLAY_CLASS))
    })
}

impl Gpu {
    pub fn awake(&self, sys: &Sysfs) -> bool {
        sys.read(self.dir.join("power/runtime_status"))
            .is_ok_and(|status| matches!(status.as_str(), "active" | "unsupported"))
    }
}
