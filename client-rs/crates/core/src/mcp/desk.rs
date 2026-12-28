//! Hands and eyes for an assistant: it says what to do in the words on the
//! screen, and hears in few words what came of it.

use std::{sync::Arc, time::Duration};

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{task::spawn_blocking, time::{Instant, sleep}};
use usbridge_vision::{Area, Glance, Picture};

use super::{Session, keys, path::{self, Stroke}, screenshot, view::{self, Item, View, WIDTH, list, named}};
use crate::api::AgentClient;

/// Between two looks at a moving screen.
const LOOK: Duration = Duration::from_millis(30);
/// A program takes this long to begin with an answer.
const BEGINS: Duration = Duration::from_millis(700);
/// The same where the next step does not need to see it.
const BRIEFLY: Duration = Duration::from_millis(120);
/// Nothing new for so many looks: it is done.
const QUIET: u32 = 3;
/// It goes on, as a film does.
const SETTLES: Duration = Duration::from_millis(2500);
/// Between keys, for whoever gets them.
const KEYS: Duration = Duration::from_millis(60);
/// What to click may still be on its way.
const APPEARS: f64 = 4.0;
const WAITS: f64 = 10.0;
/// So long something that says it exactly may come after what is only like it.
const BETTER: f64 = 2.5;
/// Assistants give up on a tool after a minute.
const LONGEST: Duration = Duration::from_secs(45);
/// Left Ctrl among the keys of USB; the others come after it.
const MODIFIERS: u8 = 224;
/// How long a button of the mouse is held for a click, and between two.
const PRESS: Duration = Duration::from_millis(35);
/// Before a stroke and after it: programs look where it begins and ends.
const REST: Duration = Duration::from_millis(25);
/// As far as the axes of the mouse go.
const FAR: f64 = 32767.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Target {
    Number(u32),
    Place([f64; 2]),
    Text(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Wait {
    Seconds(f64),
    Text(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Step {
    click: Option<Target>,
    double: bool,
    button: Option<String>,
    r#move: Option<Target>,
    r#type: Option<String>,
    into: Option<Target>,
    enter: bool,
    key: Option<String>,
    scroll: Option<i32>,
    at: Option<Target>,
    drag: Option<[Target; 2]>,
    draw: Option<String>,
    hold: Option<String>,
    wait: Option<Wait>,
    gone: bool,
    nth: Option<usize>,
    seconds: Option<f64>,
}

impl Step {
    /// Exactly one thing to do.
    fn check(&self) -> Result<(), String> {
        let things = [self.click.is_some(), self.r#move.is_some(), self.r#type.is_some(), self.key.is_some(), self.scroll.is_some(), self.drag.is_some(), self.draw.is_some(), self.wait.is_some()];
        match things.into_iter().filter(|t| *t).count() {
            1 => Ok(()),
            0 => Err("a step needs one of click, move, type, key, scroll, drag, draw, wait".into()),
            _ => Err("one thing to a step: put the others in steps of their own".into()),
        }
    }

    /// Whether it looks for something on the screen first.
    fn has_to_see(&self) -> bool {
        let targets = [&self.click, &self.r#move, &self.into, &self.at];
        let is_seen = |target: &Target| !matches!(target, Target::Place(_));
        self.wait.is_some() || targets.into_iter().flatten().chain(self.drag.iter().flatten()).any(is_seen)
    }

    /// Goes to whatever has the keyboard.
    fn is_blind(&self) -> bool {
        self.key.is_some() || self.r#type.is_some() && self.into.is_none()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Todo {
    steps: Vec<Step>,
    #[serde(default)]
    show: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Question {
    find: Option<String>,
    area: Option<[f64; 4]>,
}

/// What an assistant was told of a screen, and what is known of it since.
#[derive(Default)]
pub struct Desk {
    told: View,
    now: View,
    next: u32,
}

/// One request at work.
struct Work<'a> {
    desk: &'a mut Desk,
    session: &'a Arc<dyn Session>,
    agent: &'a AgentClient,
    until: Instant,
    /// Of the screen, in points.
    size: Option<(f64, f64)>,
    /// What it typed, which may show in more places than one.
    typed: String,
    /// It pressed keys, so another page may be on its way.
    pressed: bool,
}

/// Buttons and keys that are down. They go up when this is dropped, also when
/// the assistant hangs up in the middle of a stroke.
struct Held<'a> {
    session: &'a dyn Session,
    keys: u8,
    button: Option<(u8, (f64, f64))>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if let Some((button, place)) = self.button {
            self.session.mouse(place, Some((button, false)));
        }
        if self.keys != 0 {
            self.session.hold(self.keys, false);
        }
    }
}

type Frame = (Arc<Picture>, Glance);

/// Tells of a screen, all or what is asked for.
pub async fn read(desk: &mut Desk, session: &Arc<dyn Session>, agent: &AgentClient, arguments: Value) -> Result<String, String> {
    let question: Question = given(arguments)?;
    let mut work = Work { desk, session, agent, until: Instant::now() + LONGEST, size: None, typed: String::new(), pressed: false };
    work.look().await?;
    let view = &work.desk.now;
    let mut items: Vec<&Item> = match &question.find {
        Some(text) => view.find(text).into_iter().map(|f| f.0).collect(),
        None => view.items.iter().collect(),
    };
    if let Some([x1, y1, x2, y2]) = question.area {
        items.retain(|item| { let (x, y) = item.area.middle(); (x1..=x2).contains(&x) && (y1..=y2).contains(&y) });
    }
    let text = if items.is_empty() { "nothing found".into() } else { list(&items) };
    // Of a part, the rest stays news.
    if question.find.is_none() && question.area.is_none() {
        work.desk.told = work.desk.now.clone();
    }
    Ok(text)
}

/// Whether steps make sense, without doing them.
#[cfg(test)]
pub fn understood(arguments: Value) -> Result<(), String> {
    given::<Todo>(arguments)?.steps.iter().try_for_each(|step| {
        step.check()?;
        step.key.as_deref().map_or(Ok(()), |key| keys::strokes(key).map(|_| ()))?;
        step.draw.as_deref().map_or(Ok(()), |draw| path::strokes(draw).map(|_| ()))
    })
}

/// What was done, what the screen shows now, and a picture: of the part that
/// changed on request, and of the whole screen if a step failed.
pub struct Outcome {
    pub text: String,
    pub failed: bool,
    pub picture: Option<(Picture, Value)>,
}

/// Does one step after the other, up to one that fails.
pub async fn act(desk: &mut Desk, session: &Arc<dyn Session>, agent: &AgentClient, arguments: Value) -> Result<Outcome, String> {
    let Todo { steps, show } = given(arguments)?;
    if steps.is_empty() {
        return Err("no steps given".into());
    }
    steps.iter().zip(1..).try_for_each(|(step, n)| step.check().map_err(|e| format!("step {n}: {e}")))?;
    let mut work = Work { desk, session, agent, until: Instant::now() + LONGEST, size: None, typed: String::new(), pressed: false };
    let start = work.frame().await?.1;
    let (mut done, mut failed) = (String::new(), false);
    for (at, step) in steps.iter().enumerate() {
        let next = steps.get(at + 1);
        match work.step(step, next).await {
            Ok(what) => done += &format!("{}. {what}\n", at + 1),
            Err(why) => {
                done += &format!("{}. FAILED: {why}\n", at + 1);
                if next.is_some() {
                    done += "The steps after it were not done.\n";
                }
                failed = true;
                break;
            }
        }
    }
    // What was waited for may have come first of more.
    if steps.last().is_some_and(|step| step.wait.is_some()) {
        let now = work.frame().await?.1;
        work.settled(&now, Duration::ZERO).await?;
    }
    done += &work.news(&start).await?;
    // What could not be read or was missed may still be seen.
    let picture = if failed {
        const GLIMPSE: usize = 800;
        let picture = work.frame().await?.0;
        Some(spawn_blocking(move || part(&picture, None, GLIMPSE)).await.map_err(|e| e.to_string())??)
    } else if show {
        work.shown(&start).await?
    } else {
        None
    };
    Ok(Outcome { text: done, failed, picture })
}

/// A picture small enough for an assistant, or a part of the screen in detail.
pub fn picture(picture: &Picture, arguments: Value) -> Result<(Picture, Value), String> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Wanted {
        area: Option<[f64; 4]>,
        width: Option<usize>,
    }
    let Wanted { area, width } = given(arguments)?;
    let width = width.unwrap_or(WIDTH);
    part(picture, area, width)
}

fn part(picture: &Picture, area: Option<[f64; 4]>, width: usize) -> Result<(Picture, Value), String> {
    let unit = view::unit(picture);
    let Some([x1, y1, x2, y2]) = area else {
        let small = picture.smaller(width);
        let facts = json!({ "width": small.width, "height": small.height });
        return Ok((small, facts));
    };
    let part = picture.crop(&Area { x1, y1, x2, y2 }.scaled(unit));
    if part.is_empty() {
        return Err("the area is not on the screen; it is [left,top,right,bottom]".into());
    }
    let small = part.smaller(width);
    // What a place in it is on the screen.
    let points = part.width as f64 / unit / small.width as f64;
    let facts = json!({ "width": small.width, "height": small.height, "left": x1.max(0.0), "top": y1.max(0.0), "points_per_pixel": (points * 1000.0).round() / 1000.0 });
    Ok((small, facts))
}

fn button(step: &Step) -> Result<u8, String> {
    match step.button.as_deref() {
        None | Some("left") => Ok(1),
        Some("right") => Ok(2),
        Some("middle") => Ok(3),
        Some(other) => Err(format!("there is no button {other:?}")),
    }
}

fn given<T: serde::de::DeserializeOwned + 'static>(arguments: Value) -> Result<T, String> {
    let arguments = if arguments.is_null() { json!({}) } else { arguments };
    serde_json::from_value(arguments).map_err(|e| format!("wrong arguments: {e}"))
}

impl Work<'_> {
    async fn hand(&self, tool: &str, arguments: Value) -> Result<(), String> {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": arguments } });
        let answer = self.agent.mcp(request.to_string().into_bytes()).await.map_err(|e| e.to_string())?;
        let answer: Value = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
        if let Some(error) = answer["error"]["message"].as_str() {
            return Err(error.into());
        }
        if answer["result"]["isError"] == true {
            return Err(answer["result"]["content"][0]["text"].as_str().unwrap_or("the machine refused").into());
        }
        Ok(())
    }

    /// The next one of the stream; none while nothing moves there.
    async fn streamed(&self) -> Option<Frame> {
        let session = self.session.clone();
        spawn_blocking(move || {
            let picture = session.picture()?;
            let glance = Glance::of(&picture);
            Some((Arc::new(picture), glance))
        })
        .await
        .ok()?
    }

    async fn frame(&self) -> Result<Frame, String> {
        if let Some(frame) = self.streamed().await {
            return Ok(frame);
        }
        let picture = screenshot(self.agent).await?;
        spawn_blocking(move || { let glance = Glance::of(&picture); (Arc::new(picture), glance) }).await.map_err(|e| e.to_string())
    }

    /// Reads the screen, unless it is as it was.
    async fn look(&mut self) -> Result<(), String> {
        let (picture, glance) = self.frame().await?;
        if !self.desk.now.items.is_empty() && !glance.changed(&self.desk.now.glance).contains(&true) {
            return Ok(());
        }
        let session = self.session.clone();
        let (before, mut next) = (std::mem::take(&mut self.desk.now), self.desk.next);
        let read = spawn_blocking(move || {
            let found = session.find(&picture, true).map(|screen| screen.elements());
            let view = found.map(|found| View::new(&picture, found, &before, &mut next));
            (view, before, next)
        });
        let (view, before, next) = read.await.map_err(|e| e.to_string())?;
        self.desk.next = next;
        match view {
            Ok(view) => self.desk.now = view,
            Err(why) => {
                self.desk.now = before;
                return Err(why);
            }
        }
        Ok(())
    }

    fn deadline(&self, seconds: f64) -> Instant {
        self.until.min(Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, LONGEST.as_secs_f64())))
    }

    /// Where a target is, and what to call it.
    async fn aim(&mut self, target: &Target, step: &Step) -> Result<((f64, f64), String), String> {
        let id = match target {
            Target::Place([x, y]) => return Ok(((*x, *y), format!("{x:.0},{y:.0}"))),
            Target::Text(text) => return self.find(text, step).await,
            Target::Number(id) => *id,
        };
        let glance = self.frame().await?.1;
        let now = &self.desk.now;
        if let Some(item) = now.item(id).filter(|item| now.glance.same_in(&glance, &item.area.scaled(now.unit))) {
            return Ok((item.area.middle(), named(item)));
        }
        self.look().await?;
        let item = self.desk.now.item(id).ok_or_else(|| format!("[{id}] is not on the screen any more"))?;
        Ok((item.area.middle(), named(item)))
    }

    /// Whether what is there may be no more than what was just typed, as in the
    /// address or the title of a page that is still to come.
    fn is_echo(&self, text: &str) -> bool {
        let words = view::plain(text);
        !words.is_empty() && self.typed.contains(&words) && !self.desk.now.says(text)
    }

    async fn find(&mut self, text: &str, step: &Step) -> Result<((f64, f64), String), String> {
        let until = self.deadline(step.seconds.unwrap_or(APPEARS));
        let better = until.min(self.deadline(if self.pressed { BETTER } else { 0.0 }));
        loop {
            self.look().await?;
            let is_echo = self.is_echo(text);
            let found = self.desk.now.find(text);
            if Instant::now() < if is_echo { until } else { better } && !self.desk.now.says(text) {
                sleep(LOOK).await;
                continue;
            }
            if let ([(only, _)], true) = (&found[..], is_echo) {
                return Err(format!("{text:?} is only where it was typed, as it seems: {}; use the number if you mean that", named(only)));
            }
            match (&found[..], step.nth) {
                (found, Some(nth)) if (1..=found.len()).contains(&nth) => return Ok((found[nth - 1].1, named(found[nth - 1].0))),
                ([(item, place)], None) => return Ok((*place, named(item))),
                ([_, _, ..], None) => {
                    let all: Vec<_> = found.iter().take(8).map(|f| named(f.0)).collect();
                    return Err(format!("{text:?} is there {} times; use a number or nth: {}", found.len(), all.join(", ")));
                }
                _ => {}
            }
            if Instant::now() >= until {
                let like: Vec<_> = self.desk.now.like(text).into_iter().map(named).collect();
                let hint = if like.is_empty() { String::new() } else { format!("; there is {}", like.join(", ")) };
                return Err(format!("{text:?} is not on the screen{hint}"));
            }
            sleep(LOOK).await;
        }
    }

    /// The same place in parts of the screen, from 0 to 1.
    async fn part(&mut self, places: &mut [(f64, f64)]) -> Result<(), String> {
        let (width, height) = match self.size {
            Some(size) => size,
            None => {
                let picture = self.frame().await?.0;
                let unit = view::unit(&picture);
                *self.size.insert((picture.width as f64 / unit, picture.height as f64 / unit))
            }
        };
        for place in places {
            let (x, y) = *place;
            if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
                return Err(format!("{x:.0},{y:.0} is not on the screen, which is {width:.0} by {height:.0}"));
            }
            *place = (x / width, y / height);
        }
        Ok(())
    }

    fn hold(&self, keys: Option<&str>) -> Result<Held<'_>, String> {
        let mut held = Held { session: &**self.session, keys: 0, button: None };
        if let Some(names) = keys {
            let [(keys, 0)] = keys::strokes(names)?[..] else { return Err(format!("only ctrl, shift, alt and super can be held, not {names:?}")) };
            if !self.session.hold(keys, true) {
                return Err("keys can be held only while the machine is streamed".into());
            }
            held.keys = keys;
        }
        Ok(held)
    }

    /// Clicks, or only goes there for none.
    async fn click(&mut self, place: (f64, f64), clicks: u32, step: &Step) -> Result<(), String> {
        let button = button(step)?;
        let mut place = [place];
        self.part(&mut place).await?;
        let [place] = place;
        let mut held = self.hold(step.hold.as_deref())?;
        if self.session.mouse(place, None) {
            // Things show themselves only under the pointer.
            sleep(PRESS).await;
            for click in 0..clicks {
                if click > 0 {
                    sleep(PRESS * 2).await;
                }
                held.button = Some((button, place));
                self.session.mouse(place, Some((button, true)));
                sleep(PRESS).await;
                held.button = None;
                self.session.mouse(place, Some((button, false)));
            }
            return Ok(());
        }
        let action = ["move_to", "click_at", "double_click_at"][clicks.min(2) as usize];
        let far = |v: f64| (v * FAR) as i64;
        self.hand("mouse.action", json!({ "action": action, "x": far(place.0), "y": far(place.1), "screen_width": FAR as i64 + 1, "screen_height": FAR as i64 + 1, "button": button, "confirm": false })).await
    }

    /// Goes along each with the button down.
    async fn draw(&mut self, mut strokes: Vec<Stroke>, step: &Step) -> Result<(), String> {
        let button = button(step)?;
        // In points, which are as long in both directions.
        let paces: Vec<_> = strokes.iter().map(|stroke| path::pace(stroke)).collect();
        for stroke in &mut strokes {
            self.part(stroke).await?;
        }
        let needed = strokes.iter().zip(&paces).map(|(stroke, pace)| (REST * 3 + PRESS).as_secs_f64() * f64::from(u8::from(!stroke.is_empty())) + pace.iter().sum::<f64>() / 1000.0).sum::<f64>();
        let left = self.until.saturating_duration_since(Instant::now()).saturating_sub(SETTLES);
        if needed > left.as_secs_f64() {
            return Err(format!("this takes {needed:.0} s, more than fits in one call: nothing of it was drawn, do it in several"));
        }
        let mut held = self.hold(step.hold.as_deref())?;
        for (stroke, pace) in strokes.into_iter().zip(paces) {
            let (Some(first), Some(last)) = (stroke.first().copied(), stroke.last().copied()) else { continue };
            if !self.session.mouse(first, None) {
                self.draw_slowly(&stroke, button).await?;
                continue;
            }
            sleep(REST).await;
            held.button = Some((button, first));
            self.session.mouse(first, Some((button, true)));
            sleep(REST).await;
            // By the clock, as single sleeps take longer than asked for.
            let mut until = Instant::now();
            for (place, stay) in stroke.iter().zip(pace).skip(1) {
                self.session.mouse(*place, None);
                held.button = Some((button, *place));
                until += Duration::from_secs_f64(stay / 1000.0);
                tokio::time::sleep_until(until).await;
            }
            sleep(REST).await;
            held.button = None;
            self.session.mouse(last, Some((button, false)));
            sleep(PRESS).await;
        }
        Ok(())
    }

    /// Through the agent, with an answer to every move.
    async fn draw_slowly(&self, stroke: &[(f64, f64)], button: u8) -> Result<(), String> {
        const EACH: usize = 6;
        let hold = async |(x, y): (f64, f64), held: u8| self.hand("mouse.action", json!({ "action": "absolute", "x": (x * FAR) as i64, "y": (y * FAR) as i64, "button_state": held })).await;
        let (first, last) = (stroke[0], stroke[stroke.len() - 1]);
        let down = 1 << (button - 1);
        hold(first, 0).await?;
        let mut done = hold(first, down).await;
        for place in stroke.iter().skip(1).step_by(EACH).chain([&last]) {
            if done.is_err() {
                break;
            }
            done = hold(*place, down).await;
        }
        // Also after an error: not to leave the button down.
        let up = hold(last, 0).await;
        done.and(up)
    }

    /// Linux keeps 64 events for a program that is busy and drops the rest, so
    /// the end of a long text sent at once is lost.
    async fn write(&self, text: &str) -> Result<(), String> {
        const AT_ONCE: usize = 8;
        let letters: Vec<_> = text.replace("\r\n", "\n").chars().collect();
        for (at, part) in letters.chunks(AT_ONCE).enumerate() {
            if at > 0 {
                sleep(Duration::from_millis(5)).await;
            }
            if Instant::now() >= self.until {
                return Err(format!("only the first {} of {} letters were typed in the time there is", at * AT_ONCE, letters.len()));
            }
            self.hand("keyboard.send", json!({ "action": "text", "text": part.iter().collect::<String>() })).await?;
        }
        Ok(())
    }

    async fn press(&mut self, strokes: &[keys::Stroke]) -> Result<(), String> {
        self.pressed = true;
        for (at, (held, key)) in strokes.iter().enumerate() {
            if at > 0 {
                sleep(KEYS).await;
            }
            let arguments = match (*held, *key) {
                (held, 0) if self.session.hold(held, true) => {
                    sleep(PRESS).await;
                    self.session.hold(held, false);
                    continue;
                }
                // Agents know the keys to hold as keys, too.
                (held, 0) => json!({ "action": "key", "key_code": MODIFIERS + held.trailing_zeros() as u8 }),
                (0, key) => json!({ "action": "key", "key_code": key }),
                (held, key) => json!({ "action": "combo", "modifiers": held, "key_code": key }),
            };
            if let Err(why) = self.hand("keyboard.send", arguments).await {
                // Some agents leave them down then.
                for bit in (0..8).filter(|bit| held & 1 << bit != 0 && *key != 0) {
                    let _ = self.hand("keyboard.send", json!({ "action": "key", "key_code": MODIFIERS + bit })).await;
                }
                return Err(why);
            }
        }
        Ok(())
    }

    async fn step(&mut self, step: &Step, next: Option<&Step>) -> Result<String, String> {
        let before = self.frame().await?.1;
        let mut what = String::new();
        if let Some(target) = &step.click {
            let (place, name) = self.aim(target, step).await?;
            self.click(place, if step.double { 2 } else { 1 }, step).await?;
            what = format!("clicked {name}");
        } else if let Some(target) = &step.r#move {
            let (place, name) = self.aim(target, step).await?;
            self.click(place, 0, step).await?;
            what = format!("moved to {name}");
        } else if let Some(text) = &step.r#type {
            if let Some(target) = &step.into {
                let (place, name) = self.aim(target, step).await?;
                self.click(place, 1, step).await?;
                self.settle(&before).await?;
                what = format!("clicked {name}, ");
            }
            self.write(text).await?;
            self.typed += &format!(" {}", view::plain(text));
            what += "typed";
            if step.enter {
                sleep(KEYS).await;
                self.press(&keys::strokes("enter")?).await?;
                what += ", pressed enter";
            }
        } else if let Some(keys) = &step.key {
            self.press(&keys::strokes(keys)?).await?;
            what = format!("pressed {keys}");
        } else if let Some(notches) = step.scroll {
            if let Some(target) = &step.at {
                let (place, _) = self.aim(target, step).await?;
                self.click(place, 0, &Step::default()).await?;
            }
            // The wheel of a mouse counts up as more.
            let _held = self.hold(step.hold.as_deref())?;
            self.hand("mouse.action", json!({ "action": "scroll", "scroll": -notches.clamp(-100, 100) })).await?;
            what = format!("scrolled {}", if notches < 0 { "up" } else { "down" });
        } else if let Some([from, to]) = &step.drag {
            let ((from, first), (to, second)) = (self.aim(from, step).await?, self.aim(to, step).await?);
            self.draw(vec![path::line(from, to)], step).await?;
            what = format!("dragged {first} to {second}");
        } else if let Some(way) = &step.draw {
            let strokes = path::strokes(way)?;
            what = format!("drew {} strokes", strokes.len());
            self.draw(strokes, step).await?;
        } else if let Some(wait) = &step.wait {
            return self.wait(wait, step).await;
        }
        // Two in a row for the keyboard need no look in between.
        if step.is_blind() && next.is_some_and(Step::is_blind) {
            sleep(KEYS).await;
        } else if next.is_some_and(|next| !next.has_to_see()) {
            self.settled(&before, BRIEFLY).await?;
        } else if !self.settle(&before).await? {
            what += " (the screen did not change)";
        }
        Ok(what)
    }

    async fn wait(&mut self, wait: &Wait, step: &Step) -> Result<String, String> {
        let text = match wait {
            Wait::Seconds(seconds) => {
                tokio::time::sleep_until(self.deadline(*seconds)).await;
                return Ok(format!("waited {seconds} s"));
            }
            Wait::Text(text) => text,
        };
        let start = Instant::now();
        let until = self.deadline(step.seconds.unwrap_or(WAITS));
        loop {
            self.look().await?;
            let found = self.desk.now.find(text).first().map(|f| named(f.0)).filter(|_| step.gone || Instant::now() >= until || !self.is_echo(text));
            let took = start.elapsed().as_secs_f64();
            match found {
                Some(name) if !step.gone => return Ok(format!("{name} is there after {took:.1} s")),
                None if step.gone => return Ok(format!("{text:?} is gone after {took:.1} s")),
                _ if Instant::now() >= until => return Err(format!("{text:?} is {} after {took:.1} s", if step.gone { "still there" } else { "not there" })),
                _ => sleep(LOOK).await,
            }
        }
    }

    /// Waits until the screen has done what it does after something was done to
    /// it. Returns whether that was anything.
    async fn settle(&self, before: &Glance) -> Result<bool, String> {
        self.settled(before, BEGINS).await
    }

    async fn settled(&self, before: &Glance, begins: Duration) -> Result<bool, String> {
        let start = Instant::now();
        let until = self.deadline(SETTLES.as_secs_f64());
        let mut last = before.clone();
        // How often each part has changed: a film does all the time, and is
        // not waited for.
        let mut lively: Vec<u32> = Vec::new();
        let (mut quiet, mut any) = (0, false);
        while Instant::now() < until {
            sleep(LOOK).await;
            // Without a stream one look has to do.
            let Some((_, glance)) = self.streamed().await else { return Ok(before.changed(&self.frame().await?.1).contains(&true)) };
            let changed = last.changed(&glance);
            lively.resize(changed.len(), 0);
            let mut new = false;
            for (times, _) in lively.iter_mut().zip(&changed).filter(|(_, changed)| **changed) {
                *times += 1;
                new |= *times <= 3;
            }
            any |= changed.contains(&true);
            quiet = if new { 0 } else { quiet + 1 };
            last = glance;
            if quiet >= QUIET && (any || start.elapsed() >= begins) {
                break;
            }
        }
        Ok(any)
    }

    /// The part that is not as it was at the `start`.
    async fn shown(&self, start: &Glance) -> Result<Option<(Picture, Value)>, String> {
        const MARGIN: f64 = 12.0;
        const WIDEST: usize = 900;
        let (picture, glance) = self.frame().await?;
        let Some(area) = glance.changed_area(start) else { return Ok(None) };
        let area = area.scaled(1.0 / view::unit(&picture));
        let area = [area.x1 - MARGIN, area.y1 - MARGIN, area.x2 + MARGIN, area.y2 + MARGIN];
        spawn_blocking(move || part(&picture, Some(area), WIDEST)).await.map_err(|e| e.to_string())?.map(Some)
    }

    /// What is new on the screen for the assistant.
    async fn news(&mut self, start: &Glance) -> Result<String, String> {
        self.look().await?;
        let Desk { told, now, .. } = &mut *self.desk;
        let changed = start.changed(&now.glance);
        let share = changed.iter().filter(|c| **c).count() * 100 / changed.len().max(1);
        let (mut new, gone) = now.since(told);
        // On a whole new screen the words tell enough.
        const MANY: usize = 25;
        let all = new.len();
        if new.iter().filter(|item| !item.label.is_empty()).count() > MANY {
            new.retain(|item| !item.label.is_empty());
        }
        let left_out = if new.len() < all { format!("and {} icons without text: screen.read has them\n", all - new.len()) } else { String::new() };
        let text = match (new.len(), gone) {
            (0, 0) => format!("{share}% of the screen changed, no text or buttons did.\n"),
            (0, gone) => format!("{share}% of the screen changed. {gone} things are gone, none are new.\n"),
            (_, gone) => format!("{share}% of the screen changed. {gone} things are gone, new are:\n{}{left_out}", list(&new)),
        };
        *told = now.clone();
        Ok(text)
    }
}
