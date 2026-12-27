//! The window of the scripts that a KVM runs by itself.

use std::{collections::{HashSet, VecDeque}, sync::Arc, time::Duration};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tokio::sync::Notify;
use usbridge_core::{activity::{Category, Entry}, api::{AgentClient, ApiError, types::{Script, ScriptLog, ScriptStatus}}};

use super::{host::agent, on};
use crate::{app::{App, lock}, ui::{AppWindow, Dialog, ScriptRow, ScriptState, ScriptView, Scripts, Session, Shell}};

const READING: Duration = Duration::from_millis(500);
const LISTING: Duration = Duration::from_secs(2);
/// Only the button in the bar shows whether one runs.
const CLOSED: Duration = Duration::from_secs(10);
/// The lines of output that are kept.
const KEPT: usize = 2000;
const FOLDERS: [&str; 2] = ["/mnt/emmc/scripts/", "/mnt/sdcard/scripts/"];
const INDENT: &str = "    ";

#[derive(Default)]
pub struct State {
    /// A higher count ends the reading for an earlier session.
    session: u64,
    wake: Arc<Notify>,
    /// `None` while the window is closed.
    view: Option<ScriptView>,
    all: Option<Vec<Script>>,
    states: Vec<ScriptStatus>,
    /// Stopped by the user, so why they ended is no news.
    stopped: HashSet<String>,
    shown: Vec<ScriptRow>,
    chosen: String,
    /// The code as the KVM has it.
    saved: String,
    folder: usize,
    closes: bool,
    log: Log,
    /// The problem is that the KVM does not answer.
    silent: bool,
}

#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    /// How many the KVM has told.
    told: usize,
}

impl Log {
    /// What came after the first `from` lines; false when nothing is new.
    fn add(&mut self, from: usize, more: ScriptLog) -> bool {
        if from != self.told {
            return false;
        }
        // It runs again, and the output starts anew.
        let restarted = more.total < self.told;
        if restarted {
            *self = Self::default();
            return true;
        }
        let new = !more.lines.is_empty();
        self.told = more.total;
        self.lines.extend(more.lines);
        self.lines.drain(..self.lines.len().saturating_sub(KEPT));
        new
    }

    fn text(&self) -> String {
        self.lines.iter().map(String::as_str).collect::<Vec<_>>().join("\n")
    }
}

impl State {
    fn state(&self, path: &str) -> Option<&ScriptStatus> {
        self.states.iter().find(|s| s.path == path)
    }

    /// Why it ended, unless the user stopped it.
    fn reason(&self, path: &str) -> &str {
        self.state(path).filter(|s| !s.running && !self.stopped.contains(path)).map_or("", |s| &s.error)
    }

    fn row(&self, script: &Script) -> ScriptRow {
        let state = if self.state(&script.path).is_some_and(|s| s.running) {
            ScriptState::Running
        } else if self.reason(&script.path).is_empty() {
            ScriptState::Idle
        } else {
            ScriptState::Failed
        };
        ScriptRow { path: script.path.as_str().into(), name: name(script).into(), source: source(&script.path).into(), state }
    }

    fn set_running(&mut self, path: &str, running: bool) {
        self.states.retain(|s| s.path != path);
        self.states.push(ScriptStatus { path: path.to_owned(), running, ..Default::default() });
        if running { self.stopped.remove(path) } else { self.stopped.insert(path.to_owned()) };
    }

    fn has(&self, path: &str) -> bool {
        self.all.iter().flatten().any(|s| s.path == path)
    }
}

fn name(script: &Script) -> &str {
    if script.name.is_empty() { script.path.rsplit('/').next().unwrap_or_default() } else { &script.name }
}

fn source(path: &str) -> &'static str {
    if path.contains("/sdcard") || path.contains("/mnt/sd/") { "SD" } else { "eMMC" }
}

/// Where a script of this name is kept, if it can be a file's name.
fn path(folder: usize, name: &str) -> Option<String> {
    let name = name.trim();
    let safe: String = name.strip_suffix(".star").unwrap_or(name).chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let folder = FOLDERS.get(folder)?;
    safe.contains(|c: char| c.is_ascii_alphanumeric()).then(|| format!("{folder}{safe}.star"))
}

const NAME: &str = "# name: ";

fn template(name: &str) -> String {
    format!("{NAME}{name}\n# desc: No description\n\ndef main():\n{INDENT}pass\n\nmain()\n")
}

/// The name is also in the first line, unless the user has changed that.
fn renamed(code: &str, name: &str) -> String {
    match code.strip_prefix(NAME).and_then(|rest| rest.split_once('\n')) {
        Some((_, rest)) => format!("{NAME}{}\n{rest}", name.trim()),
        None => code.to_owned(),
    }
}

/// The name a script gives itself.
fn named(code: &str) -> Option<&str> {
    code.lines().find_map(|line| line.strip_prefix(NAME)).map(str::trim).filter(|name| !name.is_empty())
}

fn indented(text: &str, at: i32) -> String {
    match usize::try_from(at).ok().and_then(|at| text.split_at_checked(at)) {
        Some((before, after)) => format!("{before}{INDENT}{after}"),
        None => text.to_owned(),
    }
}

/// A session with a KVM begins: from now on it is asked what runs.
pub fn meet(app: &Arc<App>, agent: AgentClient) {
    let (session, wake) = {
        let mut state = lock(&app.scripts);
        *state = State { session: state.session + 1, ..Default::default() };
        (state.session, state.wake.clone())
    };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        loop {
            let (view, chosen, told) = {
                let state = lock(&app.scripts);
                if state.session != session {
                    return;
                }
                (state.view, state.chosen.clone(), state.log.told)
            };
            let all = async { if view == Some(ScriptView::List) { Some(agent.scripts().await) } else { None } };
            let log = async { if view == Some(ScriptView::Log) { agent.script_log(&chosen, told).await.ok() } else { None } };
            let (all, states, log) = tokio::join!(all, agent.script_statuses(), log);
            app.on_ui(move |app, window| {
                {
                    let mut state = lock(&app.scripts);
                    if state.session != session {
                        return;
                    }
                    take(&mut state, window, all, states);
                    if let Some(log) = log.filter(|_| state.chosen == chosen) && state.log.add(told, log) {
                        window.global::<Scripts>().set_log(state.log.text().into());
                    }
                }
                show(app, window);
            });
            let pause = match view {
                Some(ScriptView::Log) => READING,
                Some(_) => LISTING,
                None => CLOSED,
            };
            tokio::select! {
                () = wake.notified() => {}
                () = tokio::time::sleep(pause) => {}
            }
        }
    });
}

fn take(state: &mut State, window: &AppWindow, all: Option<Result<Vec<Script>, ApiError>>, states: Result<Vec<ScriptStatus>, ApiError>) {
    let global = window.global::<Scripts>();
    let error = match (all, states) {
        (Some(Err(error)), _) | (_, Err(error)) => Some(error),
        (all, Ok(states)) => {
            if let Some(Ok(all)) = all {
                state.all = Some(all);
            }
            state.states = states;
            None
        }
    };
    if let Some(error) = &error {
        global.set_problem(error.to_string().into());
    } else if state.silent {
        global.set_problem(SharedString::default());
    }
    state.silent = error.is_some();
}

/// The session is over.
pub fn leave(app: &App, window: &AppWindow) {
    {
        let mut state = lock(&app.scripts);
        state.wake.notify_one();
        *state = State { session: state.session + 1, ..Default::default() };
    }
    shut(window);
    show(app, window);
}

fn shut(window: &AppWindow) {
    let shell = window.global::<Shell>();
    if shell.get_dialog() == Dialog::Scripts {
        shell.set_dialog(Dialog::None);
    }
}

fn show(app: &App, window: &AppWindow) {
    let global = window.global::<Scripts>();
    let mut state = lock(&app.scripts);
    let rows: Vec<_> = state.all.iter().flatten().map(|script| state.row(script)).collect();
    global.set_loading(state.all.is_none() && !state.silent);
    global.set_running(state.states.iter().any(|s| s.running));
    if let Some(row) = rows.iter().find(|row| row.path == state.chosen) {
        global.set_chosen(row.clone());
    }
    global.set_reason(state.reason(&state.chosen).into());
    // The same rows again would close an open menu.
    if rows != state.shown {
        global.set_rows(ModelRc::new(VecModel::from(rows.clone())));
        state.shown = rows;
    }
}

/// Turns to one part of the window.
fn turn(app: &App, window: &AppWindow, view: ScriptView) {
    let global = window.global::<Scripts>();
    global.set_problem(SharedString::default());
    global.set_asked(SharedString::default());
    global.set_leaving(false);
    global.set_view(view);
    let mut state = lock(&app.scripts);
    state.view = Some(view);
    state.wake.notify_one();
}

fn close(app: &App, window: &AppWindow) {
    lock(&app.scripts).view = None;
    shut(window);
}

/// Back to the list, or out of the window, unless something would be lost.
fn go(app: &App, window: &AppWindow, closes: bool) {
    let global = window.global::<Scripts>();
    let changed = global.get_view() == ScriptView::Edit && global.get_ready() && global.get_code() != lock(&app.scripts).saved.as_str();
    if changed {
        // Escape once more stays.
        global.set_leaving(!global.get_leaving());
        lock(&app.scripts).closes = closes;
    } else if closes {
        close(app, window);
    } else {
        turn(app, window, ScriptView::List);
    }
}

fn choose(app: &App, window: &AppWindow, path: &str) -> bool {
    let mut state = lock(&app.scripts);
    let Some(row) = state.shown.iter().find(|row| row.path == path).cloned() else { return false };
    path.clone_into(&mut state.chosen);
    window.global::<Scripts>().set_chosen(row);
    true
}

fn edit(app: &Arc<App>, window: &AppWindow, path: &str) {
    let Some(agent) = agent(app).filter(|_| choose(app, window, path)) else { return };
    let global = window.global::<Scripts>();
    global.set_fresh(false);
    global.set_ready(false);
    global.set_code(SharedString::default());
    turn(app, window, ScriptView::Edit);
    let (app, path) = (app.clone(), path.to_owned());
    app.runtime.clone().spawn(async move {
        let code = agent.script_content(&path).await;
        app.on_ui(move |app, window| {
            let global = window.global::<Scripts>();
            if global.get_view() != ScriptView::Edit || global.get_fresh() || global.get_ready() || lock(&app.scripts).chosen != path {
                return;
            }
            match code {
                Ok(code) => {
                    // An editor has no other line ends.
                    let code = code.replace("\r\n", "\n");
                    global.set_code(code.as_str().into());
                    global.set_ready(true);
                    lock(&app.scripts).saved = code;
                }
                Err(error) => global.set_problem(error.to_string().into()),
            }
        });
    });
}

fn create(app: &App, window: &AppWindow, folder: usize) {
    let name = {
        let mut state = lock(&app.scripts);
        state.folder = folder;
        (1..).map(|i| format!("Custom Script {i}")).find(|name| path(folder, name).is_none_or(|path| !state.has(&path))).unwrap_or_default()
    };
    let code = template(&name);
    let global = window.global::<Scripts>();
    global.set_fresh(true);
    global.set_ready(true);
    global.set_code(code.as_str().into());
    lock(&app.scripts).saved = code;
    turn(app, window, ScriptView::Edit);
    rename(app, window, &name);
}

/// A new one gets another name.
fn rename(app: &App, window: &AppWindow, name: &str) {
    let global = window.global::<Scripts>();
    let mut state = lock(&app.scripts);
    let path = path(state.folder, name).unwrap_or_default();
    global.set_name(name.into());
    global.set_problem(SharedString::default());
    global.set_code(renamed(&global.get_code(), name).into());
    global.set_chosen(ScriptRow { path: path.as_str().into(), name: name.trim().into(), source: source(&path).into(), state: ScriptState::Idle });
    state.chosen = path;
}

fn save(app: &Arc<App>, window: &AppWindow, runs: bool) {
    let global = window.global::<Scripts>();
    let (path, code) = (global.get_chosen().path.to_string(), global.get_code().to_string());
    {
        let state = lock(&app.scripts);
        if global.get_fresh() && state.has(&path) {
            return global.set_problem("There is a script with this name already.".into());
        }
        if !global.get_fresh() && code == state.saved {
            drop(state);
            return if runs { run(app, window, &path) } else { turn(app, window, ScriptView::List) };
        }
    }
    let (to, text) = (path.clone(), code.clone());
    work(app, window, &path.clone(), move |agent| async move { agent.save_script(&to, &text).await }, move |app, window| {
        app.record(entry("Saved a script", window));
        let global = window.global::<Scripts>();
        {
            let mut state = lock(&app.scripts);
            let known = named(&code).map_or_else(|| global.get_chosen().name.to_string(), str::to_owned);
            let all = state.all.get_or_insert_default();
            match all.iter_mut().find(|s| s.path == path) {
                Some(script) => script.name = known,
                None => all.push(Script { name: known, path: path.clone(), ..Default::default() }),
            }
            state.saved = code;
        }
        global.set_fresh(false);
        show(app, window);
        if runs { run(app, window, &path) } else { turn(app, window, ScriptView::List) }
    });
}

fn run(app: &Arc<App>, window: &AppWindow, path: &str) {
    let script = path.to_owned();
    work(app, window, path, |agent| async move { agent.run_script(&script).await }, {
        let path = path.to_owned();
        move |app, window| {
            app.record(entry("Started a script", window));
            lock(&app.scripts).set_running(&path, true);
        }
    });
}

fn stop(app: &Arc<App>, window: &AppWindow, path: &str) {
    let script = path.to_owned();
    work(app, window, path, |agent| async move { agent.stop_script(&script).await.or_else(|error| if has_ended(&error) { Ok(()) } else { Err(error) }) }, {
        let path = path.to_owned();
        move |app, window| {
            app.record(entry("Stopped a script", window));
            lock(&app.scripts).set_running(&path, false);
        }
    });
}

fn delete(app: &Arc<App>, window: &AppWindow, path: &str) {
    let script = path.to_owned();
    work(app, window, path, |agent| async move { agent.delete_script(&script).await }, {
        let path = path.to_owned();
        move |app, window| {
            app.record(entry("Deleted a script", window));
            window.global::<Scripts>().set_asked(SharedString::default());
            if let Some(all) = &mut lock(&app.scripts).all {
                all.retain(|s| s.path != path);
            }
        }
    });
}

/// It came to its end before it could be stopped.
fn has_ended(error: &ApiError) -> bool {
    let error = error.to_string().to_lowercase();
    ["not running", "not found", "no such"].iter().any(|text| error.contains(text))
}

fn entry(what: &str, window: &AppWindow) -> Entry {
    Entry::user(Category::Settings, what, window.global::<Session>().get_machine().as_str())
}

/// Asks the KVM for one thing at a time, then goes on or says what is wrong.
fn work<F: Future<Output = Result<(), ApiError>> + Send + 'static>(app: &Arc<App>, window: &AppWindow, path: &str, ask: impl FnOnce(AgentClient) -> F, done: impl FnOnce(&Arc<App>, &AppWindow) + Send + 'static) {
    let global = window.global::<Scripts>();
    let Some(agent) = agent(app).filter(|_| global.get_busy().is_empty()) else { return };
    global.set_busy(path.into());
    global.set_problem(SharedString::default());
    let session = lock(&app.scripts).session;
    let (app, asked) = (app.clone(), ask(agent));
    app.runtime.clone().spawn(async move {
        let result = asked.await;
        app.on_ui(move |app, window| {
            let global = window.global::<Scripts>();
            global.set_busy(SharedString::default());
            if lock(&app.scripts).session != session {
                return;
            }
            match result {
                Ok(()) => done(app, window),
                Err(error) => global.set_problem(error.to_string().into()),
            }
            show(app, window);
            lock(&app.scripts).wake.notify_one();
        });
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Scripts, on_open, |app, w| {
        turn(app, w, ScriptView::List);
        show(app, w);
        super::open_dialog(w, Dialog::Scripts);
    });
    on!(app, window, Scripts, on_close, |app, w| go(app, w, true));
    on!(app, window, Scripts, on_back, |app, w| go(app, w, false));
    on!(app, window, Scripts, on_discard, |app, w| {
        let closes = lock(&app.scripts).closes;
        if closes { close(app, w) } else { turn(app, w, ScriptView::List) }
    });
    on!(app, window, Scripts, on_create, |app, w, folder| create(app, w, folder.max(0) as usize));
    on!(app, window, Scripts, on_edit, |app, w, path| edit(app, w, &path));
    on!(app, window, Scripts, on_show_log, |app, w, path| {
        if choose(app, w, &path) {
            lock(&app.scripts).log = Log::default();
            w.global::<Scripts>().set_log(SharedString::default());
            turn(app, w, ScriptView::Log);
            show(app, w);
        }
    });
    on!(app, window, Scripts, on_run, |app, w, path| run(app, w, &path));
    on!(app, window, Scripts, on_stop, |app, w, path| stop(app, w, &path));
    on!(app, window, Scripts, on_delete, |app, w, path| delete(app, w, &path));
    on!(app, window, Scripts, on_save, |app, w, runs| save(app, w, runs));
    on!(app, window, Scripts, on_rename, |app, w, name| rename(app, w, &name));
    on!(app, window, Scripts, on_copy, |app, _w, text| super::copy(app, text.into(), "Copied"));
    on!(app, window, Scripts, on_clear_log, |app, w| {
        // Only here: the KVM still has them.
        lock(&app.scripts).log.lines.clear();
        w.global::<Scripts>().set_log(SharedString::default());
    });
    window.global::<Scripts>().on_indented(|text, at| indented(&text, at).into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_a_file() {
        assert_eq!(path(0, " Enter BIOS ").unwrap(), "/mnt/emmc/scripts/Enter_BIOS.star");
        assert_eq!(path(1, "../../etc/x.star").unwrap(), "/mnt/sdcard/scripts/______etc_x.star");
        assert_eq!((path(0, " _-"), path(0, "Вход"), path(2, "a")), (None, None, None));
        assert_eq!((source("/mnt/emmc/scripts/a.star"), source("/mnt/sdcard/scripts/a.star")), ("eMMC", "SD"));
    }

    #[test]
    fn the_code_says_its_name_too() {
        let code = template("First");
        assert_eq!(renamed(&code, "Second "), template("Second"));
        assert_eq!((named(&code), named("main()")), (Some("First"), None));
        assert_eq!(renamed("main()\n", "Second"), "main()\n", "the user's own code stays");
    }

    #[test]
    fn an_indent_goes_where_the_cursor_is() {
        assert_eq!(indented("a\nb", 2), "a\n    b");
        assert_eq!((indented("я", 1), indented("a", -1), indented("a", 9)), ("я".into(), "a".into(), "a".into()), "never into a letter");
    }

    #[test]
    fn output_is_added_and_starts_anew() {
        let more = |lines: &[&str], total| ScriptLog { lines: lines.iter().map(|&l| l.into()).collect(), total };
        let mut log = Log::default();
        assert!(log.add(0, more(&["a", "b"], 2)) && !log.add(2, more(&[], 2)));
        assert!(!log.add(0, more(&["a", "b"], 2)), "an answer that comes late");
        assert!(log.add(2, more(&["c"], 3)));
        assert_eq!(log.text(), "a\nb\nc");
        assert!(log.add(3, more(&[], 1)) && log.add(0, more(&["new"], 1)));
        assert_eq!(log.text(), "new");
        let many: Vec<_> = (0..KEPT + 5).map(|i| i.to_string()).collect();
        assert!(log.add(1, ScriptLog { total: KEPT + 6, lines: many }) && log.lines.len() == KEPT);
    }

    #[test]
    fn a_script_that_was_stopped_has_not_failed() {
        let script = Script { path: "/mnt/emmc/scripts/a.star".into(), ..Default::default() };
        let failed = ScriptStatus { path: script.path.clone(), error: "line 3: no such key".into(), ..Default::default() };
        let mut state = State { states: vec![failed.clone()], ..Default::default() };
        assert_eq!((state.row(&script).state, state.row(&script).name.as_str()), (ScriptState::Failed, "a.star"));
        state.set_running(&script.path, true);
        assert_eq!(state.row(&script).state, ScriptState::Running);
        state.set_running(&script.path, false);
        state.states = vec![failed];
        assert_eq!((state.row(&script).state, state.reason(&script.path)), (ScriptState::Idle, ""));
    }
}
