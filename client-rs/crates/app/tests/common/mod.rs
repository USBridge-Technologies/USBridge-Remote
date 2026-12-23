//! A window without a screen, drawn in software.

use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::{Arc, Mutex}, time::{Duration, Instant}};

use slint::{
    EventLoopError, PhysicalSize, PlatformError,
    platform::{EventLoopProxy, Platform, WindowAdapter, software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType}},
};

type Task = Box<dyn FnOnce() + Send>;

#[derive(Clone, Default)]
struct Queue(Arc<Mutex<VecDeque<Task>>>);

impl EventLoopProxy for Queue {
    fn quit_event_loop(&self) -> Result<(), EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, task: Task) -> Result<(), EventLoopError> {
        self.0.lock().unwrap().push_back(task);
        Ok(())
    }
}

struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::default();
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(QUEUE.with_borrow(Queue::clone)))
    }
}

pub fn install() -> Rc<MinimalSoftwareWindow> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless { window: window.clone(), start: Instant::now() })).unwrap();
    window
}

/// Runs what other threads sent to the UI, and timers.
pub fn pump() {
    loop {
        let task = QUEUE.with_borrow(|q| q.0.lock().unwrap().pop_front());
        let Some(task) = task else { break };
        task();
    }
    slint::platform::update_timers_and_animations();
}

pub fn draw(window: &MinimalSoftwareWindow, width: u32, height: u32) -> Vec<PremultipliedRgbaColor> {
    window.set_size(PhysicalSize::new(width, height));
    pump();
    let mut pixels = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
    // Twice: conditional parts settle their layout on the first pass.
    for _ in 0..2 {
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
    }
    pixels
}
