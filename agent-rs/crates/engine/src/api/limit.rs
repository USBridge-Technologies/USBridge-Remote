//! How often one address may ask.

use std::{collections::HashMap, net::IpAddr, sync::Mutex, time::Instant};

use crate::engine::lock;

/// More addresses than this are not kept in mind without need.
const MOST: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pace {
    /// Mouse, keyboard and clipboard.
    Realtime,
    Usual,
    /// Where somebody could try out tokens.
    Entry,
    Pin,
}

impl Pace {
    /// Requests a second, and how many at once.
    fn limits(self) -> (f32, f32) {
        match self {
            Self::Realtime => (100.0, 200.0),
            Self::Usual => (20.0, 40.0),
            Self::Entry => (3.0, 5.0),
            Self::Pin => (0.5, 3.0),
        }
    }
}

#[derive(Default)]
pub struct Limiter(Mutex<HashMap<(Pace, IpAddr), (f32, Instant)>>);

fn left(pace: Pace, (tokens, at): (f32, Instant), now: Instant) -> f32 {
    let (rate, burst) = pace.limits();
    (tokens + (now - at).as_secs_f32() * rate).min(burst)
}

impl Limiter {
    pub fn allows(&self, pace: Pace, from: IpAddr, now: Instant) -> bool {
        let mut buckets = lock(&self.0);
        if buckets.len() >= MOST {
            buckets.retain(|(pace, _), bucket| left(*pace, *bucket, now) < pace.limits().1);
        }
        let bucket = buckets.entry((pace, from)).or_insert((pace.limits().1, now));
        let tokens = left(pace, *bucket, now);
        let allowed = tokens >= 1.0;
        *bucket = (if allowed { tokens - 1.0 } else { tokens }, now);
        allowed
    }
}

#[cfg(test)]
mod tests {
    use std::{net::Ipv4Addr, time::Duration};

    use super::*;

    #[test]
    fn each_address_has_its_own_measure() {
        let (limiter, now) = (Limiter::default(), Instant::now());
        let (a, b) = (IpAddr::from([10, 0, 0, 1]), IpAddr::from([10, 0, 0, 2]));
        assert_eq!((0..5).filter(|_| limiter.allows(Pace::Pin, a, now)).count(), 3);
        assert!(limiter.allows(Pace::Pin, b, now) && limiter.allows(Pace::Usual, a, now));
        assert!(!limiter.allows(Pace::Pin, a, now + Duration::from_secs(1)));
        assert!(limiter.allows(Pace::Pin, a, now + Duration::from_secs(3)));
    }

    #[test]
    fn does_not_grow_without_end() {
        let (limiter, start) = (Limiter::default(), Instant::now());
        for i in 0..20_000u32 {
            limiter.allows(Pace::Usual, Ipv4Addr::from(i).into(), start + Duration::from_millis(u64::from(i)));
        }
        assert!(lock(&limiter.0).len() <= MOST);
    }
}
