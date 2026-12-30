use std::{fs, path::Path};

pub const ZONES: &str = "/usr/share/zoneinfo";

const TABLES: [&str; 2] = ["zone.tab", "zone1970.tab"];
const LINKS: &str = "tzdata.zi";
const LONGEST_LINK: usize = 3;
const HORIZON: f64 = -0.8333;
const SECONDS_PER_DAY: f64 = 86_400.0;
const DAYS_TO_J2000: f64 = 10_957.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    pub fn of_zone(folder: &Path, zone: &str) -> Option<Self> {
        let tables: Vec<_> = TABLES
            .iter()
            .filter_map(|name| fs::read_to_string(folder.join(name)).ok())
            .collect();
        let find = |zone: &str| tables.iter().find_map(|table| in_table(table, zone));
        if let Some(place) = find(zone) {
            return Some(place);
        }
        let links = fs::read_to_string(folder.join(LINKS)).ok()?;
        let mut name = zone;
        for _ in 0..LONGEST_LINK {
            name = target(&links, name)?;
            if let Some(place) = find(name) {
                return Some(place);
            }
        }
        None
    }

    pub fn sun_is_up(self, unix: i64) -> bool {
        self.sun_height(unix) > HORIZON
    }

    fn sun_height(self, unix: i64) -> f64 {
        let days = unix as f64 / SECONDS_PER_DAY - DAYS_TO_J2000;
        let anomaly = (357.529 + 0.985_600_28 * days).to_radians();
        let mean_longitude = 280.459 + 0.985_647_36 * days;
        let longitude =
            (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
        let tilt = (23.439 - 0.000_000_36 * days).to_radians();
        let right_ascension = (tilt.cos() * longitude.sin()).atan2(longitude.cos());
        let declination = (tilt.sin() * longitude.sin()).asin();
        let sidereal = 15.0 * (18.697_374_558 + 24.065_709_824_419_08 * days);
        let hour_angle = (sidereal + self.longitude).to_radians() - right_ascension;
        let latitude = self.latitude.to_radians();
        (latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour_angle.cos())
            .asin()
            .to_degrees()
    }
}

fn in_table(table: &str, zone: &str) -> Option<Place> {
    let row = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .find(|columns| columns.get(2) == Some(&zone))?;
    coordinates(row[1])
}

fn target<'a>(links: &'a str, zone: &str) -> Option<&'a str> {
    links.lines().find_map(|line| {
        let mut words = line.strip_prefix("L ")?.split(' ');
        let target = words.next()?;
        (words.next()? == zone).then_some(target)
    })
}

fn coordinates(text: &str) -> Option<Place> {
    let middle = text.rfind(['+', '-']).filter(|index| *index > 0)?;
    let (latitude, longitude) = text.split_at_checked(middle)?;
    Some(Place {
        latitude: degrees(latitude, 2)?,
        longitude: degrees(longitude, 3)?,
    })
}

fn degrees(text: &str, whole: usize) -> Option<f64> {
    let sign = match text.as_bytes().first()? {
        b'+' => 1.0,
        b'-' => -1.0,
        _ => return None,
    };
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<f64>().ok();
    let minutes = part(whole + 1, whole + 3)?;
    let seconds = match text.len() - whole {
        3 => 0.0,
        5 => part(whole + 3, whole + 5)?,
        _ => return None,
    };
    Some(sign * (part(1, whole + 1)? + minutes / 60.0 + seconds / 3600.0))
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, civil::DateTime, tz::Offset};
    use tempfile::TempDir;

    use super::*;

    const LONDON: Place = place(51.5083, -0.1253);
    const TOKYO: Place = place(35.6544, 139.7447);
    const SYDNEY: Place = place(-33.8667, 151.2167);
    const ANCHORAGE: Place = place(61.2181, -149.9003);
    const GUAYAQUIL: Place = place(-2.1667, -79.8333);
    const REYKJAVIK: Place = place(64.15, -21.85);
    const LONGYEARBYEN: Place = place(78.0, 16.0);
    const KIRITIMATI: Place = place(1.8667, -157.3333);
    const AUCKLAND: Place = place(-36.8667, 174.7667);

    const fn place(latitude: f64, longitude: f64) -> Place {
        Place {
            latitude,
            longitude,
        }
    }

    fn changes(place: Place, day: &str, hours: i8) -> Vec<(bool, i64)> {
        let midnight: DateTime = format!("{day}T00:00").parse().unwrap();
        let start = Offset::constant(hours)
            .to_timestamp(midnight)
            .unwrap()
            .as_second();
        (0..1440)
            .filter_map(|minute| {
                let now = start + minute * 60;
                let up = place.sun_is_up(now);
                (up != place.sun_is_up(now - 60)).then_some((up, minute))
            })
            .collect()
    }

    #[test]
    fn sunrise_and_sunset_match_the_published_times() {
        for (place, day, hours, rise, set) in [
            (LONDON, "2026-06-21", 1, "04:43", "21:21"),
            (LONDON, "2026-12-21", 0, "08:04", "15:53"),
            (TOKYO, "2026-03-20", 9, "05:45", "17:52"),
            (TOKYO, "2026-10-10", 9, "05:43", "17:13"),
            (SYDNEY, "2026-01-15", 11, "05:59", "20:09"),
            (SYDNEY, "2026-07-01", 10, "07:01", "16:57"),
            (ANCHORAGE, "2026-06-21", -8, "04:20", "23:43"),
            (ANCHORAGE, "2026-12-21", -9, "10:14", "15:41"),
            (GUAYAQUIL, "2026-09-01", -5, "06:17", "18:21"),
            (REYKJAVIK, "2026-06-21", 0, "02:55", "00:03"),
            (REYKJAVIK, "2026-12-21", 0, "11:22", "15:29"),
            (LONGYEARBYEN, "2026-04-10", 2, "03:52", "22:10"),
            (KIRITIMATI, "2026-02-28", 14, "06:40", "18:44"),
            (AUCKLAND, "2028-02-29", 13, "07:05", "20:01"),
        ] {
            let found = changes(place, day, hours);
            assert_eq!(found.len(), 2, "{day} {found:?}");
            for (up, published) in [(true, rise), (false, set)] {
                let published = i64::from(crate::spec::parse_time(published).unwrap());
                let (_, minute) = found.iter().find(|(now, _)| *now == up).unwrap();
                let off = SignedDuration::from_mins(minute - published);
                assert!(
                    off.as_mins().abs() <= 2,
                    "{day} at {place:?}: {off} from {published}"
                );
            }
        }
    }

    #[test]
    fn the_sun_never_crosses_the_horizon_in_polar_day_and_night() {
        assert!(changes(LONGYEARBYEN, "2026-06-21", 2).is_empty());
        assert!(changes(LONGYEARBYEN, "2026-12-21", 1).is_empty());
        let noon = |month: i8| {
            jiff::civil::date(2026, month, 21)
                .at(11, 0, 0, 0)
                .to_zoned(jiff::tz::TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_second()
        };
        assert!(LONGYEARBYEN.sun_is_up(noon(6)) && LONGYEARBYEN.sun_is_up(noon(6) + 43_200));
        assert!(!LONGYEARBYEN.sun_is_up(noon(12)));
    }

    #[test]
    fn a_zone_has_the_place_of_its_city() {
        let folder = TempDir::new().unwrap();
        let find = |zone: &str| Place::of_zone(folder.path(), zone);
        assert_eq!(find("Asia/Tokyo"), None);
        let table = "#codes\tcoordinates\tTZ\nJP\t+353916+1394441\tAsia/Tokyo\n\
                     AU\t-3352+15113\tAustralia/Sydney\tNew South Wales\nXX\t+1\tBad/Row\n";
        fs::write(folder.path().join("zone.tab"), table).unwrap();
        let links = "# version x\nL Asia/Tokyo Japan\nL Japan Older\nL Loop Loop\n";
        fs::write(folder.path().join("tzdata.zi"), links).unwrap();
        let tokyo = find("Asia/Tokyo").unwrap();
        assert!((tokyo.latitude - 35.6544).abs() < 0.001);
        assert!((tokyo.longitude - 139.7447).abs() < 0.001);
        assert_eq!((find("Japan"), find("Older")), (Some(tokyo), Some(tokyo)));
        let sydney = find("Australia/Sydney").unwrap();
        assert!((sydney.latitude + 33.8667).abs() < 0.001);
        for unknown in ["Etc/UTC", "UTC", "Loop", "Bad/Row", ""] {
            assert_eq!(find(unknown), None, "{unknown}");
        }
    }
}
