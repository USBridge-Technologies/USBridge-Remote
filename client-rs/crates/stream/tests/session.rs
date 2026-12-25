#![cfg(any(windows, target_os = "linux"))]
//! Sessions against hosts that are not there, through the real library.

use std::{net::TcpListener, sync::mpsc, thread, time::{Duration, Instant}};

use usbridge_stream::{Event, Session, SessionConfig, StartError, VideoFormats, interrupt};

fn config(rtsp_url: String) -> SessionConfig {
    SessionConfig {
        address: "127.0.0.1".into(),
        app_version: "7.1.431.-1".into(),
        gfe_version: "3.23.0.74".into(),
        rtsp_url,
        codec_support: 1,
        formats: VideoFormats::H264,
        width: 1280,
        height: 720,
        fps: 60,
        bitrate_kbps: 10_000,
        key: [1; 16],
        key_id: 1,
        playout_buffer: 0,
    }
}

/// One test, as there can only be one session at a time.
#[test]
fn a_session_that_cannot_start_reports_why_and_frees_its_place() {
    // Hangs up at once.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || listener.incoming().for_each(drop));
    let (send, events) = mpsc::channel();
    let result = Session::start(&config(format!("rtsp://127.0.0.1:{port}")), move |e| drop(send.send(e)));
    assert!(matches!(result, Err(StartError::Failed(_))));
    let events: Vec<Event> = events.iter().collect();
    assert!(events.iter().any(|e| matches!(e, Event::StageFailed { name, .. } if name.contains("RTSP"))), "{events:?}");
    assert!(!events.contains(&Event::Connected));

    // Accepts and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("rtsp://{}", silent.local_addr().unwrap());
    let starting = thread::spawn(move || Session::start(&config(url), |_| {}).map(drop));
    let connection = silent.accept().unwrap();
    assert!(matches!(Session::start(&config("rtsp://127.0.0.1:1".into()), |_| {}), Err(StartError::Busy)));
    let interrupted = Instant::now();
    interrupt();
    // The library notices once the host does something, or after 15 seconds.
    drop(connection);
    drop(silent);
    assert!(starting.join().unwrap().is_err());
    assert!(interrupted.elapsed() < Duration::from_secs(5), "took {:?}", interrupted.elapsed());
}
