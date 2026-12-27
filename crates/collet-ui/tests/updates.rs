//! The update notice: Collet asks before it looks, remembers the answer, and says when there
//! is a newer release. The "release" comes from a local server.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use collet_ui::settings::UpdateCheck;
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

/// An address whose latest release is version 999.0.0.
fn releases() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/latest", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("a request");
            let _ = stream.read(&mut [0; 4096]);
            let body = r#"{"tag_name":"v999.0.0"}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

fn window(settings: &Path, url: &str) -> Harness<'static, App> {
    let options = Options {
        settings: Some(settings.to_owned()),
        ..Options::default()
    };
    let url = url.to_owned();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| {
            let mut app = App::new(cc, &options);
            app.look_for_updates(&url);
            app
        });
    harness.run();
    harness
}

/// Draws frames until the answer from the server is on screen. One frame at a time: the answer's
/// repaint may arrive mid-run, which `run` would take for a window that never settles.
fn wait_for(harness: &mut Harness<'_, App>, label: &str) {
    for _ in 0..1000 {
        harness.step();
        if harness.query_by_label_contains(label).is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never showed: {label}");
}

fn temporary(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

#[test]
fn asks_first_then_tells_and_can_skip_a_version() {
    let folder = temporary("updates-yes");
    let file = folder.join("settings.json");
    let url = releases();

    let mut harness = window(&file, &url);
    harness.get_by_label_contains("May Collet ask GitHub");
    assert!(harness.query_by_label_contains("is available").is_none());
    harness.get_by_label("Check for new versions").click();
    wait_for(&mut harness, "Collet 999.0.0 is available");
    assert_eq!(harness.state().settings().updates, UpdateCheck::On);

    harness.get_by_label("Skip this version").click();
    harness.run();
    assert!(harness.query_by_label_contains("is available").is_none());
    drop(harness);

    // The next start looks again without asking, and keeps quiet about the skipped version.
    let mut harness = window(&file, &url);
    assert!(harness.query_by_label_contains("May Collet").is_none());
    for _ in 0..20 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(harness.query_by_label_contains("is available").is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn no_means_never_and_is_remembered() {
    let folder = temporary("updates-no");
    let file = folder.join("settings.json");
    let mut harness = window(&file, "http://127.0.0.1:9/never-asked");
    harness.get_by_label("No").click();
    harness.run();
    assert!(harness.query_by_label_contains("May Collet").is_none());
    drop(harness);

    let harness = window(&file, "http://127.0.0.1:9/never-asked");
    assert_eq!(harness.state().settings().updates, UpdateCheck::Off);
    assert!(harness.query_by_label_contains("May Collet").is_none());
    let _ = std::fs::remove_dir_all(&folder);
}
