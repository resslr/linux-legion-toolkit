use std::io;

use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{
        randr::{self, GetCrtcInfoReply, GetOutputInfoReply, ModeFlag, ModeInfo, SetConfig},
        xproto::ConnectionExt,
    },
};

use super::{Server, X11, broken};
use crate::screens::{
    Area, Change, Display, Hdr, IS_OFF, Mode, Screen, Size, is_built_in, make_room,
};

const PANEL: &[u8] = b"Panel";

struct Output {
    crtc: randr::Crtc,
    modes: Vec<randr::Mode>,
}

#[derive(Clone)]
struct Lit {
    crtc: randr::Crtc,
    info: GetCrtcInfoReply,
}

struct Layout {
    config: u32,
    modes: Vec<ModeInfo>,
    built_in: Option<Output>,
    lit: Vec<Lit>,
}

fn describe(mode: &ModeInfo) -> Mode {
    let lines = f64::from(mode.vtotal);
    let lines = if mode.mode_flags.contains(ModeFlag::DOUBLE_SCAN) {
        lines * 2.0
    } else if mode.mode_flags.contains(ModeFlag::INTERLACE) {
        lines / 2.0
    } else {
        lines
    };
    let dots = f64::from(mode.htotal) * lines;
    Mode {
        id: mode.id.to_string(),
        size: size(mode),
        hertz: if dots > 0.0 {
            f64::from(mode.dot_clock) / dots
        } else {
            0.0
        },
        scales: None,
        variable: false,
    }
}

fn size(mode: &ModeInfo) -> Size {
    Size {
        width: mode.width.into(),
        height: mode.height.into(),
    }
}

impl Lit {
    fn area(&self) -> Area {
        Area {
            x: self.info.x.into(),
            y: self.info.y.into(),
            width: self.info.width.into(),
            height: self.info.height.into(),
        }
    }

    fn is_turned(&self) -> bool {
        self.info
            .rotation
            .intersects(randr::Rotation::ROTATE90 | randr::Rotation::ROTATE270)
    }

    fn moved_to(&self, area: Area, mode: randr::Mode) -> io::Result<Self> {
        let place = |value: i32| i16::try_from(value).map_err(broken);
        let length = |value: i32| u16::try_from(value).map_err(broken);
        let mut moved = self.clone();
        (moved.info.x, moved.info.y) = (place(area.x)?, place(area.y)?);
        (moved.info.width, moved.info.height) = (length(area.width)?, length(area.height)?);
        moved.info.mode = mode;
        Ok(moved)
    }

    fn differs_from(&self, other: &Self) -> bool {
        (self.info.x, self.info.y, self.info.mode) != (other.info.x, other.info.y, other.info.mode)
    }
}

fn needed(lit: &[Lit]) -> (u16, u16) {
    let furthest = |end: fn(Area) -> i32| {
        let ends = lit.iter().map(|lit| end(lit.area()));
        u16::try_from(ends.max().unwrap_or_default()).unwrap_or(u16::MAX)
    };
    (
        furthest(|area| area.x + area.width),
        furthest(|area| area.y + area.height),
    )
}

impl Server {
    fn root(&self) -> u32 {
        self.connection.setup().roots[self.screen].root
    }

    fn is_panel(&self, output: randr::Output, info: &GetOutputInfoReply) -> io::Result<bool> {
        if is_built_in(&String::from_utf8_lossy(&info.name)) {
            return Ok(true);
        }
        let connection = &self.connection;
        let kind = connection.intern_atom(true, b"ConnectorType");
        let kind = kind.map_err(broken)?.reply().map_err(broken)?.atom;
        if kind == NONE {
            return Ok(false);
        }
        let value = randr::get_output_property(connection, output, kind, NONE, 0, 1, false, false);
        let value = value.map_err(broken)?.reply().map_err(broken)?.data;
        let Some(value) = value.first_chunk().map(|bytes| u32::from_ne_bytes(*bytes)) else {
            return Ok(false);
        };
        let name = connection.get_atom_name(value).map_err(broken)?;
        Ok(name.reply().is_ok_and(|reply| reply.name == PANEL))
    }

    fn layout(&self) -> io::Result<Layout> {
        let connection = &self.connection;
        let version = randr::query_version(connection, 1, 3).map_err(broken)?;
        version.reply().map_err(broken)?;
        let found = randr::get_screen_resources_current(connection, self.root());
        let found = found.map_err(broken)?.reply().map_err(broken)?;
        let config = found.config_timestamp;
        let mut built_in = None;
        for output in found.outputs {
            let info = randr::get_output_info(connection, output, config);
            let info = info.map_err(broken)?.reply().map_err(broken)?;
            if built_in.is_none() && info.crtc != NONE && self.is_panel(output, &info)? {
                built_in = Some(Output {
                    crtc: info.crtc,
                    modes: info.modes,
                });
            }
        }
        let mut lit = Vec::new();
        for crtc in found.crtcs {
            let info = randr::get_crtc_info(connection, crtc, config);
            let info = info.map_err(broken)?.reply().map_err(broken)?;
            if info.mode != NONE {
                lit.push(Lit { crtc, info });
            }
        }
        Ok(Layout {
            config,
            modes: found.modes,
            built_in,
            lit,
        })
    }

    fn configure(&self, config: u32, crtc: randr::Crtc, now: Option<&Lit>) -> io::Result<()> {
        let connection = &self.connection;
        let answer = match now {
            Some(Lit { info, .. }) => randr::set_crtc_config(
                connection,
                crtc,
                CURRENT_TIME,
                config,
                info.x,
                info.y,
                info.mode,
                info.rotation,
                &info.outputs,
            ),
            None => randr::set_crtc_config(
                connection,
                crtc,
                CURRENT_TIME,
                config,
                0,
                0,
                NONE,
                randr::Rotation::ROTATE0,
                &[],
            ),
        };
        let answer = answer.map_err(broken)?.reply().map_err(broken)?;
        if answer.status == SetConfig::SUCCESS {
            Ok(())
        } else {
            Err(broken(answer.status))
        }
    }

    fn arrange(&self, config: u32, before: &[Lit], after: &[Lit]) -> io::Result<()> {
        let screen = &self.connection.setup().roots[self.screen];
        let geometry = self.connection.get_geometry(self.root()).map_err(broken)?;
        let geometry = geometry.reply().map_err(broken)?;
        let (width, height) = needed(after);
        let resizes = (width, height) != (geometry.width, geometry.height);
        let changed = || {
            let pairs = before.iter().zip(after);
            pairs.filter(|(old, new)| old.differs_from(new))
        };
        if resizes {
            for (old, _) in changed() {
                self.configure(config, old.crtc, None)?;
            }
            let millimeters = |pixels: u16, all: u16, length: u16| {
                u32::from(pixels) * u32::from(length) / u32::from(all.max(1))
            };
            randr::set_screen_size(
                &self.connection,
                self.root(),
                width,
                height,
                millimeters(width, screen.width_in_pixels, screen.width_in_millimeters),
                millimeters(
                    height,
                    screen.height_in_pixels,
                    screen.height_in_millimeters,
                ),
            )
            .map_err(broken)?
            .check()
            .map_err(broken)?;
        }
        for (_, new) in changed() {
            self.configure(config, new.crtc, Some(new))?;
        }
        Ok(())
    }

    fn set_mode(&self, id: &str) -> io::Result<Result<(), String>> {
        let layout = self.layout()?;
        let Some(built_in) = &layout.built_in else {
            return Ok(Err(IS_OFF.into()));
        };
        let mode = layout.modes.iter().find(|mode| mode.id.to_string() == id);
        let place = layout.lit.iter().position(|lit| lit.crtc == built_in.crtc);
        let (Some(mode), Some(place)) = (mode, place) else {
            return Ok(Err(
                "The displays changed at the same moment. Try again.".into()
            ));
        };
        let now = &layout.lit[place];
        let mut areas: Vec<_> = layout.lit.iter().map(Lit::area).collect();
        let position = (now.info.x.into(), now.info.y.into());
        let area = Area::of(position, size(mode), now.is_turned(), 1.0);
        make_room(&mut areas, place, area);
        let after = layout.lit.iter().zip(areas).enumerate();
        let after = after
            .map(|(index, (lit, area))| {
                let mode = if index == place {
                    mode.id
                } else {
                    lit.info.mode
                };
                lit.moved_to(area, mode)
            })
            .collect::<io::Result<Vec<_>>>()?;
        self.connection
            .grab_server()
            .map_err(broken)?
            .check()
            .map_err(broken)?;
        let arranged = self.arrange(layout.config, &layout.lit, &after);
        if arranged.is_err() {
            for (old, new) in layout.lit.iter().zip(&after) {
                if old.differs_from(new) {
                    let _ = self.configure(layout.config, new.crtc, None);
                }
            }
            let _ = self.arrange(layout.config, &after, &layout.lit);
        }
        let ungrabbed = self.connection.ungrab_server().map_err(broken)?;
        ungrabbed.check().map_err(broken)?;
        arranged.map(Ok)
    }
}

fn unreachable(e: io::Error) -> String {
    format!("The display settings of the X server could not be used: {e}.")
}

impl Display for X11 {
    fn read(&self) -> Result<Screen, String> {
        let layout = self
            .connect()
            .and_then(|server| server.layout())
            .map_err(unreachable)?;
        let built_in = layout.built_in.ok_or(IS_OFF)?;
        let modes: Vec<_> = built_in
            .modes
            .iter()
            .filter_map(|id| layout.modes.iter().find(|mode| mode.id == *id))
            .collect();
        let mut lit = layout.lit.iter();
        let now = lit.find(|lit| lit.crtc == built_in.crtc);
        let current = now.and_then(|now| modes.iter().position(|mode| mode.id == now.info.mode));
        Ok(Screen {
            modes: modes.into_iter().map(describe).collect(),
            current,
            scale: None,
            hdr: Hdr::Unknown,
        })
    }

    fn change(&self, change: &Change) -> Result<(), String> {
        let Some(mode) = &change.mode else {
            return Ok(());
        };
        self.connect()
            .and_then(|server| server.set_mode(mode))
            .map_err(unreachable)?
    }
}
