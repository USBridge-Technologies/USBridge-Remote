use std::{collections::HashSet, fmt::Write, sync::Arc};

use chrono::TimeDelta;
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use usbridge_core::{fleet::{self, Machine, Presence, Sample}, format};

use super::{machines::presence, on};
use crate::{app::App, model, ui::{AppWindow, Chart, Fleet, FleetRow, Gauge}};

const CHART_POINTS: usize = 60;

/// An SVG path through `values` (0 to 1), closed down to the baseline when `filled`.
pub fn path(values: ModelRc<f32>, width: f32, height: f32, filled: bool) -> SharedString {
    if values.row_count() < 2 || width <= 0.0 {
        return SharedString::default();
    }
    let step = width / (values.row_count() - 1) as f32;
    let mut out = String::with_capacity(values.row_count() * 14);
    for (i, value) in values.iter().enumerate() {
        // A pixel of room, so the line is not cut at 0 or 100%.
        let y = 1.0 + (1.0 - value.clamp(0.0, 1.0)) * (height - 2.0);
        let _ = write!(out, "{}{:.1} {y:.1} ", if i == 0 { 'M' } else { 'L' }, i as f32 * step);
    }
    if filled {
        let _ = write!(out, "L{width:.1} {height:.1} L0 {height:.1} Z");
    }
    out.into()
}

fn gauge(percent: Option<f32>, text: impl FnOnce(f32) -> String) -> Gauge {
    percent.map_or_else(Gauge::default, |p| Gauge { known: true, share: p, text: text(p).into() })
}

fn whole(percent: f32) -> String {
    format!("{percent:.0}%")
}

fn row(id: String, name: &str, machine: &Machine) -> FleetRow {
    let online = machine.presence.is_online();
    let m = machine.metrics.as_ref();
    let live = m.filter(|_| online);
    FleetRow {
        id: id.into(),
        name: name.into(),
        presence: presence(machine.presence),
        status: match machine.presence {
            Presence::Checking => "Checking…",
            Presence::Online => "Online",
            Presence::HighLoad => "High Load",
            Presence::Offline => "Offline",
        }
        .into(),
        version: m.filter(|m| !m.version.is_empty()).map(|m| format!("v{}", m.version.trim_start_matches('v'))).unwrap_or_default().into(),
        cpu: gauge(live.and_then(|m| m.cpu_percent), whole),
        memory: gauge(live.and_then(|m| fleet::percent(m.mem_used, m.mem_total)), |_| live.map(|m| format::usage(m.mem_used, m.mem_total)).unwrap_or_default()),
        encoder: gauge(live.and_then(|m| m.gpu_encode_percent), whole),
        disk: gauge(m.and_then(|m| fleet::percent(m.disk_used, m.disk_total)), whole),
        uptime: live.map(|m| format::uptime(std::time::Duration::from_secs(m.uptime_sec))).unwrap_or_default().into(),
        ping: machine.ping.map(format::latency).unwrap_or_default().into(),
        note: match () {
            () if !online => "The machine does not answer.",
            () if machine.metrics_unavailable => "This agent does not report its load. Update the agent to see it here.",
            () => "",
        }
        .into(),
    }
}

fn chart(title: &str, machine: &Machine, window: TimeDelta, extra: Option<String>, value: impl Fn(&Sample) -> Option<f32>) -> Chart {
    let values = machine.series(window, CHART_POINTS, value);
    let summary = match (values.last(), values.iter().copied().reduce(f32::max)) {
        (Some(now), Some(peak)) => extra.unwrap_or_else(|| format!("{now:.0}% · peak {peak:.0}%")),
        _ => "not available".into(),
    };
    let values: Vec<f32> = values.into_iter().map(|v| v / 100.0).collect();
    Chart { title: title.into(), summary: summary.into(), values: values.as_slice().into() }
}

fn charts(machine: &Machine, window: i32) -> Vec<Chart> {
    let window = [TimeDelta::minutes(30), TimeDelta::hours(6), TimeDelta::hours(24)][window.clamp(0, 2) as usize];
    let memory = machine.metrics.as_ref().map(|m| {
        let traffic = m.net_bits_per_sec.map(|b| format!(" · {:.0} Mbps", b as f64 / 1e6)).unwrap_or_default();
        format!("{}{traffic}", format::usage(m.mem_used, m.mem_total))
    });
    vec![
        chart("CPU Utilization", machine, window, None, |s| s.cpu),
        chart("GPU Encode", machine, window, None, |s| s.gpu_encode),
        chart("RAM & Network", machine, window, memory, |s| s.memory),
    ]
}

fn summary(rows: &[FleetRow]) -> (String, bool) {
    use crate::ui::Presence as P;
    let count = |p| rows.iter().filter(|r| r.presence == p).count();
    let (online, high, offline) = (count(P::Online), count(P::HighLoad), count(P::Offline));
    let mut text = format!("{online} Online");
    for (n, name, always) in [(high, "High Load", false), (offline, "Offline", true), (count(P::Checking), "Checking", false)] {
        if n > 0 || always {
            let _ = write!(text, " · {n} {name}");
        }
    }
    (text, high + offline > 0)
}

fn matches(row: &FleetRow, search: &str, status: i32) -> bool {
    use crate::ui::Presence as P;
    let text = search.trim().to_lowercase();
    (text.is_empty() || row.name.to_lowercase().contains(&text) || row.version.to_lowercase().contains(&text))
        && match status {
            1 => matches!(row.presence, P::Online | P::HighLoad),
            2 => row.presence == P::HighLoad,
            3 => row.presence == P::Offline,
            _ => true,
        }
}

pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Fleet>();
    let mut seen = HashSet::new();
    // Two saved addresses of one agent are one machine here.
    let all: Vec<FleetRow> = app
        .sync
        .book
        .rows()
        .iter()
        .map(|c| (fleet::machine_id(c), c))
        .filter(|(id, _)| seen.insert(id.clone()))
        .map(|(id, c)| {
            let machine = app.fleet.machine(&id);
            row(id, &c.name, &machine)
        })
        .collect();
    let (text, trouble) = summary(&all);
    global.set_summary(text.into());
    global.set_trouble(trouble);
    let (search, status) = (global.get_search(), global.get_status_filter());
    let rows = all.into_iter().filter(|r| matches(r, &search, status)).collect();
    model::update(&global.get_rows(), rows, |m| global.set_rows(m));
    let expanded = global.get_expanded();
    if !expanded.is_empty() {
        model::update(&global.get_charts(), charts(&app.fleet.machine(&expanded), global.get_window()), |m| global.set_charts(m));
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Fleet, on_changed, |app, w| refresh(app, w));
    on!(app, window, Fleet, on_refresh, |app, _w| app.fleet.refresh());
    on!(app, window, Fleet, on_expand, |app, w, id| {
        let global = w.global::<Fleet>();
        global.set_expanded(if global.get_expanded() == id { SharedString::default() } else { id });
        refresh(app, w);
    });
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::HostMetrics;

    use super::*;

    #[test]
    fn path_spans_the_box() {
        let values = ModelRc::from([0.0, 2.0].as_slice());
        assert_eq!(path(values.clone(), 100.0, 52.0, false), "M0.0 51.0 L100.0 1.0 ");
        assert!(path(values, 100.0, 52.0, true).ends_with("L100.0 52.0 L0 52.0 Z"));
        assert_eq!(path(ModelRc::from([1.0].as_slice()), 100.0, 50.0, false), "");
    }

    #[test]
    fn offline_machines_keep_only_the_disk() {
        let metrics = HostMetrics { version: "3.2.1".into(), cpu_percent: Some(10.0), disk_used: 64, disk_total: 100, uptime_sec: 60, ..Default::default() };
        let mut machine = Machine::default();
        machine.presence = Presence::Offline;
        machine.metrics = Some(metrics);
        let r = row("id".into(), "Edge", &machine);
        assert!(!r.cpu.known && r.disk.known && r.uptime.is_empty());
        assert_eq!((r.disk.text.as_str(), r.version.as_str()), ("64%", "v3.2.1"));
        assert!(!r.note.is_empty());
    }

    #[test]
    fn summary_and_filters() {
        let machine = |presence| {
            let mut machine = Machine::default();
            machine.presence = presence;
            row(String::new(), "Render", &machine)
        };
        let rows = [machine(Presence::Online), machine(Presence::HighLoad), machine(Presence::Offline)];
        assert_eq!(summary(&rows), ("1 Online · 1 High Load · 1 Offline".into(), true));
        let count = |s, f| rows.iter().filter(|r| matches(r, s, f)).count();
        assert_eq!((count("", 1), count("", 2), count("REND", 0), count("x", 0)), (2, 1, 3, 0));
    }
}
