use std::sync::{Arc, Mutex};

use super::*;

const NEARLY_175: f64 = 1.747_572_8;

struct Fake {
    screen: Mutex<Screen>,
    changes: Arc<Mutex<Vec<Change>>>,
}

impl Display for Fake {
    fn read(&self) -> Result<Screen, String> {
        Ok(self.screen.lock().unwrap().clone())
    }

    fn change(&self, change: &Change) -> Result<(), String> {
        self.changes.lock().unwrap().push(change.clone());
        let mut screen = self.screen.lock().unwrap();
        if let Some(wanted) = &change.mode {
            screen.current = screen.modes.iter().position(|mode| mode.id == *wanted);
        }
        screen.scale = change.scale.or(screen.scale);
        screen.hdr = change.hdr.map_or(screen.hdr, Hdr::Is);
        Ok(())
    }
}

fn mode(id: &str, (width, height): (u32, u32), hertz: f64, scales: &[f64]) -> Mode {
    Mode {
        id: id.into(),
        size: Size { width, height },
        hertz,
        scales: (!scales.is_empty()).then(|| scales.to_vec()),
        variable: id.ends_with("vrr"),
    }
}

fn display(modes: Vec<Mode>, scale: Option<f64>) -> (BuiltIn, Arc<Mutex<Vec<Change>>>) {
    let changes = Arc::default();
    let fake = Fake {
        screen: Mutex::new(Screen {
            modes,
            current: Some(0),
            scale,
            hdr: Hdr::Unknown,
        }),
        changes: Arc::clone(&changes),
    };
    (BuiltIn(Box::new(fake)), changes)
}

#[test]
fn only_scales_the_desktop_offers_can_be_chosen() {
    let big = [1.0, 1.25, NEARLY_175, 2.0, 3.0];
    let small = [1.0, 1.25];
    let (display, changes) = display(
        vec![
            mode("big", (2560, 1600), 240.0, &big),
            mode("small", (1280, 800), 240.0, &small),
        ],
        Some(1.0),
    );
    assert_eq!(display.scales().unwrap(), [100, 125, 175, 200]);
    assert!(display.set_scale(150).unwrap_err().contains("150%"));
    assert_eq!(
        display.set_scale(175).unwrap(),
        "The built-in display is scaled to 175%."
    );
    assert_eq!(changes.lock().unwrap()[0].scale, Some(NEARLY_175));
    assert!(display.set_scale(175).is_ok());
    assert_eq!(changes.lock().unwrap().len(), 1);

    display.set_resolution("1280x800").unwrap();
    let change = changes.lock().unwrap().pop().unwrap();
    assert_eq!(change.mode.as_deref(), Some("small"));
    assert_eq!(change.scale, Some(1.25));
}

#[test]
fn a_variable_refresh_rate_stays_variable_where_possible() {
    let size = (2560, 1600);
    let modes = vec![
        mode("240+vrr", size, 240.0, &[]),
        mode("240", size, 240.0, &[]),
        mode("60", size, 60.0, &[]),
        mode("60+vrr", size, 60.0, &[]),
        mode("165", size, 165.0, &[]),
    ];
    let (display, changes) = display(modes, Some(1.0));
    display.set_refresh_rate(60).unwrap();
    display.set_refresh_rate(165).unwrap();
    let modes: Vec<_> = changes
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.mode.clone())
        .collect();
    assert_eq!(modes, [Some("60+vrr".into()), Some("165".into())]);
}

#[test]
fn the_next_refresh_rate_comes_after_the_highest_the_lowest() {
    let size = (2560, 1600);
    let modes = vec![
        mode("240", size, 239.99, &[]),
        mode("60", size, 60.0, &[]),
        mode("165", size, 165.0, &[]),
        mode("small", (1920, 1200), 90.0, &[]),
    ];
    let (display, _) = display(modes, Some(1.0));
    for hertz in [60, 165, 240, 60] {
        assert_eq!(
            display.cycle_refresh_rate().unwrap(),
            format!("The built-in display runs at {hertz} Hz.")
        );
    }
}

#[test]
fn a_single_refresh_rate_stays() {
    let (display, changes) = display(vec![mode("a", (1920, 1080), 60.0, &[])], None);
    assert!(display.cycle_refresh_rate().unwrap().contains("only one"));
    assert!(changes.lock().unwrap().is_empty());
}

#[test]
fn a_refresh_rate_never_changes_a_scale_the_user_chose() {
    let size = (1920, 1080);
    let modes = vec![mode("a", size, 144.0, &[]), mode("b", size, 60.0, &[])];
    let (display, changes) = display(modes, Some(3.0));
    display.set_refresh_rate(60).unwrap();
    assert_eq!(changes.lock().unwrap()[0].scale, None);
}

#[test]
fn what_the_desktop_cannot_do_is_said() {
    let (display, changes) = display(vec![mode("a", (1920, 1080), 0.0, &[])], None);
    assert_eq!(display.scales().unwrap_err(), NO_SCALE);
    assert_eq!(display.set_scale(100).unwrap_err(), NO_SCALE);
    assert_eq!(display.set_hdr(true).unwrap_err(), NO_HDR_SWITCH);
    assert!(display.refresh_rates().unwrap().is_empty());
    assert!(changes.lock().unwrap().is_empty());
}

#[test]
fn neighbours_stay_next_to_a_display_that_changes_its_size() {
    let area = |x, y, width, height| Area {
        x,
        y,
        width,
        height,
    };
    let mut areas = [
        area(1920, 0, 2560, 1440),
        area(0, 0, 1920, 1200),
        area(0, 1200, 1920, 1080),
        area(-1080, 0, 1080, 1920),
    ];
    make_room(&mut areas, 1, area(0, 0, 1280, 800));
    assert_eq!(
        areas,
        [
            area(1280, 0, 2560, 1440),
            area(0, 0, 1280, 800),
            area(0, 800, 1920, 1080),
            area(-1080, 0, 1080, 1920),
        ]
    );
    let size = Size {
        width: 2560,
        height: 1600,
    };
    assert_eq!(Area::of((5, 6), size, true, 1.25), area(5, 6, 1280, 2048));
}
