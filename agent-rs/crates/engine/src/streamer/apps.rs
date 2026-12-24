//! What clients can start on this computer: one list for every streamer.

use std::{fs, io::{self, ErrorKind}};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use usbridge_agent_admin::types::{HostApp, Step};

use super::{StreamerError, kind::{Family, Places}};
use crate::files;

#[derive(Default, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    apps: Vec<HostApp>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

fn at_first() -> Vec<HostApp> {
    let mut apps = vec![HostApp { name: "Desktop".into(), image_path: "desktop.png".into(), ..Default::default() }];
    if cfg!(windows) {
        apps.push(HostApp {
            name: "Steam Big Picture".into(),
            detached: vec!["steam://open/bigpicture".into()],
            prep_cmd: vec![Step { undo: "steam://close/bigpicture".into(), ..Default::default() }],
            image_path: "steam.png".into(),
            ..Default::default()
        });
    }
    apps
}

fn read(places: &Places) -> Result<Option<List>, StreamerError> {
    match fs::read(places.apps()) {
        Ok(text) => Ok(Some(serde_json::from_slice(&text).map_err(io::Error::from)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn load(places: &Places) -> Result<Vec<HostApp>, StreamerError> {
    Ok(read(places)?.map_or_else(at_first, |l| l.apps))
}

pub fn save(places: &Places, apps: Vec<HostApp>) -> Result<(), StreamerError> {
    if apps.iter().any(|a| a.name.trim().is_empty()) {
        return Err(StreamerError::NamelessApp);
    }
    let mut list = read(places).ok().flatten().unwrap_or_default();
    list.apps = apps;
    list.other.entry("env").or_insert(json!({}));
    Ok(files::replace(&places.apps(), &serde_json::to_vec_pretty(&list).map_err(io::Error::from)?)?)
}

/// Sunshine had a list of its own once. A streamer offers only what is in the
/// file, so the first list is written, too.
pub fn adopt(places: &Places) {
    let old = places.data(Family::Sunshine).join("apps.json");
    if !places.apps().exists() && fs::read(&old).is_ok_and(|text| serde_json::from_slice::<List>(&text).is_ok()) {
        let _ = fs::copy(old, places.apps());
    }
    if !places.apps().exists() && let Err(error) = save(places, at_first()) {
        tracing::warn!(target: "streamer", %error, "could not write the first list of apps");
    }
}

/// `scheme://…` is not a program: the shell has to open it.
fn shell(command: &str) -> String {
    let command = command.trim();
    let is_url = command.split_once("://").is_some_and(|(scheme, _)| scheme.len() > 1 && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b)));
    if cfg!(windows) && is_url { format!("start \"\" \"{command}\"") } else { command.to_owned() }
}

/// The list the way Punktfunk has it.
fn translated(apps: &[HostApp]) -> Vec<Value> {
    apps.iter().zip(1..).map(|(app, id)| {
        let own = app.cmd.trim();
        let mut command = shell(if own.is_empty() { app.detached.first().map_or("", String::as_str) } else { own });
        if !command.is_empty() && !app.working_dir.is_empty() {
            command = if cfg!(windows) { format!("cd /d \"{}\" && {command}", app.working_dir) } else { format!("cd '{}' && {command}", app.working_dir.replace('\'', r"'\''")) };
        }
        let mut item = json!({ "id": id, "title": app.name });
        if command.is_empty() {
            item["icon"] = "monitor".into();
        } else {
            if command.to_lowercase().contains("steam") {
                item["icon"] = "steam".into();
            }
            item["cmd"] = command.into();
        }
        let steps: Vec<_> = app.prep_cmd.iter().filter(|s| !s.start.is_empty() || !s.undo.is_empty()).map(|s| {
            json!({ "do": shell(if s.start.is_empty() { "exit 0" } else { &s.start }), "undo": shell(&s.undo) })
        }).collect();
        if !steps.is_empty() {
            item["prep"] = steps.into();
        }
        item
    }).collect()
}

/// Punktfunk reads its list anew each time.
pub fn write_for_punktfunk(places: &Places) -> Result<(), StreamerError> {
    let Some(list) = read(places)? else { return Ok(()) };
    let text = serde_json::to_vec_pretty(&translated(&list.apps)).map_err(io::Error::from)?;
    Ok(files::replace(&places.data(Family::Punktfunk).join("apps.json"), &text)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_others_wrote() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().into(), program: "".into(), settings: "".into(), signalling: 0 };
        assert_eq!(load(&places).unwrap()[0].name, "Desktop");
        fs::write(places.apps(), r#"{"env":{"PATH":"x"},"version":2,"apps":[{"name":"Doom","cmd":"doom","elevated":"true","exit-timeout":"7","output":"a.log"}]}"#).unwrap();
        let mut apps = load(&places).unwrap();
        assert!(apps[0].elevated && apps[0].auto_detach && apps[0].exit_timeout == 7);
        apps.push(HostApp { name: "Editor".into(), ..Default::default() });
        save(&places, apps).unwrap();
        let written: Value = serde_json::from_slice(&fs::read(places.apps()).unwrap()).unwrap();
        assert_eq!((&written["env"]["PATH"], &written["version"], &written["apps"][0]["output"]), (&"x".into(), &2.into(), &"a.log".into()));
        assert!(save(&places, vec![HostApp::default()]).is_err());
        assert_eq!(load(&places).unwrap().len(), 2);
    }

    #[test]
    fn streamers_find_the_first_list_in_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().into(), program: "".into(), settings: "".into(), signalling: 0 };
        adopt(&places);
        let names = |places: &Places| read(places).unwrap().unwrap().apps.into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names(&places), at_first().into_iter().map(|a| a.name).collect::<Vec<_>>());
        save(&places, vec![HostApp { name: "Doom".into(), ..Default::default() }]).unwrap();
        adopt(&places);
        assert_eq!(names(&places), ["Doom"], "the user's own stays");
    }

    #[test]
    fn punktfunk_gets_commands_for_a_shell() {
        let apps = [
            HostApp { name: "Desktop".into(), ..Default::default() },
            HostApp { name: "Steam".into(), detached: vec!["steam://open".into()], working_dir: "/games".into(), prep_cmd: vec![Step { undo: "bye".into(), ..Default::default() }], ..Default::default() },
        ];
        let list = translated(&apps);
        assert_eq!((&list[0]["icon"], list[0].get("cmd")), (&"monitor".into(), None));
        let expected = if cfg!(windows) { r#"cd /d "/games" && start "" "steam://open""# } else { "cd '/games' && steam://open" };
        assert_eq!((&list[1]["cmd"], &list[1]["icon"], &list[1]["prep"][0]["do"]), (&expected.into(), &"steam".into(), &"exit 0".into()));
    }
}
