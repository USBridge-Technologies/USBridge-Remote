//! This computer's microphone, MIDI inputs and cameras on their way to the
//! machine: which of them are wanted there, and which are in use for it.

use std::{collections::{BTreeSet, HashMap}, sync::{Arc, Mutex}};

use usbridge_core::{api::{AgentClient, ApiError}, connection::SavedConnection, settings::Microphone};
use usbridge_stream::uplink::{Capture, Input, Inputs, SUPPORTED, Source, Takes, inputs};

use crate::{app::{App, lock}, host::devices::{self, Kind, Profile}, pages};

/// Keys as rows and settings have them; the others end in the device's id.
pub const MICROPHONE: &str = "mic";
pub const MIDI: &str = "midi:";
pub const CAMERA: &str = "cam:";

/// Longer names would push the row's switch away.
const LONGEST_NAME: usize = 32;

/// What becomes of a key's device there.
fn needs(key: &str) -> Takes {
    if key == MICROPHONE {
        Takes::MICROPHONE
    } else if key.starts_with(MIDI) {
        Takes::MIDI
    } else {
        Takes::CAMERA
    }
}

/// How the device counts for a KVM's profile.
pub fn kind(needs: Takes) -> Kind {
    if needs == Takes::MICROPHONE { Kind::Sound } else { Kind::Other }
}

/// What the page about devices shows of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Here {
    /// What this system can capture.
    pub supported: Takes,
    pub inputs: Inputs,
    pub on: BTreeSet<String>,
    /// `None` for whichever the system uses.
    pub microphone: Option<Microphone>,
    /// `None` while nothing is streamed.
    pub takes: Option<Takes>,
    /// `None` until the machine has said it.
    pub profile: Option<Profile>,
}

impl Here {
    /// Why the machine cannot be given such a device.
    pub fn refusal(&self, needs: Takes, on_kvm: bool) -> Option<&'static str> {
        if self.profile.is_some_and(|profile| !profile.allows(kind(needs))) {
            return Some("Not part of the current device profile.");
        }
        let lacks = self.takes.is_some_and(|takes| !takes.contains(needs));
        lacks.then_some(if on_kvm { "This KVM's software does not support this yet." } else { "Needs USBridge Streamer on the machine." })
    }

    /// The names to choose from and which is chosen. One that is unplugged
    /// stays in the list while it is the choice.
    pub fn microphones(&self) -> (Vec<String>, usize) {
        let mut names = vec!["Auto".to_owned()];
        for input in self.offered() {
            let name = shortened(&input.name);
            let same = names.iter().filter(|n| **n == name || n.starts_with(&format!("{name} ("))).count();
            names.push(if same == 0 { name } else { format!("{name} ({})", same + 1) });
        }
        let chosen = self.microphone.as_ref().and_then(|m| self.offered().position(|i| i.id == m.id));
        (names, chosen.map_or(0, |i| i + 1))
    }

    fn offered(&self) -> impl Iterator<Item = Input> {
        let all = &self.inputs.microphones;
        let gone = self.microphone.iter().filter(|m| all.iter().all(|i| i.id != m.id)).map(|m| Input { id: m.id.clone(), name: m.name.clone() });
        all.iter().cloned().chain(gone)
    }
}

fn shortened(name: &str) -> String {
    if name.chars().count() <= LONGEST_NAME {
        return name.into();
    }
    name.chars().take(LONGEST_NAME - 1).chain(['…']).collect()
}

#[derive(Default)]
struct State {
    /// Whose choices these are.
    machine: String,
    on: BTreeSet<String>,
    inputs: Inputs,
    takes: Option<Takes>,
    /// `None` until it is known: a KVM that passes for a plain keyboard must
    /// not show anything else, not even for a moment.
    profile: Option<Profile>,
}

impl State {
    /// What is to be in use now.
    fn wanted(&self, microphone: Option<&Microphone>) -> Vec<(String, Source)> {
        let (Some(takes), Some(profile)) = (self.takes, self.profile) else { return Vec::new() };
        let there = |all: &[Input], id: &str| all.iter().any(|i| i.id == id).then(|| id.to_owned());
        let source = |key: &String| {
            let needs = needs(key);
            if !takes.contains(needs) || !profile.allows(kind(needs)) {
                return None;
            }
            let source = if let Some(id) = key.strip_prefix(MIDI) {
                Source::Midi(there(&self.inputs.midi, id)?)
            } else if let Some(id) = key.strip_prefix(CAMERA) {
                Source::Camera(there(&self.inputs.cameras, id)?)
            } else {
                Source::Microphone(microphone.map(|m| m.id.clone()).unwrap_or_default())
            };
            Some((key.clone(), source))
        };
        self.on.iter().filter_map(source).collect()
    }
}

#[derive(Default)]
pub struct Uplinks {
    state: Mutex<State>,
    /// Held while devices are opened and closed, which takes a while.
    running: Mutex<HashMap<Source, Capture>>,
}

pub fn here(app: &App) -> Here {
    let state = lock(&app.uplinks.state);
    Here { supported: SUPPORTED, inputs: state.inputs.clone(), on: state.on.clone(), microphone: app.settings().microphone, takes: state.takes, profile: state.profile }
}

/// A session with a machine begins, with what it was given the last time.
pub fn meet(app: &App, connection: &SavedConnection) {
    let machine = connection.place().to_owned();
    let on = app.settings().uplinks.get(&machine).cloned().unwrap_or_default();
    *lock(&app.uplinks.state) = State { machine, on, ..State::default() };
}

async fn profile(agent: Option<&AgentClient>) -> Result<Profile, ApiError> {
    let Some(agent) = agent else { return Ok(Profile::Full) };
    if !devices::is_kvm(&agent.device_info().await?) {
        return Ok(Profile::Full);
    }
    match agent.usb_identity().await {
        Ok(identity) => Ok(Profile::of(&identity.profile)),
        // From before there were profiles.
        Err(ApiError::Unsupported) => Ok(Profile::Full),
        Err(error) => Err(error),
    }
}

/// The stream runs.
pub fn resume(app: &Arc<App>) {
    let (Some(media), Some(target)) = (app.remote.media(), app.remote.target()) else { return };
    let wishes = {
        let mut state = lock(&app.uplinks.state);
        state.takes = Some(media.takes());
        !state.on.is_empty()
    };
    if SUPPORTED.is_empty() {
        return;
    }
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        match profile(target.agent.as_ref()).await {
            Ok(profile) => lock(&app.uplinks.state).profile = Some(profile),
            Err(error) => return tracing::warn!(target: "uplink", %error, "the KVM's profile is not known, nothing is sent"),
        }
        if wishes {
            look(&app).await;
            settle(&app);
        }
    });
}

/// The stream is over: nothing here stays switched on for nobody.
pub fn stop(app: &Arc<App>) {
    lock(&app.uplinks.state).takes = None;
    settle(app);
}

/// Asks the system anew what is connected.
pub async fn look(app: &Arc<App>) {
    if !SUPPORTED.is_empty() && let Ok(found) = tokio::task::spawn_blocking(inputs).await {
        lock(&app.uplinks.state).inputs = found;
    }
}

pub fn set_profile(app: &Arc<App>, profile: Profile) {
    lock(&app.uplinks.state).profile = Some(profile);
    settle(app);
}

/// Switches a device over and remembers it for this machine. Returns whether
/// it is on.
pub fn toggle(app: &Arc<App>, key: &str) -> bool {
    let (machine, on) = {
        let mut state = lock(&app.uplinks.state);
        let on = !state.on.remove(key);
        if on {
            state.on.insert(key.into());
        }
        (state.machine.clone(), on)
    };
    app.change_settings(|s| {
        // One that failed to open is off now, but still remembered.
        let saved = s.uplinks.entry(machine).or_default();
        if on { saved.insert(key.into()) } else { saved.remove(key) };
        s.uplinks.retain(|_, keys| !keys.is_empty());
    });
    settle(app);
    on
}

pub fn choose_microphone(app: &Arc<App>, index: usize) {
    let input = index.checked_sub(1).and_then(|i| here(app).offered().nth(i));
    app.change_settings(|s| s.microphone = input.map(|Input { id, name }| Microphone { id, name }));
    settle(app);
}

/// Opens and closes devices until those in use are the ones wanted.
fn settle(app: &Arc<App>) {
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let mut running = lock(&app.uplinks.running);
        // Read under the lock: the last one to come has the last word.
        let microphone = app.settings().microphone;
        let wanted = lock(&app.uplinks.state).wanted(microphone.as_ref());
        running.retain(|source, capture| capture.runs() && wanted.iter().any(|(_, w)| w == source));
        for (key, source) in wanted {
            if running.contains_key(&source) {
                continue;
            }
            let to = app.me();
            let send = move |piece: usbridge_stream::uplink::Piece| to.upgrade().and_then(|app| app.remote.media()).is_some_and(|media| media.send(piece));
            match Capture::start(&source, send) {
                Ok(capture) => {
                    tracing::info!(target: "uplink", ?source, "in use for the machine");
                    running.insert(source, capture);
                }
                Err(error) => {
                    tracing::warn!(target: "uplink", ?source, %error, "could not be used");
                    lock(&app.uplinks.state).on.remove(&key);
                    app.notify(error.to_string());
                }
            }
        }
        drop(running);
        app.on_ui(pages::host::show_uplinks);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(id: &str, name: &str) -> Input {
        Input { id: id.into(), name: name.into() }
    }

    fn state(on: &[&str]) -> State {
        State {
            on: on.iter().map(|k| (*k).to_owned()).collect(),
            inputs: Inputs { microphones: Vec::new(), midi: vec![input("Keys#0", "Keys")], cameras: vec![input("c", "Webcam")] },
            takes: Some(Takes::all()),
            profile: Some(Profile::Full),
            ..State::default()
        }
    }

    #[test]
    fn only_what_is_there_and_allowed_is_used() {
        let sources = |state: &State| state.wanted(None).into_iter().map(|(_, s)| s).collect::<Vec<_>>();
        let mut all = state(&["mic", "midi:Keys#0", "midi:gone", "cam:c"]);
        let every = [Source::Camera("c".into()), Source::Microphone(String::new()), Source::Midi("Keys#0".into())];
        assert_eq!(sources(&all), every);
        all.profile = Some(Profile::KeyboardMouseSound);
        assert_eq!(sources(&all), [Source::Microphone(String::new())]);
        all.profile = Some(Profile::Tablet);
        assert!(sources(&all).is_empty());
        (all.profile, all.takes) = (Some(Profile::Full), Some(Takes::MIDI));
        assert_eq!(sources(&all), [Source::Midi("Keys#0".into())]);
        all.takes = None;
        assert!(sources(&all).is_empty(), "nothing records without a stream");
        (all.takes, all.profile) = (Some(Takes::all()), None);
        assert!(sources(&all).is_empty(), "nor before it is known what the KVM passes for");
        let here = Here { profile: Some(Profile::KeyboardMouseSound), ..Here::default() };
        assert!(here.refusal(Takes::MIDI, true).is_some() && here.refusal(Takes::MICROPHONE, true).is_none());
    }

    #[test]
    fn a_chosen_microphone_stays_chosen_while_it_is_away() {
        let long = "Headset Microphone (Jabra Evolve2 65)";
        let mut here = Here { inputs: Inputs { microphones: vec![input("a", long), input("b", long)], ..Default::default() }, ..Default::default() };
        let (names, chosen) = here.microphones();
        assert_eq!((names[0].as_str(), chosen), ("Auto", 0));
        assert!(names[1].ends_with('…') && names[2].ends_with("(2)") && names[1].chars().count() == LONGEST_NAME);
        here.microphone = Some(Microphone { id: "x".into(), name: "USB Mic".into() });
        assert_eq!((here.microphones().0[3].as_str(), here.microphones().1), ("USB Mic", 3));
        here.microphone = Some(Microphone { id: "b".into(), name: long.into() });
        assert_eq!((here.microphones().0.len(), here.microphones().1), (3, 2));
    }

    #[test]
    fn a_machine_that_cannot_take_it_says_what_it_needs() {
        let mut here = Here::default();
        assert_eq!(here.refusal(Takes::CAMERA, false), None, "not known before it streams");
        here.takes = Some(Takes::MIDI);
        assert_eq!(here.refusal(Takes::MIDI, false), None);
        assert!(here.refusal(Takes::CAMERA, false).unwrap().contains("Streamer") && here.refusal(Takes::CAMERA, true).unwrap().contains("KVM"));
    }
}
