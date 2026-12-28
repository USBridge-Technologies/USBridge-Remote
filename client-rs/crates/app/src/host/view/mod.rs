//! The machine's pages as lists of rows. One component draws every page; a
//! row's `id` says what it is about.

mod equipment;
mod setup;

use usbridge_core::api::types::EndpointCount;

pub use equipment::{DRIVE_MODES, MonitorAct, SOUND_VERSIONS, identity_choices, monitor_menu, network_mode, network_modes, preset_name, snapshots};
pub use setup::{address_of, events_text, networks};

use super::{Facts, Host, devices};
use crate::ui::{Asked, Control, HostPage, Level, Look, Sign};

/// Of a row's menu. A switch shows what is set and turns it over.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub text: String,
    pub sign: Sign,
    pub switch: Option<bool>,
    pub danger: bool,
    pub locked: bool,
}

impl Entry {
    fn new(text: &str) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
    fn danger(self) -> Self {
        Self { danger: true, ..self }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tag {
    pub text: String,
    pub lit: bool,
    /// Data from the computer to the KVM.
    pub outgoing: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Action {
    pub id: String,
    pub text: String,
    pub strong: bool,
    pub danger: bool,
    pub locked: bool,
    /// Only opens a text to read.
    pub explains: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub look: Look,
    pub sign: Sign,
    pub title: String,
    pub note: String,
    pub detail: String,
    /// Of what a KVM would have here.
    pub example: bool,
    pub warning: String,
    pub tags: Vec<Tag>,
    pub control: Control,
    pub on: bool,
    pub locked: bool,
    pub asked: Asked,
    pub value: String,
    pub unit: String,
    pub options: Vec<String>,
    pub choice: usize,
    pub actions: Vec<Action>,
    pub menu: Vec<Entry>,
    /// How much is taken, in percent.
    pub share: Option<f32>,
    pub level: Level,
}

/// A choice for a whole section, beside its title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picker {
    pub id: String,
    pub options: Vec<String>,
    pub choice: usize,
    pub locked: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub count: String,
    pub picker: Option<Picker>,
    pub actions: Vec<Action>,
    /// What is taken of something, in percent and in words.
    pub usage: Option<(f32, String)>,
    /// Closed at first on a phone.
    pub folds: bool,
    pub rows: Vec<Row>,
}

impl Action {
    fn new(id: impl Into<String>, text: &str) -> Self {
        Self { id: id.into(), text: text.into(), ..Default::default() }
    }
    fn strong(self) -> Self {
        Self { strong: true, ..self }
    }
    fn danger(self) -> Self {
        Self { danger: true, ..self }
    }
    fn locked(self, locked: bool) -> Self {
        Self { locked, ..self }
    }
}

impl Row {
    fn new(look: Look, id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { look, id: id.into(), title: title.into(), ..Default::default() }
    }
    fn device(sign: Sign, id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { sign, ..Self::new(Look::Device, id, title) }
    }
    fn status(title: impl Into<String>, note: impl Into<String>) -> Self {
        Self::new(Look::Status, "", title).note(note)
    }
    fn hint(note: impl Into<String>) -> Self {
        Self::new(Look::Hint, "", "").note(note)
    }
    /// The note is what the empty box says.
    fn text(id: impl Into<String>, title: &str, value: impl Into<String>, note: &str) -> Self {
        Self { asked: Asked::Text, value: value.into(), ..Self::new(Look::Setting, id, title).note(note) }
    }
    fn password(id: &str, title: &str, value: impl Into<String>, note: &str) -> Self {
        Self { asked: Asked::Password, ..Self::text(id, title, value, note) }
    }
    fn choice(id: impl Into<String>, title: impl Into<String>, options: Vec<String>, choice: usize) -> Self {
        Self { asked: Asked::Choice, ..Self::new(Look::Setting, id, title).options(options, choice) }
    }
    fn note(self, note: impl Into<String>) -> Self {
        Self { note: note.into(), ..self }
    }
    fn detail(self, detail: impl Into<String>) -> Self {
        Self { detail: detail.into(), ..self }
    }
    fn tag(mut self, text: impl Into<String>, lit: bool) -> Self {
        self.tags.push(Tag { text: text.into(), lit, outgoing: false });
        self
    }
    /// What it takes of the KVM's USB port; each way has its colour when it is on.
    fn takes(mut self, cost: &EndpointCount) -> Self {
        if !self.on {
            return self.tag(endpoints(cost), false);
        }
        let (input, output) = shares(cost);
        self.tags.extend([(input, false), (output, true)].into_iter().filter(|(text, _)| !text.is_empty()).map(|(text, outgoing)| Tag { text, lit: true, outgoing }));
        self
    }
    fn switch(self, on: bool) -> Self {
        Self { control: Control::Switch, on, ..self }
    }
    fn radio(self, on: bool) -> Self {
        Self { control: Control::Radio, on, ..self }
    }
    fn options(self, options: Vec<String>, choice: usize) -> Self {
        Self { options, choice, ..self }
    }
    fn menu(self, menu: impl Into<Vec<Entry>>) -> Self {
        Self { menu: menu.into(), ..self }
    }
    fn actions(self, actions: impl Into<Vec<Action>>) -> Self {
        Self { actions: actions.into(), ..self }
    }
    fn locked(self, locked: bool) -> Self {
        Self { locked, ..self }
    }
    /// It takes a KVM.
    fn offer() -> Self {
        Self::new(Look::Offer, "", "")
    }
    fn example(self) -> Self {
        Self { example: true, ..self }
    }
}

impl Section {
    fn new(title: &str, rows: Vec<Row>) -> Self {
        Self { title: title.into(), rows, ..Default::default() }
    }
}

fn texts(all: &[&str]) -> Vec<String> {
    all.iter().map(|t| (*t).to_owned()).collect()
}

fn first<'a>(texts: &[&'a str]) -> &'a str {
    texts.iter().find(|t| !t.is_empty()).copied().unwrap_or_default()
}

/// Bytes in the unit that fits.
pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 1024.0 {
            return if unit == "B" { format!("{bytes} B") } else { format!("{value:.1} {unit}") };
        }
        value /= 1024.0;
    }
    format!("{value:.1} TB")
}

/// "2 IN" and "1 OUT"; nothing for a way that is not used.
fn shares(count: &EndpointCount) -> (String, String) {
    let share = |many: u32, way: &str| if many == 0 { String::new() } else { format!("{many} {way}") };
    (share(count.input, "IN"), share(count.output, "OUT"))
}

/// "2 IN · 1 OUT"
fn endpoints(count: &EndpointCount) -> String {
    devices::endpoints(count).replace(" + ", " · ")
}

pub fn sections(host: &Host, page: HostPage) -> Vec<Section> {
    let facts = &host.facts;
    let mut all = match page {
        HostPage::Control | HostPage::Benchmark => Vec::new(),
        HostPage::Overview => equipment::overview(host),
        HostPage::Usb => equipment::passthrough(host),
        HostPage::Storage => equipment::storage(host),
        HostPage::Profile => equipment::profile(host),
        HostPage::Network => setup::network(host),
        HostPage::System => setup::system(facts),
        HostPage::SdCard => setup::card(host),
        HostPage::Events => setup::events(facts),
    };
    all.retain(|s| !s.rows.is_empty() || s.picker.is_some());
    all
}

/// What the KVM's USB port carries, and what takes how much of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Port {
    pub used: EndpointCount,
    pub budget: EndpointCount,
    /// Each with its share in and out.
    pub users: Vec<(String, (String, String))>,
}

pub fn port(facts: &Facts) -> Option<Port> {
    let port = facts.devices.usb_endpoints.as_ref()?;
    let users = port.functions.iter().filter(|f| f.input + f.output > 0);
    let share = |f: &usbridge_core::api::types::EndpointUse| shares(&EndpointCount { input: f.input, output: f.output });
    Some(Port { used: port.used.clone(), budget: port.budget.clone(), users: users.map(|f| (equipment::function_name(&f.kind).to_owned(), share(f))).collect() })
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::{Device, DeviceInfo};

    use super::*;

    pub fn device(kind: &str, name: &str) -> Device {
        Device { kind: kind.into(), name: name.into(), status: "connected".into(), ..Default::default() }
    }

    pub fn host(os: &str, devices: Vec<Device>) -> Host {
        Host { facts: Facts { devices: DeviceInfo { agent_os: os.into(), devices, ..Default::default() }, ..Default::default() }, ..Default::default() }
    }

    pub fn row(sections: &[Section], id: &str) -> Row {
        sections.iter().flat_map(|s| &s.rows).find(|r| r.id == id).unwrap_or_else(|| panic!("no row {id}")).clone()
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!([size(5), size(3 << 30), size(5 << 40)], ["5 B", "3.0 GB", "5.0 TB"]);
    }
}
