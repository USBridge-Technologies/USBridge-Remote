//! What goes to the host as input: the packets of moonlight-common-c's
//! InputStream.c, which the streamer takes from a browser as they are.

use crate::{pads::{Shape, State}, words::{KeyAction, MouseButton}};

fn packet(magic: u32, body: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(8 + body.len());
    all.extend((4 + body.len() as u32).to_be_bytes());
    all.extend(magic.to_le_bytes());
    all.extend(body);
    all
}

fn big(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

pub fn key(key: u8, action: KeyAction, modifiers: u8) -> Vec<u8> {
    packet(action as u32, &[0, key, 0, modifiers, 0, 0])
}

pub fn text(text: &str) -> Vec<u8> {
    packet(0x17, text.as_bytes())
}

pub fn move_mouse(dx: i16, dy: i16) -> Vec<u8> {
    packet(7, &big(&[dx, dy]))
}

pub fn place_mouse(x: i16, y: i16, (width, height): (i16, i16)) -> Vec<u8> {
    packet(5, &big(&[x, y, 0, width, height]))
}

pub fn mouse_button(button: MouseButton, pressed: bool) -> Vec<u8> {
    packet(if pressed { 8 } else { 9 }, &[button as u8])
}

pub fn scroll(amount: i16) -> Vec<u8> {
    packet(0x0A, &big(&[amount]))
}

pub fn scroll_sideways(amount: i16) -> Vec<u8> {
    packet(0x5500_0001, &big(&[amount]))
}

pub fn plug_pad(number: u8, shape: Shape) -> Vec<u8> {
    let (kind, buttons, abilities) = shape.announced();
    let mut body = vec![number, kind];
    body.extend(abilities.to_le_bytes());
    body.extend(buttons.to_le_bytes());
    packet(0x5500_0004, &body)
}

pub fn pad(number: u8, all: u16, State { buttons, triggers, left, right }: State) -> Vec<u8> {
    let [low, high] = [buttons as u16, (buttons >> 16) as u16];
    let mut body = Vec::with_capacity(26);
    // Limelight's fixed values between those that say something.
    for value in [0x1A, number.into(), all, 0x14, low, u16::from_le_bytes(triggers)] {
        body.extend(value.to_le_bytes());
    }
    for value in [left, right].concat() {
        body.extend(value.to_le_bytes());
    }
    for value in [0x9C, high, 0x55] {
        body.extend(u16::to_le_bytes(value));
    }
    packet(0x0C, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_those_of_the_go_client() {
        assert_eq!(key(0x41, KeyAction::Down, 1), [0, 0, 0, 10, 3, 0, 0, 0, 0, 0x41, 0, 1, 0, 0]);
        assert_eq!(place_mouse(1, -2, (640, 480)), [0, 0, 0, 14, 5, 0, 0, 0, 0, 1, 0xFF, 0xFE, 0, 0, 2, 0x80, 1, 0xE0]);
        assert_eq!(mouse_button(MouseButton::Right, false), [0, 0, 0, 5, 9, 0, 0, 0, 3]);
        assert_eq!((move_mouse(1, -1), scroll(-120)), (vec![0, 0, 0, 8, 7, 0, 0, 0, 0, 1, 0xFF, 0xFF], vec![0, 0, 0, 6, 0x0A, 0, 0, 0, 0xFF, 0x88]));
        assert_eq!(scroll_sideways(120), [0, 0, 0, 6, 1, 0, 0, 0x55, 0, 120]);
        assert_eq!(text("é"), [0, 0, 0, 6, 0x17, 0, 0, 0, 0xC3, 0xA9]);
    }

    #[test]
    fn a_pad_is_where_the_host_reads_it() {
        let state = State { buttons: 0x0010_1000, triggers: [7, 9], left: [-1, 2], right: [3, 4] };
        let all = pad(1, 0b11, state);
        let body = &all[8..];
        assert_eq!((body.len(), &body[2..6], &body[8..12]), (26, &[1, 0, 3, 0][..], &[0, 0x10, 7, 9][..]));
        assert_eq!((&body[12..14], &body[18..20], &body[22..24]), (&[0xFF, 0xFF][..], &[4, 0][..], &[0x10, 0][..]));
        let all = plug_pad(1, Shape::DualShock4);
        assert_eq!(all[8..], [1, 2, 3, 0, 0xFF, 0xFF, 0x10, 0]);
    }
}
