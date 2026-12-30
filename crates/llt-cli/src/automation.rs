use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

use clap::Subcommand;
use futures_util::StreamExt;
use serde_json::Value;
use zbus::{Connection, DBusError, fdo};

type Outcome<T> = Result<T, String>;

#[derive(Subcommand)]
pub enum AutomationCommand {
    #[command(about = "List the actions and quick actions", visible_alias = "l")]
    List {
        #[arg(long, help = "Print JSON")]
        json: bool,
    },
    #[command(about = "Run the steps of an action now and wait until they are done")]
    Run {
        #[arg(help = "Name of the action")]
        name: String,
    },
    #[command(about = "Print all actions as JSON, for example to save them in a file")]
    Export,
    #[command(about = "Replace all actions with those in a JSON file")]
    Import {
        #[arg(help = "JSON file from `llt automation export`")]
        file: PathBuf,
        #[arg(long, help = "Do not ask, even if the actions can start programs")]
        yes: bool,
    },
}

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit.Agent1",
    default_service = "io.github.LinuxLegionToolkit.Agent",
    default_path = "/io/github/LinuxLegionToolkit/Agent"
)]
trait Agent {
    fn get_rules(&self) -> zbus::Result<String>;
    fn save_rules(&self, rules: &str) -> zbus::Result<String>;
    fn run_rule(&self, name: &str) -> zbus::Result<u64>;
    #[zbus(signal)]
    fn run_changed(&self, run: String) -> zbus::Result<()>;
}

fn explain(e: zbus::Error) -> String {
    match e {
        zbus::Error::FDO(e)
            if matches!(
                *e,
                fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
            ) =>
        {
            "The automation service is not running. It starts when you log in to the desktop."
                .into()
        }
        zbus::Error::FDO(e) => e
            .description()
            .unwrap_or("The automation service refused the request.")
            .to_owned(),
        e => e.to_string(),
    }
}

pub fn run(command: AutomationCommand) -> Outcome<()> {
    zbus::block_on(async {
        let session = Connection::session().await.map_err(explain)?;
        let agent = AgentProxy::new(&session).await.map_err(explain)?;
        match command {
            AutomationCommand::List { json: true } | AutomationCommand::Export => {
                let rules = parse(&agent.get_rules().await.map_err(explain)?)?;
                println!("{rules:#}");
                Ok(())
            }
            AutomationCommand::List { json: false } => {
                print!(
                    "{}",
                    list(&parse(&agent.get_rules().await.map_err(explain)?)?)
                );
                Ok(())
            }
            AutomationCommand::Run { name } => run_rule(&agent, &name).await,
            AutomationCommand::Import { file, yes } => import(&agent, &file, yes).await,
        }
    })
}

async fn run_rule(agent: &AgentProxy<'_>, name: &str) -> Outcome<()> {
    let mut changes = agent.receive_run_changed().await.map_err(explain)?;
    let id = agent.run_rule(name).await.map_err(explain)?;
    while let Some(change) = changes.next().await {
        let run = parse(change.args().map_err(explain)?.run())?;
        if run["id"] != id || run["state"] == "running" {
            continue;
        }
        for step in items(&run["steps"]) {
            let name = text(&step["step"]);
            match (step["error"].as_str(), step["result"].as_str()) {
                (Some(error), _) => println!("failed  {name}: {error}"),
                (None, Some(result)) => println!("done    {name}: {result}"),
                (None, None) => println!("done    {name}"),
            }
        }
        return match run["state"].as_str() {
            Some("done") => Ok(()),
            _ => Err(run["message"]
                .as_str()
                .unwrap_or("Not all steps worked.")
                .to_owned()),
        };
    }
    Err("The automation service stopped before the action was done.".into())
}

async fn import(agent: &AgentProxy<'_>, file: &PathBuf, yes: bool) -> Outcome<()> {
    let rules = fs::read_to_string(file)
        .map_err(|e| format!("Nothing was changed. {}: {e}", file.display()))?;
    let programs = started_programs(&parse(&rules)?);
    if !programs.is_empty() && !yes {
        println!("These actions can start programs:\n{programs}");
        if !confirmed("Import them?")? {
            return Err("Nothing was changed.".into());
        }
    }
    let warnings = agent.save_rules(&rules).await.map_err(explain)?;
    for warning in items(&parse(&warnings)?) {
        eprintln!(
            "warning: {}: {}",
            text(&warning["rule"]),
            text(&warning["message"])
        );
    }
    Ok(())
}

fn confirmed(question: &str) -> Outcome<bool> {
    let failed = |e: io::Error| format!("Nothing was changed. {e}");
    if !io::stdin().is_terminal() {
        return Err("Nothing was changed. Add --yes to import without a question.".into());
    }
    print!("{question} [y/N] ");
    io::stdout().flush().map_err(failed)?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer).map_err(failed)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn parse(text: &str) -> Outcome<Value> {
    serde_json::from_str(text).map_err(|e| format!("The answer was not valid: {e}."))
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn started_programs(rules: &Value) -> String {
    let mut lines = String::new();
    for rule in items(&rules["rules"]) {
        for step in items(&rule["steps"]) {
            if step["type"] == "program" {
                let name = text(&rule["name"]);
                lines += &format!("  {name}: {}\n", step["command"]);
            }
        }
    }
    lines
}

fn list(document: &Value) -> String {
    let rules = items(&document["rules"]);
    if rules.is_empty() {
        return "There are no actions yet.\n".into();
    }
    let mut lines = String::new();
    if document["enabled"] == false {
        lines += "Automation is turned off. Actions only run when you start them.\n\n";
    }
    for rule in rules {
        let triggers = items(&rule["triggers"]);
        let mark = if triggers.is_empty() {
            " (quick action)"
        } else if rule["enabled"] == false {
            " (off)"
        } else {
            ""
        };
        lines += &format!("{}{mark}\n", text(&rule["name"]));
        let word = if rule["match"] == "any" { "or" } else { "and" };
        for (index, trigger) in triggers.iter().enumerate() {
            let word = if index == 0 { "when" } else { word };
            lines += &format!("  {word:<5} {}\n", summary(trigger));
        }
        for step in items(&rule["steps"]) {
            lines += &format!("  {:<5} {}\n", "do", summary(step));
        }
    }
    lines
}

fn summary(item: &Value) -> String {
    let Some(fields) = item.as_object() else {
        return String::new();
    };
    let values = fields
        .iter()
        .filter(|(name, _)| *name != "type")
        .map(|(_, value)| match value {
            Value::Array(items) if items.is_empty() => String::new(),
            Value::String(text) => text.clone(),
            value => value.to_string(),
        });
    std::iter::once(text(&item["type"]).to_owned())
        .chain(values)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rules_are_listed_in_plain_text() {
        let document = json!({ "version": 1, "enabled": true, "rules": [
            {
                "name": "Evening", "enabled": false, "match": "any",
                "triggers": [
                    { "type": "time", "at": "21:30", "days": [] },
                    { "type": "battery-below", "percent": 20 }
                ],
                "steps": [{ "type": "program", "command": ["ls", "a b"] }]
            },
            { "name": "Dim", "steps": [{ "type": "screen-brightness", "percent": 5 }] }
        ]});
        assert_eq!(
            list(&document),
            "Evening (off)\n  when  time 21:30\n  or    battery-below 20\n  \
             do    program [\"ls\",\"a b\"]\n\
             Dim (quick action)\n  do    screen-brightness 5\n"
        );
        assert_eq!(started_programs(&document), "  Evening: [\"ls\",\"a b\"]\n");
        assert_eq!(list(&json!({ "rules": [] })), "There are no actions yet.\n");
    }
}
