use std::fs;

use llt_core::{Driver, Status, Sysfs};
use tempfile::TempDir;

const LEGION: &str = "bus/platform/drivers/legion/legion";

fn laptop(vendor: &str, files: &[&str]) -> Option<Driver> {
    let folder = TempDir::new().unwrap();
    let dmi = ["product_name", "product_version", "bios_version"];
    let names = dmi.map(|name| format!("class/dmi/id/{name}"));
    let vendor_file = "class/dmi/id/sys_vendor".to_owned();
    for path in names
        .iter()
        .map(String::as_str)
        .chain(files.iter().copied())
    {
        write(&folder, path, "Legion");
    }
    write(&folder, &vendor_file, vendor);
    Status::read(&Sysfs::new(folder.path())).unwrap().driver
}

fn write(folder: &TempDir, path: &str, text: &str) {
    let path = folder.path().join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn tells_which_driver_is_there() {
    let point = format!("{LEGION}/hwmon/hwmon9/pwm1_auto_point1_pwm");
    let unit = format!("{LEGION}/fancurve_speed_unit");
    let module = "module/legion_laptop/refcnt";
    let winkey = format!("{LEGION}/winkey");
    for (files, expected) in [
        (&[][..], Driver::Missing),
        (&[module], Driver::UnknownLaptop),
        (&[module, &winkey, &point], Driver::Outdated),
        (&[module, &winkey, &point, &unit], Driver::Ready),
        (&[module, &winkey], Driver::Ready),
    ] {
        assert_eq!(laptop("LENOVO", files), Some(expected));
        assert_eq!(expected.advice().is_none(), expected == Driver::Ready);
    }
}

#[test]
fn a_laptop_from_another_maker_needs_no_driver() {
    assert_eq!(laptop("Example", &[]), None);
}
