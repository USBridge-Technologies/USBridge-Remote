//! What is seen of the picture: zoomed with two fingers, and following the
//! cursor that a finger moves.

use usbridge_stream::video::Look;

const MOST: f32 = 6.0;
/// Less is the whole picture.
const LEAST: f32 = 1.001;
/// Near the end of the picture it follows more and more slowly, for this part
/// of the room, so that a resting finger does not shake it.
const SOFT: f32 = 0.15;

type Point = (f32, f32);

/// In physical pixels of the room that the picture is in.
#[derive(Debug, Clone)]
pub struct View {
    room: Point,
    /// The size of the whole picture where it fits.
    whole: Point,
    /// Physical pixels in a logical one.
    scale: f32,
    zoom: f32,
    /// How far the middle of the picture is from that of the room.
    pan: Point,
    /// In parts of the picture.
    cursor: Point,
    /// Two fingers chose what is seen; the cursor waits to be moved.
    by_hand: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { room: (0.0, 0.0), whole: (0.0, 0.0), scale: 1.0, zoom: 1.0, pan: (0.0, 0.0), cursor: (0.5, 0.5), by_hand: false }
    }
}

/// How far a picture of `size` may be moved and still fill the `room`.
fn reach(size: f32, room: f32) -> f32 {
    ((size - room) / 2.0).max(0.0)
}

fn soft(pan: f32, reach: f32, room: f32) -> f32 {
    let zone = (room * SOFT).min(reach);
    let over = pan.abs() - (reach - zone);
    if over <= 0.0 {
        return pan;
    }
    if over >= zone {
        return reach.copysign(pan);
    }
    let t = over / zone;
    let t = t * t * (3.0 - 2.0 * t);
    (pan.abs() * (1.0 - t) + reach * t).copysign(pan)
}

/// Brings `cursor` to the middle, as far as the picture goes.
fn follow(cursor: f32, size: f32, room: f32) -> f32 {
    soft(size * (0.5 - cursor), reach(size, room), room)
}

impl View {
    pub fn arrange(&mut self, room: (i32, i32), whole: (i32, i32), scale: f32) {
        let float = |(w, h): (i32, i32)| (w as f32, h as f32);
        (self.room, self.whole, self.scale) = (float(room), float(whole), scale);
        self.settle();
    }

    fn size(&self) -> Point {
        (self.whole.0 * self.zoom, self.whole.1 * self.zoom)
    }

    fn settle(&mut self) {
        let size = self.size();
        if self.by_hand {
            let keep = |pan: f32, size: f32, room: f32| pan.clamp(-reach(size, room), reach(size, room));
            self.pan = (keep(self.pan.0, size.0, self.room.0), keep(self.pan.1, size.1, self.room.1));
        } else {
            self.pan = (follow(self.cursor.0, size.0, self.room.0), follow(self.cursor.1, size.1, self.room.1));
        }
    }

    /// What of the picture is at a place in the room, in parts of it. May be
    /// beside it.
    pub fn place(&self, (x, y): Point) -> Option<Point> {
        let size = self.size();
        let part = |at: f32, room: f32, pan: f32, size: f32| (at - room / 2.0 - pan) / size + 0.5;
        (size.0 > 0.0 && size.1 > 0.0).then(|| (part(x, self.room.0, self.pan.0, size.0), part(y, self.room.1, self.pan.1, size.1)))
    }

    /// Two fingers went on to `to`, in logical pixels of the room, and are
    /// `by` times as far apart as they were around `from`.
    pub fn zoom(&mut self, by: f32, from: Point, to: Point) {
        let Some(held) = self.place((from.0 * self.scale, from.1 * self.scale)) else { return };
        self.zoom = (self.zoom * by).clamp(1.0, MOST);
        // What was between the fingers stays there.
        let size = self.size();
        let pan = |to: f32, room: f32, held: f32, size: f32| to * self.scale - room / 2.0 - (held - 0.5) * size;
        self.pan = (pan(to.0, self.room.0, held.0, size.0), pan(to.1, self.room.1, held.1, size.1));
        self.by_hand = self.zoom > LEAST;
        self.settle();
    }

    /// In logical pixels: the cursor keeps to the finger. After a zoom it comes
    /// to the middle of what is seen, rather than the picture back to it.
    pub fn move_cursor(&mut self, (dx, dy): Point) {
        if std::mem::take(&mut self.by_hand) && let Some(middle) = self.place((self.room.0 / 2.0, self.room.1 / 2.0)) {
            self.cursor = middle;
        }
        let size = self.size();
        if size.0 > 0.0 && size.1 > 0.0 {
            let moved = |at: f32, by: f32, size: f32| (at + by * self.scale / size).clamp(0.0, 1.0);
            self.cursor = (moved(self.cursor.0, dx, size.0), moved(self.cursor.1, dy, size.1));
        }
        self.settle();
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn cursor(&self) -> Point {
        self.cursor
    }

    pub fn look(&self) -> Look {
        Look { zoom: self.zoom, pan: self.pan, cursor: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone held upright, with two pixels in a logical one.
    fn phone() -> View {
        let mut view = View::default();
        view.arrange((1000, 1600), (1000, 625), 2.0);
        view
    }

    fn near(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001
    }

    #[test]
    fn the_cursor_keeps_to_the_finger_and_stays_on_the_picture() {
        let mut view = phone();
        view.move_cursor((50.0, 0.0));
        assert!(near(view.cursor(), (0.6, 0.5)));
        assert_eq!(view.pan, (0.0, 0.0), "all of it is seen");
        view.move_cursor((-5000.0, 5000.0));
        assert_eq!(view.cursor(), (0.0, 1.0));
    }

    #[test]
    fn what_is_between_the_fingers_stays_there() {
        let mut view = phone();
        let (from, to) = ((125.0, 400.0), (150.0, 400.0));
        let held = view.place((250.0, 800.0)).unwrap();
        view.zoom(4.0, from, to);
        assert!(near(view.place((300.0, 800.0)).unwrap(), held));
    }

    #[test]
    fn a_zoomed_picture_follows_the_cursor_up_to_its_end() {
        let mut view = phone();
        view.zoom(4.0, (250.0, 400.0), (250.0, 400.0));
        view.move_cursor((100.0, 0.0));
        assert!(near(view.place((500.0, 800.0)).unwrap(), view.cursor()), "in the middle");
        view.move_cursor((5000.0, 5000.0));
        assert_eq!(view.pan, (-1500.0, -450.0));
        assert!(near(view.place((1000.0, 1600.0)).unwrap(), (1.0, 1.0)), "nothing beside it is seen");
    }

    #[test]
    fn after_a_zoom_the_cursor_comes_to_what_is_seen() {
        let mut view = phone();
        view.zoom(4.0, (100.0, 400.0), (100.0, 400.0));
        let (look, middle) = (view.look(), view.place((500.0, 800.0)).unwrap());
        view.move_cursor((0.0, 0.0));
        assert!(near(view.cursor(), middle));
        assert!((view.pan.0 - look.pan.0).abs() < 75.0, "without a jump");
    }

    #[test]
    fn zooming_out_shows_all_of_it_again() {
        let mut view = phone();
        view.zoom(3.0, (100.0, 400.0), (100.0, 400.0));
        view.zoom(0.1, (100.0, 400.0), (200.0, 500.0));
        assert_eq!(view.look(), Look { zoom: 1.0, pan: (0.0, 0.0), cursor: None });
    }
}
