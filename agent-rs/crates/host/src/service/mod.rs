//! Windows: the agent as a service, there before anybody logs in.
//!
//! A service has no screen, so it only looks after an engine that it starts
//! in the session people see. There the engine finds monitors, sound, mouse
//! and clipboard like anywhere else, but with the rights of the system: it
//! works on the login screen, too.

#[cfg(windows)]
mod windows;

use std::{io, sync::mpsc::{Receiver, RecvTimeoutError}, time::{Duration, Instant}};

#[cfg(windows)]
pub use windows::{ask_for_attention, install, is_active, is_installed, remove, run, wait_for_stop};

pub const NAME: &str = "USBridgeAgent";
/// Tells the service that it runs an engine that was started by it.
pub const ENGINE: &str = "--in-session";
/// An engine that ends with this was replaced by a newer one.
pub const RENEWED: u8 = 75;

const TICK: Duration = Duration::from_secs(1);
/// An engine that ended by itself may do so again.
const PAUSE: Duration = Duration::from_secs(5);

/// Whether the agent runs as a service, or is about to.
#[cfg(not(windows))]
pub fn is_active() -> bool {
    false
}

/// Ctrl+Alt+Del, which only a service may press.
#[cfg(not(windows))]
pub fn ask_for_attention() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    Stop,
    /// Somebody logged in, or another session is on the screen.
    Session,
    Attention,
}

#[derive(Debug, PartialEq, Eq)]
pub enum End {
    Stopped,
    /// The program is another one now.
    Renewed,
}

/// A program the service started.
pub trait Running {
    fn exit_code(&self) -> Option<u8>;
    /// Asks it to end, and ends it if it does not.
    fn stop(&self);
}

/// What the service does to the computer.
pub trait Computer {
    /// The session people see, if there is one now.
    fn on_screen(&self) -> Option<u32>;
    fn start_engine(&self, session: u32) -> io::Result<Box<dyn Running>>;
    /// The icon beside the clock, for whoever is logged in. False if nobody is.
    fn start_window(&self, session: u32) -> io::Result<bool>;
    fn press_attention(&self);
}

struct Engine {
    session: u32,
    program: Box<dyn Running>,
}

/// Until the service has to end.
pub fn supervise(computer: &dyn Computer, news: &Receiver<News>) -> End {
    look_after(computer, news, TICK, PAUSE)
}

fn look_after(computer: &dyn Computer, news: &Receiver<News>, tick: Duration, pause: Duration) -> End {
    let mut engine: Option<Engine> = None;
    let mut not_before = Instant::now();
    let mut window_due = true;
    let mut wait = Duration::ZERO;
    loop {
        match news.recv_timeout(wait) {
            Ok(News::Stop) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(engine) = engine {
                    engine.program.stop();
                }
                return End::Stopped;
            }
            Ok(News::Session) => window_due = true,
            Ok(News::Attention) => computer.press_attention(),
            Err(RecvTimeoutError::Timeout) => {}
        }
        wait = tick;
        match engine.as_ref().and_then(|e| e.program.exit_code()) {
            Some(RENEWED) => return End::Renewed,
            Some(code) => {
                tracing::warn!(target: "service", code, "the engine ended");
                engine = None;
                not_before = Instant::now() + pause;
            }
            None => {}
        }
        let Some(session) = computer.on_screen() else { continue };
        if let Some(old) = engine.take_if(|e| e.session != session) {
            tracing::info!(target: "service", session, "another session is on the screen");
            old.program.stop();
            window_due = true;
        }
        if engine.is_none() && Instant::now() >= not_before {
            match computer.start_engine(session) {
                Ok(program) => engine = Some(Engine { session, program }),
                Err(error) => {
                    tracing::warn!(target: "service", %error, "the engine does not start");
                    not_before = Instant::now() + pause;
                }
            }
        }
        if window_due && engine.is_some() {
            window_due = !computer.start_window(session).unwrap_or_else(|error| {
                tracing::warn!(target: "service", %error, "no icon beside the clock");
                true
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc, sync::mpsc::channel};

    use super::*;

    /// Goes through a list of what is on the screen, and remembers what was
    /// asked of it.
    struct Day {
        screens: RefCell<Vec<Option<u32>>>,
        exits: Rc<RefCell<Vec<u8>>>,
        did: Rc<RefCell<Vec<String>>>,
        logged_in: u32,
    }

    struct Fake(u32, Rc<RefCell<Vec<u8>>>, Rc<RefCell<Vec<String>>>);

    impl Running for Fake {
        fn exit_code(&self) -> Option<u8> {
            self.1.borrow_mut().pop()
        }

        fn stop(&self) {
            self.2.borrow_mut().push(format!("stop {}", self.0));
        }
    }

    impl Computer for Day {
        fn on_screen(&self) -> Option<u32> {
            let mut screens = self.screens.borrow_mut();
            if screens.len() > 1 { screens.remove(0) } else { screens[0] }
        }

        fn start_engine(&self, session: u32) -> io::Result<Box<dyn Running>> {
            self.did.borrow_mut().push(format!("engine {session}"));
            Ok(Box::new(Fake(session, self.exits.clone(), self.did.clone())))
        }

        fn start_window(&self, session: u32) -> io::Result<bool> {
            let there = session == self.logged_in;
            if there {
                self.did.borrow_mut().push(format!("window {session}"));
            }
            Ok(there)
        }

        fn press_attention(&self) {
            self.did.borrow_mut().push("attention".into());
        }
    }

    fn day(screens: &[Option<u32>], exits: &[u8], news: &[News]) -> (End, Vec<String>) {
        let day = Day { screens: RefCell::new(screens.to_vec()), exits: Rc::new(RefCell::new(exits.to_vec())), did: Rc::default(), logged_in: 2 };
        let (tell, hear) = channel();
        let news = news.to_vec();
        let teller = std::thread::spawn(move || {
            for new in news {
                std::thread::sleep(Duration::from_millis(60));
                let _ = tell.send(new);
            }
        });
        let end = look_after(&day, &hear, Duration::from_millis(5), Duration::ZERO);
        teller.join().unwrap();
        (end, day.did.take())
    }

    #[test]
    fn the_engine_is_where_people_look() {
        let (end, did) = day(&[None, Some(1), Some(1), Some(2)], &[], &[News::Attention, News::Session, News::Stop]);
        assert_eq!(end, End::Stopped);
        assert_eq!(did, ["engine 1", "stop 1", "engine 2", "window 2", "attention", "window 2", "stop 2"]);
    }

    #[test]
    fn it_comes_back_and_makes_room() {
        let (end, did) = day(&[Some(1)], &[RENEWED, 1], &[News::Stop]);
        assert_eq!((end, did), (End::Renewed, vec!["engine 1".into(), "engine 1".into()]));
    }
}
