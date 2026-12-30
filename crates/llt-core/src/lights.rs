use crate::{Result, Sysfs, features::State, machine::Machine};

pub(crate) const PANEL_LOGO: Light = Light {
    dir: "class/leds/platform::ylogo",
    off_with_two_levels: 0,
    missing_on: &WITHOUT_LOGO_LIGHT,
};
pub(crate) const PORTS: Light = Light {
    dir: "class/leds/platform::ioport",
    off_with_two_levels: 1,
    missing_on: &[],
};

const WITHOUT_LOGO_LIGHT: [(&str, &str); 11] = [
    ("82JH", "15ITH6H"),
    ("82JK", "15ITH6"),
    ("82JM", "17ITH6H"),
    ("82JN", "17ITH6"),
    ("82JU", "15ACH6H"),
    ("82JW", "15ACH6"),
    ("82JY", "17ACH6H"),
    ("82K0", "17ACH6"),
    ("82K1", "15IHU6"),
    ("82K2", "15ACH6"),
    ("82NW", "15ACH6A"),
];
const FIRST_WORKING_GKCN: u32 = 54;

pub(crate) struct Light {
    dir: &'static str,
    off_with_two_levels: u8,
    missing_on: &'static [(&'static str, &'static str)],
}

struct Levels {
    off: u8,
    on: u8,
}

impl Light {
    fn path(&self, attr: &str) -> String {
        format!("{}/{attr}", self.dir)
    }

    fn levels(&self, sys: &Sysfs) -> Result<Levels> {
        let path = self.path("max_brightness");
        match sys.parse::<u8>(&path)? {
            1 => Ok(Levels { off: 0, on: 1 }),
            2 => Ok(Levels {
                off: self.off_with_two_levels,
                on: 2,
            }),
            n => Err(sys.bad_value(path, n.to_string())),
        }
    }

    fn missing(&self, machine: &Machine) -> bool {
        self.missing_on.iter().any(|(machine_type, model)| {
            machine.machine_type.contains(machine_type) && machine.model.contains(model)
        })
    }

    pub(crate) fn read(&self, sys: &Sysfs) -> Result<State> {
        if !sys.exists(self.path("brightness")) {
            return Ok(None);
        }
        let machine = Machine::read(sys)?;
        if self.missing(&machine) || mishandled_by_firmware(&machine) {
            return Ok(None);
        }
        let levels = self.levels(sys)?;
        let path = self.path("brightness");
        let value = match sys.parse::<u8>(&path)? {
            n if n < levels.off => return Ok(None),
            n if n == levels.off => "off",
            n if n <= levels.on => "on",
            n => return Err(sys.bad_value(path, n.to_string())),
        };
        Ok(Some((value, vec!["off", "on"])))
    }

    pub(crate) fn write(&self, sys: &Sysfs, value: &str) -> Result<()> {
        let levels = self.levels(sys)?;
        let level = if value == "on" { levels.on } else { levels.off };
        sys.write(self.path("brightness"), &level.to_string())
    }
}

fn mishandled_by_firmware(machine: &Machine) -> bool {
    let ignores_changes = machine.series == "Legion 7" && machine.generation == 6;
    let broken_bios = machine
        .bios
        .strip_prefix("GKCN")
        .and_then(|rest| rest.get(..2)?.parse::<u32>().ok())
        .is_some_and(|version| version < FIRST_WORKING_GKCN);
    ignores_changes || broken_bios
}
