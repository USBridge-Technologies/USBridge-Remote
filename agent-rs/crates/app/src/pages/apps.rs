use std::sync::Arc;

use slint::{ComponentHandle, SharedString};
use usbridge_agent_admin::types::{HostApp, Step};

use super::on;
use crate::{app::{App, lock}, ui::{AgentWindow, Apps, Dialog}, words::tr};

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// Two texts whose lines belong together, as steps. A step that was there
/// keeps its rights.
fn steps(start: &str, undo: &str, old: &[Step]) -> Vec<Step> {
    let (start, undo): (Vec<_>, Vec<_>) = (start.lines().map(str::trim).collect(), undo.lines().map(str::trim).collect());
    let line = |lines: &[&str], i: usize| lines.get(i).copied().unwrap_or_default().to_owned();
    (0..start.len().max(undo.len()))
        .map(|i| (line(&start, i), line(&undo, i)))
        .filter(|(start, undo)| !start.is_empty() || !undo.is_empty())
        .map(|(start, undo)| {
            let elevated = old.iter().any(|s| s.elevated && (s.start == start && s.undo == undo));
            Step { start, undo, elevated }
        })
        .collect()
}

fn joined<'a>(lines: impl Iterator<Item = &'a str>) -> SharedString {
    lines.collect::<Vec<_>>().join("\n").into()
}

fn open_form(app: &App, window: &AgentWindow, index: Option<usize>, draft: HostApp) {
    let page = window.global::<Apps>();
    page.set_editing(index.is_some());
    page.set_name(draft.name.as_str().into());
    page.set_command(draft.cmd.as_str().into());
    page.set_folder(draft.working_dir.as_str().into());
    page.set_detached(joined(draft.detached.iter().map(String::as_str)));
    page.set_start(joined(draft.prep_cmd.iter().map(|s| s.start.as_str())));
    page.set_undo(joined(draft.prep_cmd.iter().map(|s| s.undo.as_str())));
    page.set_image(draft.image_path.as_str().into());
    page.set_timeout(draft.exit_timeout.to_string().into());
    page.set_elevated(draft.elevated);
    page.set_auto_detach(draft.auto_detach);
    page.set_wait_all(draft.wait_all);
    page.set_skip_global(draft.exclude_global_prep_cmd);
    let mut forms = lock(&app.forms);
    forms.app = index;
    forms.draft = draft;
    drop(forms);
    app.open(window, Dialog::App);
}

fn filled(window: &AgentWindow, draft: HostApp) -> HostApp {
    let page = window.global::<Apps>();
    let text = |s: SharedString| s.trim().to_owned();
    HostApp {
        name: text(page.get_name()),
        cmd: text(page.get_command()),
        working_dir: text(page.get_folder()),
        image_path: text(page.get_image()),
        detached: lines(&page.get_detached()),
        prep_cmd: steps(&page.get_start(), &page.get_undo(), &draft.prep_cmd),
        exit_timeout: page.get_timeout().trim().parse().unwrap_or(draft.exit_timeout),
        elevated: page.get_elevated(),
        auto_detach: page.get_auto_detach(),
        wait_all: page.get_wait_all(),
        exclude_global_prep_cmd: page.get_skip_global(),
        other: draft.other,
    }
}

/// The list may have changed under the open form: finds the same app again.
fn save(app: &Arc<App>, window: &AgentWindow) {
    let (index, draft) = {
        let forms = lock(&app.forms);
        (forms.app, forms.draft.clone())
    };
    let new = filled(window, draft.clone());
    let admin = app.admin.clone();
    let work = async move {
        let mut apps = admin.apps().await?;
        match index {
            None => apps.push(new),
            Some(index) => {
                let at = if apps.get(index) == Some(&draft) { Some(index) } else { apps.iter().position(|a| *a == draft) };
                let at = at.ok_or_else(|| usbridge_agent_admin::Error::Refused(tr!("The app was changed elsewhere meanwhile. Open it again.").into()))?;
                apps[at] = new;
            }
        }
        admin.set_apps(&apps).await
    };
    app.run_dialog(window, work, |app, _, pending| told(app, pending));
}

fn told(app: &Arc<App>, pending: bool) {
    if pending {
        app.notify(tr!("Saved. The streamer takes the list when the running session ends."));
    }
}

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    let find = |app: &App, key: &str| {
        let index = key.parse::<usize>().ok()?;
        Some((index, app.snapshot()?.slow.apps.get(index)?.clone()))
    };
    on!(app, window, Apps, on_add, |app, w| open_form(app, w, None, HostApp::default()));
    on!(app, window, Apps, on_edit, |app, w, key| {
        if let Some((index, found)) = find(app, &key) {
            open_form(app, w, Some(index), found);
        }
    });
    on!(app, window, Apps, on_save, |app, w| save(app, w));
    on!(app, window, Apps, on_remove, |app, w, key| {
        let Some((_, found)) = find(app, &key) else { return };
        let (admin, me) = (app.admin.clone(), app.clone());
        app.ask(w, tr!("Remove {}?", found.name), tr!("Clients can no longer start it. The program itself stays."), tr!("Remove"), async move {
            let mut apps = admin.apps().await?;
            if let Some(at) = apps.iter().position(|a| *a == found) {
                apps.remove(at);
                told(&me, admin.set_apps(&apps).await?);
            }
            Ok(())
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_pair_up_as_steps() {
        let old = [Step { start: "a".into(), undo: "b".into(), elevated: true }];
        let new = steps("a\n\nc", "b\n", &old);
        assert_eq!(new, [old[0].clone(), Step { start: "c".into(), ..Default::default() }]);
        assert!(steps("", "", &old).is_empty());
        assert_eq!(steps("", "x", &[])[0].undo, "x");
    }
}
