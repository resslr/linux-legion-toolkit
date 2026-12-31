mod automation;

use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{ArgAction, Parser, Subcommand};
use llt_core::{
    Error, FeatureId, Status, Sysfs,
    custom::CustomMode,
    features,
    lighting::{Backlight, ColorMode, Lighting, RgbEffect, RgbKeyboard},
    names,
};
use zbus::{DBusError, fdo};

use crate::automation::AutomationCommand;

type CliResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(name = "llt", version, about = "Linux Legion Toolkit")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Show the laptop, its settings, limits and sensors")]
    Status {
        #[arg(long, help = "Print JSON")]
        json: bool,
    },
    #[command(
        about = "Show and change settings such as the power mode",
        visible_alias = "f",
        subcommand
    )]
    Feature(FeatureCommand),
    #[command(about = "Show and use Custom Mode presets")]
    Custom {
        #[arg(long, global = true, help = "Print JSON")]
        json: bool,
        #[command(subcommand)]
        change: Option<CustomCommand>,
    },
    #[command(about = "Show and change the keyboard backlight")]
    Lighting {
        #[arg(long, global = true, help = "Print JSON")]
        json: bool,
        #[command(subcommand)]
        change: Option<LightingCommand>,
    },
    #[command(
        about = "Show, run, save and load automation actions",
        visible_alias = "a",
        subcommand
    )]
    Automation(AutomationCommand),
}

#[derive(Subcommand)]
enum CustomCommand {
    #[command(about = "Turn on Custom Mode with a preset")]
    Apply {
        #[arg(help = "Name of the preset")]
        preset: String,
    },
    #[command(about = "Save a preset from a JSON file")]
    Import {
        #[arg(help = "JSON file with one entry of `presets` from `llt custom --json`")]
        file: PathBuf,
        #[arg(long, default_value = "", help = "Name of the preset to replace")]
        replace: String,
    },
    #[command(about = "Delete a preset")]
    Delete {
        #[arg(help = "Name of the preset")]
        preset: String,
    },
}

#[derive(Subcommand)]
enum LightingCommand {
    #[command(about = "Set the brightness, from 0 (off) to 9")]
    Brightness {
        #[arg(help = "0 to 9")]
        level: i32,
    },
    #[command(about = "Switch to a profile")]
    Profile {
        #[arg(help = "1 to 6, or 1 to 3 on keyboards with one zone")]
        profile: i32,
    },
    #[command(about = "Turn the logo on the lid on or off")]
    Logo {
        #[arg(help = "on or off", value_parser = on_or_off, action = ArgAction::Set)]
        state: bool,
    },
    #[command(
        about = "Print the effects of the current profile as JSON, for example to save them in a file"
    )]
    Export,
    #[command(about = "Replace a profile's effects with those in a JSON file")]
    Import {
        #[arg(help = "1 to 6")]
        profile: i32,
        #[arg(help = "JSON file from `llt lighting export`")]
        file: PathBuf,
    },
    #[command(about = "Switch a keyboard with 4 zones to one of its presets")]
    Preset {
        #[arg(help = "off or 1 to 4", value_parser = rgb_preset)]
        preset: i32,
    },
    #[command(about = "Undo all edits made to a profile with this toolkit")]
    Restore {
        #[arg(help = "1 to 6")]
        profile: i32,
    },
}

#[derive(Subcommand)]
enum FeatureCommand {
    #[command(about = "List the features this laptop has", visible_alias = "l")]
    List,
    #[command(about = "Print the current value", visible_alias = "g")]
    Get {
        #[arg(help = "Feature, as shown by `llt feature list`")]
        name: FeatureId,
    },
    #[command(about = "Change a feature", visible_alias = "s")]
    Set {
        #[arg(help = "Feature, as shown by `llt feature list`")]
        name: FeatureId,
        #[arg(help = "New value, as shown by `llt feature values`")]
        value: String,
    },
    #[command(about = "Print the possible values")]
    Values {
        #[arg(help = "Feature, as shown by `llt feature list`")]
        name: FeatureId,
    },
}

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit1",
    default_service = "io.github.LinuxLegionToolkit",
    default_path = "/io/github/LinuxLegionToolkit"
)]
trait Toolkit {
    fn set_feature(&self, name: &str, value: &str) -> zbus::Result<()>;
    fn get_custom_mode(&self) -> zbus::Result<String>;
    fn save_preset(&self, original: &str, preset: &str, apply: bool) -> zbus::Result<String>;
    fn apply_preset(&self, name: &str) -> zbus::Result<String>;
    fn delete_preset(&self, name: &str) -> zbus::Result<String>;
    fn get_lighting(&self) -> zbus::Result<String>;
    fn set_brightness(&self, level: i32) -> zbus::Result<String>;
    fn set_profile(&self, profile: i32) -> zbus::Result<String>;
    fn set_logo(&self, on: bool) -> zbus::Result<String>;
    fn set_effects(&self, profile: i32, effects: &str) -> zbus::Result<String>;
    fn restore_profile(&self, profile: i32) -> zbus::Result<String>;
    fn select_rgb_preset(&self, preset: i32) -> zbus::Result<String>;
}

fn explain(e: zbus::Error) -> String {
    match e {
        zbus::Error::FDO(e) if matches!(*e, fdo::Error::ServiceUnknown(_)) => {
            "The lltd service is not installed. Run in the source folder: sudo data/install.sh"
                .into()
        }
        zbus::Error::FDO(e) => e
            .description()
            .unwrap_or("The lltd service refused the request.")
            .to_owned(),
        e => e.to_string(),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("llt: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> CliResult {
    match command {
        Command::Status { json } => status(json),
        Command::Feature(command) => feature(command),
        Command::Custom { json, change } => custom(json, change),
        Command::Lighting { json, change } => lighting(json, change),
        Command::Automation(command) => Ok(automation::run(command)?),
    }
}

fn status(json: bool) -> CliResult {
    let status = Status::read(&Sysfs::default())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        print_status(&status);
    }
    Ok(())
}

fn feature(command: FeatureCommand) -> CliResult {
    let sys = Sysfs::default();
    match command {
        FeatureCommand::List => {
            for id in FeatureId::ALL {
                if !matches!(features::read(&sys, id), Err(Error::Unsupported(_))) {
                    println!("{id}");
                }
            }
        }
        FeatureCommand::Get { name } => println!("{}", features::read(&sys, name)?.value),
        FeatureCommand::Set { name, value } => {
            call(async |service| service.set_feature(name.name(), &value).await)?;
            let now = features::read(&sys, name)?.value;
            if now != value {
                return Err(format!("another program changed {name} back to {now}").into());
            }
        }
        FeatureCommand::Values { name } => {
            println!("{}", features::read(&sys, name)?.values().join("\n"));
        }
    }
    Ok(())
}

fn custom(json: bool, change: Option<CustomCommand>) -> CliResult {
    let text = match change {
        None => call(async |service| service.get_custom_mode().await),
        Some(CustomCommand::Apply { preset }) => {
            call(async |service| service.apply_preset(&preset).await)
        }
        Some(CustomCommand::Import { file, replace }) => {
            let preset = read_file(&file)?;
            call(async |service| service.save_preset(&replace, &preset, false).await)
        }
        Some(CustomCommand::Delete { preset }) => {
            call(async |service| service.delete_preset(&preset).await)
        }
    }?;
    if json {
        println!("{text}");
    } else {
        print_custom(&serde_json::from_str(&text)?);
    }
    Ok(())
}

fn lighting(json: bool, change: Option<LightingCommand>) -> CliResult {
    let export = matches!(change, Some(LightingCommand::Export));
    let text = match change {
        None | Some(LightingCommand::Export) => call(async |service| service.get_lighting().await),
        Some(LightingCommand::Brightness { level }) => {
            call(async |service| service.set_brightness(level).await)
        }
        Some(LightingCommand::Profile { profile }) => {
            call(async |service| service.set_profile(profile).await)
        }
        Some(LightingCommand::Logo { state }) => {
            call(async |service| service.set_logo(state).await)
        }
        Some(LightingCommand::Import { profile, file }) => {
            let effects = read_file(&file)?;
            call(async |service| service.set_effects(profile, &effects).await)
        }
        Some(LightingCommand::Restore { profile }) => {
            call(async |service| service.restore_profile(profile).await)
        }
        Some(LightingCommand::Preset { preset }) => {
            call(async |service| service.select_rgb_preset(preset).await)
        }
    }?;
    if export {
        match serde_json::from_str(&text)? {
            Backlight::Spectrum(lighting) => {
                println!("{}", serde_json::to_string_pretty(&lighting.effects)?);
            }
            Backlight::Rgb(_) => {
                return Err("This keyboard has presets instead of profiles and effects.".into());
            }
        }
    } else if json {
        println!("{text}");
    } else {
        match serde_json::from_str(&text)? {
            Backlight::Spectrum(lighting) => print_lighting(&lighting),
            Backlight::Rgb(keyboard) => print_rgb(&keyboard),
        }
    }
    Ok(())
}

fn call<T>(
    request: impl AsyncFnOnce(ToolkitProxy<'static>) -> zbus::Result<T>,
) -> Result<T, String> {
    zbus::block_on(async {
        let connection = zbus::Connection::system().await?;
        request(ToolkitProxy::new(&connection).await?).await
    })
    .map_err(explain)
}

fn read_file(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("Nothing was changed. {}: {e}", path.display()))
}

fn print_custom(custom: &CustomMode) {
    match &custom.blocked {
        _ if custom.on => println!("Custom Mode is on"),
        Some(reason) => println!("Custom Mode is off: {reason}"),
        None => println!("Custom Mode is off"),
    }
    for preset in &custom.presets.presets {
        let mark = if preset.name == custom.presets.active {
            " (selected)"
        } else {
            ""
        };
        println!("\n{}{mark}", preset.name);
        for (id, value) in &preset.limits {
            let unit = names::unit(id);
            println!(
                "  {id:<17} {:<7} {}",
                format!("{value}{unit}"),
                names::limit(id, "")
            );
        }
    }
}

fn print_status(status: &Status) {
    let m = &status.machine;
    println!("{} ({}), BIOS {}", m.model, m.machine_type, m.bios);
    println!("{}, generation {}", m.series, m.generation);

    println!("\nFeatures");
    for f in &status.features {
        println!("  {:<21} {:<12} [{}]", f.id, f.value, f.values().join(", "));
    }

    if !status.limits.is_empty() {
        println!("\nCustom Mode limits");
    }
    for l in &status.limits {
        let range = match l.range {
            Some(r) => format!("{}..{}", r.min, r.max),
            None => "fixed".into(),
        };
        println!(
            "  {:<17} {:>7}  {range:<9} {}",
            l.id,
            format!("{}{}", l.value, names::unit(&l.id)),
            l.name()
        );
    }

    println!("\nSensors");
    for f in &status.fans {
        let max = f.max_rpm.map_or(String::new(), |m| format!(" of {m}"));
        println!("  {:<15} {}{max} RPM", names::sensor(&f.name), f.rpm);
    }
    for t in &status.temperatures {
        match t.celsius {
            Some(celsius) => println!("  {:<15} {celsius:.0} °C", names::sensor(&t.name)),
            None => println!("  {:<15} inactive", names::sensor(&t.name)),
        }
    }
    if let Some(b) = &status.battery {
        print!(
            "  {:<15} {}%, {}",
            "Battery", b.charge.percent, b.charge.status
        );
        if let Some(watts) = b.charge.watts.filter(|w| *w != 0.0) {
            print!(", {watts:+.1} W");
        }
        if let Some(health) = b.charge.health_percent {
            print!(", health {health:.0}%");
        }
        if let Some(cycles) = b.charge.cycles {
            print!(", {cycles} cycles");
        }
        println!();
        if let Some(adapter) = &b.adapter {
            let state = if adapter.connected {
                "connected"
            } else {
                "disconnected"
            };
            println!("  {:<15} {state}", "AC adapter");
        }
    }

    for p in &status.problems {
        eprintln!("warning: {p}");
    }
}

fn rgb_preset(text: &str) -> Result<i32, String> {
    match text {
        "off" => Ok(0),
        "1" | "2" | "3" | "4" => text.parse().map_err(|_| text.to_owned()),
        _ => Err("choose off, 1, 2, 3 or 4".into()),
    }
}

fn on_or_off(text: &str) -> Result<bool, String> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("choose on or off".into()),
    }
}

fn print_rgb(keyboard: &RgbKeyboard) {
    let selected = match keyboard.selected {
        _ if !keyboard.sent => "Nothing was sent to the keyboard yet".to_owned(),
        0 => "Last sent: Off".to_owned(),
        preset => format!("Last sent: Preset {preset}"),
    };
    println!("{selected}. The keyboard cannot report what it shows.\n");
    for (index, preset) in keyboard.presets.iter().enumerate() {
        let effect = names::rgb_effect(preset.effect);
        let brightness = names::rgb_brightness(preset.brightness);
        let mut details = vec![format!("brightness {brightness}")];
        if preset.effect != RgbEffect::Static {
            details.push(format!("speed {}", names::rgb_speed(preset.speed)));
        }
        if preset.effect.has_colors() {
            details.extend(preset.zones.map(String::from));
        }
        println!(
            "  Preset {}  {effect:<10} {}",
            index + 1,
            details.join(", ")
        );
    }
}

fn print_lighting(lighting: &Lighting) {
    println!(
        "Profile {}, brightness {} of {}",
        lighting.profile, lighting.brightness, lighting.max_brightness
    );
    println!(
        "{} layout, {}x{}, {} zones",
        lighting.layout,
        lighting.columns,
        lighting.rows,
        lighting.keys.len()
    );
    if let Some(on) = lighting.logo {
        println!("Logo on the lid: {}", if on { "on" } else { "off" });
    }
    println!("\nEffects");
    for effect in &lighting.effects {
        let colors = match effect.color_mode {
            ColorMode::Random => "Random Color".to_owned(),
            _ => effect
                .colors
                .iter()
                .map(|color| String::from(*color))
                .collect::<Vec<_>>()
                .join(" "),
        };
        println!(
            "  {:<15} {} zones, speed {}  {colors}",
            names::effect(effect.kind),
            effect.keys.len(),
            effect.speed
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_is_turned_on_or_off() {
        let state = |arguments: &[&str]| match Cli::try_parse_from(arguments).ok()?.command {
            Command::Lighting {
                change: Some(LightingCommand::Logo { state }),
                ..
            } => Some(state),
            _ => None,
        };
        assert_eq!(state(&["llt", "lighting", "logo", "on"]), Some(true));
        assert_eq!(state(&["llt", "lighting", "logo", "off"]), Some(false));
        assert_eq!(state(&["llt", "lighting", "logo", "maybe"]), None);
        assert_eq!(state(&["llt", "lighting", "logo"]), None);
    }
}
