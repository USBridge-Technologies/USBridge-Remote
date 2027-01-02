//! The screens of the machine, and what can be done with each.

use usbridge_core::api::types::SystemDevice;


use crate::{
    host::{Facts, view::{Entry, Row, first}},
    session::choices::is_virtual,
    ui::Sign,
};

/// What a monitor's menu can do. The path says which one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorAct {
    StreamSettings,
    Enable(bool),
    MakeMain,
    VirtualMain(bool),
    Remove,
}

pub fn monitor_menu(monitor: &SystemDevice) -> Vec<(MonitorAct, Entry)> {
    let switch = |text, on, locked| Entry { switch: Some(on), locked, ..Entry::new(text) };
    let mut menu = vec![(MonitorAct::StreamSettings, Entry { sign: Sign::Video, ..Entry::new("Video settings") })];
    if !monitor.monitor_id.is_empty() {
        if let Some(on) = monitor.enabled {
            menu.push((MonitorAct::Enable(!on), switch("Enable display", on, false)));
        }
        if let Some(main) = monitor.monitor_primary {
            // One display is always the main one: another has to take over.
            menu.push((MonitorAct::MakeMain, switch("Main display", main, main || monitor.enabled == Some(false))));
        }
    }
    if is_virtual(&monitor.path) {
        // One that is a monitor of the system has the entry above.
        if let (Some(main), None) = (monitor.primary, monitor.monitor_primary) {
            menu.push((MonitorAct::VirtualMain(!main), switch("Main display", main, false)));
        }
        menu.push((MonitorAct::Remove, Entry { sign: Sign::Bin, ..Entry::new("Remove").danger() }));
    }
    menu
}

pub(super) fn screens(facts: &Facts) -> Vec<Row> {
    let several = facts.monitors.len() > 1;
    let row = |(i, m): (usize, &SystemDevice)| {
        let used = m.path == facts.video.device;
        let (title, name) = match m.path.strip_prefix("virtual:") {
            Some(size) => ("Virtual", size.replace('x', "×")),
            None => ("Physical", first(&[&m.name, &m.description, &m.path]).to_owned()),
        };
        // The number tells two of the same make apart.
        let mut row = Row::device(Sign::None, format!("monitor:{}", m.path), title).note(format!("{name} ({})", i + 1)).radio(used);
        if m.enabled == Some(false) {
            row = row.tag("Off", false);
        } else if m.monitor_primary.or(m.primary) == Some(true) {
            row = row.tag("Main", true);
        }
        row.menu(monitor_menu(m).into_iter().map(|(_, entry)| entry).collect::<Vec<_>>()).locked(!used && (!several || !m.connected))
    };
    facts.monitors.iter().enumerate().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_offers_what_it_can_do() {
        let acts = |m: &SystemDevice| monitor_menu(m).iter().map(|(act, _)| *act).collect::<Vec<_>>();
        let real = SystemDevice { path: "x".into(), monitor_id: "1".into(), enabled: Some(true), monitor_primary: Some(true), ..Default::default() };
        assert_eq!(acts(&real), [MonitorAct::StreamSettings, MonitorAct::Enable(false), MonitorAct::MakeMain]);
        let main = &monitor_menu(&real)[2].1;
        assert_eq!((main.switch, main.locked), (Some(true), true), "only another display can take over");
        let made = SystemDevice { path: "virtual:1x1@60".into(), primary: Some(false), ..Default::default() };
        assert_eq!(acts(&made), [MonitorAct::StreamSettings, MonitorAct::VirtualMain(true), MonitorAct::Remove]);
    }
}
