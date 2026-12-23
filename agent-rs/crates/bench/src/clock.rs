//! The time the picture carries. Behind a KVM it has to be the KVM's, since
//! the client compares it with that.

use std::{io::{self, BufRead, BufReader, Read, Write}, net::{TcpStream, ToSocketAddrs}, sync::{Arc, Mutex, PoisonError}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

const EVERY: Duration = Duration::from_millis(400);
const BURST: usize = 6;
/// Older readings say nothing about now, in microseconds.
const WINDOW: f64 = 20e6;
/// No crystal is worse.
const DRIFT: f64 = 500e-6;
const PATIENCE: Duration = Duration::from_secs(1);

/// All in microseconds: when it was asked here, what it said, and how long the
/// answer took.
#[derive(Debug, Clone, Copy)]
struct Reading {
    here: f64,
    there: f64,
    took: f64,
}

/// `there = offset + rate * here`. Two crystals are never quite as fast.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    offset: f64,
    rate: f64,
}

/// Through the quickest readings: the slower one was, the less it is known
/// when the other clock was read.
fn fit(all: &[Reading]) -> Line {
    let mut took: Vec<f64> = all.iter().map(|r| r.took).collect();
    took.sort_by(f64::total_cmp);
    let limit = took[took.len() / 4] + 30.0;
    let quick: Vec<_> = all.iter().filter(|r| r.took <= limit).collect();
    // Around the first one, so that the sums stay small and exact.
    let (here, there) = (quick[0].here, quick[0].there);
    let n = quick.len() as f64;
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
    for reading in &quick {
        let x = reading.here - here;
        let y = reading.there - there - x;
        (sx, sy, sxx, sxy) = (sx + x, sy + y, sxx + x * x, sxy + x * y);
    }
    let spread = n * sxx - sx * sx;
    let long_enough = quick.len() >= 4 && quick[quick.len() - 1].here - here > 2e6 && spread > 0.0;
    let drift = if long_enough { ((n * sxy - sx * sy) / spread).clamp(-DRIFT, DRIFT) } else { 0.0 };
    let rate = 1.0 + drift;
    Line { offset: there + (sy - drift * sx) / n - rate * here, rate }
}

/// `http://host:port/path`, asked over one connection.
struct Asker {
    host: String,
    path: String,
    line: Option<BufReader<TcpStream>>,
}

impl Asker {
    fn new(url: &str) -> Option<Self> {
        let (host, path) = url.strip_prefix("http://")?.split_once('/')?;
        let host = if host.contains(':') { host.to_owned() } else { format!("{host}:80") };
        Some(Self { host, path: format!("/{path}"), line: None })
    }

    fn try_ask(&mut self) -> io::Result<f64> {
        let line = match &mut self.line {
            Some(line) => line,
            empty => {
                let address = self.host.to_socket_addrs()?.next().ok_or(io::ErrorKind::NotFound)?;
                let new = TcpStream::connect_timeout(&address, PATIENCE)?;
                new.set_nodelay(true)?;
                new.set_read_timeout(Some(PATIENCE))?;
                empty.insert(BufReader::new(new))
            }
        };
        line.get_mut().write_all(format!("GET {} HTTP/1.1\r\nHost: {}\r\n\r\n", self.path, self.host).as_bytes())?;
        let (mut text, mut length) = (String::new(), 0);
        while { text.clear(); line.read_line(&mut text)? > 2 } {
            if let Some(value) = text.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().map_err(io::Error::other)?;
            }
        }
        let mut body = vec![0; length.min(256)];
        line.read_exact(&mut body)?;
        let told: serde_json::Value = serde_json::from_slice(&body)?;
        told["us"].as_f64().filter(|us| *us > 0.0).ok_or_else(|| io::Error::other("it does not tell the time"))
    }

    fn ask(&mut self) -> io::Result<f64> {
        // The next one gets a new connection.
        self.try_ask().inspect_err(|_| self.line = None)
    }
}

/// Tells the time in microseconds since 1970.
#[derive(Clone)]
pub struct Clock {
    start: Instant,
    line: Arc<Mutex<Option<Line>>>,
}

impl Clock {
    /// Of this computer.
    pub fn own() -> Self {
        Self { start: Instant::now(), line: Arc::default() }
    }

    fn here(&self) -> f64 {
        self.start.elapsed().as_nanos() as f64 / 1e3
    }

    pub fn now(&self) -> u64 {
        let line = *self.line.lock().unwrap_or_else(PoisonError::into_inner);
        match line {
            Some(line) => (line.offset + line.rate * self.here()) as u64,
            None => SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros() as u64,
        }
    }

    /// Of whoever answers there. Until it does, that of this computer.
    pub fn of(url: &str) -> Option<Self> {
        let clock = Self::own();
        let mut asker = Asker::new(url)?;
        let (me, url) = (clock.clone(), url.to_owned());
        thread::spawn(move || {
            let mut readings: Vec<Reading> = Vec::new();
            loop {
                if let Err(error) = me.follow(&mut asker, &mut readings) {
                    tracing::warn!(target: "bench", url, %error, "that clock cannot be read");
                }
                thread::sleep(EVERY);
            }
        });
        Some(clock)
    }

    fn follow(&self, asker: &mut Asker, readings: &mut Vec<Reading>) -> io::Result<()> {
        let mut read = || {
            let before = self.here();
            let there = asker.ask()?;
            let after = self.here();
            Ok(Reading { here: (before + after) / 2.0, there, took: after - before })
        };
        let burst: Vec<io::Result<Reading>> = (0..BURST).map(|_| read()).collect();
        let (good, bad): (Vec<_>, Vec<_>) = burst.into_iter().partition(Result::is_ok);
        let Some(best) = good.into_iter().flatten().min_by(|a, b| a.took.total_cmp(&b.took)) else {
            return Err(bad.into_iter().find_map(Result::err).unwrap_or_else(|| io::ErrorKind::NotFound.into()));
        };
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        // Somebody set one of the clocks: what was before belongs to another line.
        if line.is_some_and(|l| best.took < 2000.0 && (best.there - (l.offset + l.rate * best.here)).abs() > 1000.0 + best.took / 2.0) {
            readings.clear();
        }
        readings.push(best);
        readings.retain(|r| r.here >= best.here - WINDOW);
        *line = Some(fit(readings));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn slow_answers_do_not_count() {
        let readings: Vec<Reading> = (0..40).map(|n| {
            let here = f64::from(n) * 4e5;
            let slow = n % 5 == 4;
            Reading { here, there: 1e15 + here * 1.00002 + if slow { 900.0 } else { 0.0 }, took: if slow { 2000.0 } else { 200.0 } }
        }).collect();
        let line = fit(&readings);
        assert!((line.rate - 1.00002).abs() < 1e-7, "{line:?}");
        assert!((line.offset - 1e15).abs() < 2.0, "{line:?}");
    }

    #[test]
    fn follows_another_clock() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api/bench/time", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut line = String::new();
                while stream.read_line(&mut line).is_ok_and(|n| n > 0) {
                    if line == "\r\n" {
                        let told = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros() + 3_600_000_000;
                        let body = format!("{{\"us\":{told}}}");
                        write!(stream.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
                    }
                    line.clear();
                }
            }
        });
        let clock = Clock::of(&url).unwrap();
        let own = Clock::own();
        let start = Instant::now();
        while clock.now() < own.now() + 3_599_000_000 {
            assert!(start.elapsed() < Duration::from_secs(5), "it does not follow");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(clock.now().abs_diff(own.now() + 3_600_000_000) < 50_000);
        assert!(Clock::of("https://elsewhere").is_none());
    }
}
