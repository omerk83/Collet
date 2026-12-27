//! Help > Report a problem: the editor opens on a screenshot, the marks go into the saved
//! picture, and the zip and the issue address carry the person's words.

mod common;

use collet_ui::report::bake::Mark;
use eframe::egui;
use egui_kittest::kittest::Queryable as _;

use crate::common::{harness, project};

fn screenshot() -> egui::ColorImage {
    egui::ColorImage::filled([320, 200], egui::Color32::from_rgb(40, 50, 60))
}

#[test]
fn the_help_menu_starts_a_report_and_the_editor_opens_on_the_screenshot() {
    let folder = project("report-open");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Help").click();
    harness.run();
    harness.get_by_label_contains("Report a problem…").click();
    harness.run_steps(6);
    assert!(harness.state_mut().report_tool_mut().is_open());

    // The real capture needs a GPU frame; the editor is driven with a picture instead.
    let ctx = harness.ctx.clone();
    harness
        .state_mut()
        .report_tool_mut()
        .load(&ctx, &screenshot());
    harness.run_steps(10);
    harness.get_by_label("Report a problem");
    harness.get_by_label("Arrow");
    harness.get_by_label("Send report");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_saved_zip_has_the_marks_drawn_in() {
    let folder = project("report-save");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    {
        let tool = harness.state_mut().report_tool_mut();
        tool.open(&ctx, Some("The fillet vanished".to_owned()));
        tool.load(&ctx, &screenshot());
        tool.title = "Fillet vanishes".to_owned();
        tool.marks.push(Mark::Arrow {
            from: [10.0, 100.0],
            to: [300.0, 100.0],
        });
        tool.marks.push(Mark::Pin {
            at: [50.0, 50.0],
            text: "this edge".to_owned(),
        });
    }
    harness.run_steps(10);

    let zip_path = folder.join("report.zip");
    // Taken out of the application and put back: `save_to` needs the model next to the tool.
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.save_to(model, &zip_path);
    assert_eq!(tool.error, None);
    let saved = tool.saved.clone().expect("saved");
    assert!(saved.project_files > 0, "the project came along");

    let mut archive =
        zip::ZipArchive::new(std::fs::File::open(&zip_path).expect("opens")).expect("zip");
    let mut read = |name: &str| {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut archive.by_name(name).expect("entry"), &mut bytes)
            .expect("reads");
        bytes
    };
    let marked = image::load_from_memory(&read("screenshot.png"))
        .expect("png")
        .to_rgba8();
    let plain = image::load_from_memory(&read("screenshot-original.png"))
        .expect("png")
        .to_rgba8();
    assert_eq!(marked.dimensions(), (320, 200));
    assert_eq!(plain.get_pixel(150, 100).0, [40, 50, 60, 255]);
    assert_eq!(
        marked.get_pixel(150, 100).0,
        [230, 40, 40, 255],
        "the arrow is in the picture"
    );
    let text = String::from_utf8(read("report.md")).expect("text");
    assert!(text.contains("The fillet vanished") && text.contains("1. this edge"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_part_file_project_still_puts_its_files_in_the_zip() {
    // The window's model remembers the `.colletprt` it opened, which is a file, not a folder:
    // the report must read the unpacked working copy instead (it once said "0 project files").
    let folder = project("report-colletprt");
    let part = folder.with_extension("colletprt");
    {
        let mut session = collet_app_core::Session::open(&folder).expect("opens");
        session.save_as(&part).expect("saves as a part file");
        session.close().expect("closes");
    }
    let mut harness = harness(Some(part.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    {
        let tool = harness.state_mut().report_tool_mut();
        tool.open(&ctx, None);
        tool.load(&ctx, &screenshot());
    }
    let zip_path = folder.with_extension("zip");
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    assert!(
        model.folder.as_ref().is_some_and(|f| f.is_file()),
        "the model holds the file"
    );
    tool.save_to(model, &zip_path);
    assert_eq!(tool.error, None);
    assert!(tool.saved.expect("saved").project_files > 0);
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_file(&part);
    let _ = std::fs::remove_file(&zip_path);
}

#[test]
fn send_uploads_the_report_and_opens_an_issue_in_one_click() {
    use std::io::{Read, Write};
    use std::sync::Arc;

    use collet_agent::keys::{ApiKey, KeyStore, MemoryKeys};

    // A GitHub on this computer that takes two files and one issue.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let api = format!("http://{}", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for answer in [
            r#"{"content":{"html_url":"https://x/a.png"}}"#,
            r#"{"content":{"html_url":"https://x/r.zip"}}"#,
            r#"{"html_url":"https://x/issues/3"}"#,
        ] {
            let (mut stream, _) = listener.accept().expect("accepts");
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = stream.read(&mut buf).expect("reads");
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_lowercase();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if raw.len() >= at + 4 + length {
                        break;
                    }
                }
            }
            seen.push(String::from_utf8_lossy(&raw[..40.min(raw.len())]).into_owned());
            let reply = format!(
                "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
            stream.write_all(reply.as_bytes()).expect("writes");
        }
        seen
    });

    let folder = project("report-send");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    let keys = Arc::new(MemoryKeys::default());
    {
        let tool = harness.state_mut().report_tool_mut();
        tool.use_destination(keys.clone(), &api, "me/reports");
        tool.open(&ctx, None);
        tool.load(&ctx, &screenshot());
        tool.title = "Fillet vanishes".to_owned();
    }
    // Without a token the button is not offered and the field for it is.
    harness.state_mut().settings_mut().report_to = collet_ui::settings::ReportTo::Private;
    harness.run_steps(10);
    harness.get_by_label_contains("paste a GitHub token");

    keys.set(&ApiKey::new("tok")).expect("keeps");
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.use_destination(keys, &api, "me/reports");
    tool.send(&ctx, model, collet_ui::settings::ReportTo::Private);
    assert_eq!(tool.error, None);
    for _ in 0..200 {
        if !tool.is_sending() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        // The window takes the worker's answer like this, each frame.
        tool.poll_send(&ctx);
    }
    assert_eq!(tool.error, None);
    assert_eq!(tool.sent.as_deref(), Some("https://x/issues/3"));
    let seen = server.join().expect("server");
    assert!(seen[0].starts_with("PUT /repos/me/reports/contents/reports/"));
    assert!(seen[2].starts_with("POST /repos/me/reports/issues"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn reports_go_public_by_default_and_the_card_changes_the_setting() {
    use collet_ui::settings::ReportTo;

    let folder = project("report-choice");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    assert_eq!(harness.state().settings().report_to, ReportTo::Public);
    let ctx = harness.ctx.clone();
    {
        let tool = harness.state_mut().report_tool_mut();
        tool.open(&ctx, None);
        tool.load(&ctx, &screenshot());
    }
    harness.run_steps(10);
    // Public: the public words are shown, and the picture stays private unless ticked.
    harness.get_by_label("Send report");
    harness.get_by_label_contains("Anyone can read this much");
    harness.get_by_label_contains("Include the project files");
    harness
        .get_by_label_contains("Nothing in the picture is private")
        .click();
    harness.run_steps(4);
    assert!(harness.state_mut().report_tool_mut().public_picture);

    harness.get_by_label("Private (developer only)").click();
    harness.run_steps(10);
    assert_eq!(harness.state().settings().report_to, ReportTo::Private);
    harness.get_by_label("Send report");
    harness.get_by_label_contains("Include the project files");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_public_report_makes_the_public_words_without_the_users_names() {
    use collet_ui::settings::ReportTo;

    let folder = project("report-public");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let (relay, server) = fake_relay(1);
    offline_tool(&mut harness, &folder.join("outbox"), &relay);
    harness.state_mut().report_tool_mut().description = format!("broke at /home/{user}/parts");
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.send(&ctx, model, ReportTo::Public);
    finish(&mut tool, &ctx);
    assert_eq!(tool.error, None);
    assert_eq!(tool.sent.as_deref(), Some(PUBLIC_ISSUE));
    let sent = server.join().expect("server");
    let body: serde_json::Value =
        serde_json::from_str(sent[0].split_once("\r\n\r\n").expect("body").1).expect("json");
    assert_eq!(body["public"]["title"], "Fillet vanishes");
    assert_eq!(body["public"]["picture"], false);
    let public = body["public"]["body"].as_str().expect("text");
    if user.len() >= 3 {
        assert!(!public.contains(&user), "{public}");
    }
    assert!(body["reportId"].as_str().expect("id").len() >= 8);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_private_report_goes_through_the_relay_without_any_token() {
    use std::io::{Read, Write};
    use std::sync::Arc;

    use collet_agent::keys::MemoryKeys;
    use collet_ui::settings::ReportTo;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let relay = format!("http://{}/report", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accepts");
        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = stream.read(&mut buf).expect("reads");
            raw.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&raw).to_lowercase();
            if let Some(at) = text.find("\r\n\r\n") {
                let length = text
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if raw.len() >= at + 4 + length {
                    break;
                }
            }
        }
        let answer = r#"{"ok":true}"#;
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
            answer.len()
        );
        stream.write_all(reply.as_bytes()).expect("writes");
        String::from_utf8_lossy(&raw).into_owned()
    });

    let folder = project("report-relay");
    let mut harness = harness(Some(folder.clone()), false);
    harness.state_mut().settings_mut().report_to = ReportTo::Private;
    harness.run();
    let ctx = harness.ctx.clone();
    {
        let tool = harness.state_mut().report_tool_mut();
        tool.use_destination(Arc::new(MemoryKeys::default()), "http://unused", "me/x");
        tool.use_relay(&relay);
        tool.open(&ctx, None);
        tool.load(&ctx, &screenshot());
        tool.title = "Fillet vanishes".to_owned();
    }
    harness.run_steps(10);
    // No token field is offered, and the button is.
    assert!(
        harness
            .query_by_label_contains("paste a GitHub token")
            .is_none()
    );
    harness.get_by_label("Send report");
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.send(&ctx, model, collet_ui::settings::ReportTo::Private);
    for _ in 0..200 {
        if !tool.is_sending() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        tool.poll_send(&ctx);
    }
    assert_eq!(tool.error, None);
    assert_eq!(
        tool.sent.as_deref(),
        Some(""),
        "sent, with no issue address to show"
    );
    let seen = server.join().expect("server");
    assert!(seen.starts_with("POST /report") && seen.contains("Fillet vanishes"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn ctrl_shift_r_starts_a_report() {
    let folder = project("report-key");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    assert!(!harness.state_mut().report_tool_mut().is_open());
    harness.key_combination_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        &[egui::Key::R],
    );
    harness.run_steps(6);
    assert!(harness.state_mut().report_tool_mut().is_open());
    let _ = std::fs::remove_dir_all(&folder);
}

const PUBLIC_ISSUE: &str = "https://github.com/me/x/issues/4";

/// A relay that answers `count` uploads and returns what each one sent.
fn fake_relay(count: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let relay = format!("http://{}/report", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        let mut received = Vec::new();
        for _ in 0..count {
            let (mut stream, _) = listener.accept().expect("accepts");
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = stream.read(&mut buf).expect("reads");
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_lowercase();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if n == 0 || raw.len() >= at + 4 + length {
                        break;
                    }
                }
            }
            let answer = if String::from_utf8_lossy(&raw).contains("\"public\":{") {
                format!(r#"{{"ok":true,"public":"{PUBLIC_ISSUE}"}}"#)
            } else {
                r#"{"ok":true,"public":null}"#.to_owned()
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
            stream.write_all(reply.as_bytes()).expect("writes");
            received.push(String::from_utf8_lossy(&raw).into_owned());
        }
        received
    });
    (relay, server)
}

/// An address nothing answers on, as with no connection.
fn no_connection() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    format!("http://{}/report", listener.local_addr().expect("addr"))
}

fn finish(tool: &mut collet_ui::report::ReportTool, ctx: &egui::Context) {
    for _ in 0..400 {
        if !tool.is_sending() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        tool.poll_send(ctx);
    }
    panic!("still sending");
}

/// A report window as it is after a screenshot, pointed at `relay`, with an outbox.
fn offline_tool(
    harness: &mut egui_kittest::Harness<'_, collet_ui::App>,
    outbox: &std::path::Path,
    relay: &str,
) {
    use std::sync::Arc;

    use collet_agent::keys::MemoryKeys;

    let ctx = harness.ctx.clone();
    let tool = harness.state_mut().report_tool_mut();
    tool.use_destination(Arc::new(MemoryKeys::default()), "http://unused", "me/x");
    tool.use_relay(relay);
    tool.use_outbox(outbox);
    tool.open(&ctx, None);
    tool.load(&ctx, &screenshot());
    tool.title = "Fillet vanishes".to_owned();
}

#[test]
fn a_report_saved_offline_survives_a_restart_and_is_sent_later() {
    use collet_ui::report::ReportTool;
    use collet_ui::settings::ReportTo;

    let folder = project("report-later");
    let outbox = folder.join("outbox");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    offline_tool(&mut harness, &outbox, &no_connection());
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.save_for_later(model, ReportTo::Private)
        .expect("saved");
    assert!(tool.queued);
    assert_eq!(tool.waiting().len(), 1);
    drop(tool);

    // Collet is closed and opened again, with a connection.
    let (relay, server) = fake_relay(1);
    let mut tool = ReportTool::default();
    tool.use_destination(
        std::sync::Arc::new(collet_agent::keys::MemoryKeys::default()),
        "http://unused",
        "me/x",
    );
    tool.use_relay(&relay);
    tool.use_outbox(&outbox);
    assert_eq!(tool.waiting().len(), 1);
    assert_eq!(tool.waiting()[0].title, "Fillet vanishes");
    tool.send_all(&ctx);
    finish(&mut tool, &ctx);
    assert!(tool.waiting().is_empty(), "sent, so no longer waiting");
    let sent = server.join().expect("server");
    assert!(sent[0].contains("Fillet vanishes"), "{}", &sent[0][..200]);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_send_with_no_connection_keeps_the_report() {
    use collet_ui::report::waiting::SAVED_OFFLINE;

    let folder = project("report-unreachable");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    offline_tool(&mut harness, &folder.join("outbox"), &no_connection());
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.send(&ctx, model, collet_ui::settings::ReportTo::Private);
    finish(&mut tool, &ctx);
    assert_eq!(tool.error.as_deref(), Some(SAVED_OFFLINE));
    assert_eq!(tool.waiting().len(), 1);

    // Still offline: trying again leaves it where it is.
    let id = tool.waiting()[0].id.clone();
    tool.send_waiting(&ctx, &id);
    finish(&mut tool, &ctx);
    assert_eq!(tool.waiting().len(), 1);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_waiting_public_report_keeps_its_choices_and_id_until_it_is_sent() {
    use collet_ui::settings::ReportTo;

    let folder = project("report-later-public");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    let (relay, server) = fake_relay(1);
    offline_tool(&mut harness, &folder.join("outbox"), &relay);
    harness.state_mut().report_tool_mut().public_picture = true;
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.save_for_later(model, ReportTo::Public).expect("saved");
    let entry = tool.waiting()[0].clone();
    assert!(entry.picture);
    tool.send_all(&ctx);
    finish(&mut tool, &ctx);
    assert!(tool.waiting().is_empty());
    let sent = server.join().expect("server");
    assert!(sent[0].contains(&format!("\"reportId\":\"{}\"", entry.report_id)));
    assert!(sent[0].contains("\"picture\":true"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_waiting_window_is_in_the_menu_bar_and_remove_asks_twice() {
    use collet_ui::settings::ReportTo;

    let folder = project("report-waiting-window");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    offline_tool(&mut harness, &folder.join("outbox"), &no_connection());
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.save_for_later(model, ReportTo::Private)
        .expect("saved");
    // The report window is closed; the reminder stays.
    let mut fresh = collet_ui::report::ReportTool::default();
    fresh.use_outbox(folder.join("outbox"));
    *harness.state_mut().report_tool_mut() = fresh;
    drop((tool, ctx));
    harness.run_steps(4);
    harness.get_by_label("1 report waiting").click();
    harness.run_steps(6);
    harness.get_by_label("Fillet vanishes");
    harness.get_by_label("Remove").click();
    harness.run_steps(4);
    harness.get_by_label("Really remove?").click();
    harness.run_steps(4);
    harness.get_by_label("No reports are waiting.");
    assert!(harness.query_by_label("1 report waiting").is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_report_edited_after_saving_for_later_can_be_saved_again() {
    let folder = project("report-edit-after-save");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    offline_tool(&mut harness, &folder.join("outbox"), &no_connection());
    harness.run_steps(10);
    harness.get_by_label("Save for later").click();
    harness.run_steps(4);
    assert!(harness.state_mut().report_tool_mut().queued);

    harness.state_mut().report_tool_mut().title = "Fillet vanishes on the top edge".to_owned();
    harness.run_steps(4);
    assert!(!harness.state_mut().report_tool_mut().queued);
    harness.get_by_label("Save for later").click();
    harness.run_steps(4);

    let tool = harness.state_mut().report_tool_mut();
    assert!(tool.queued);
    assert_eq!(
        tool.waiting().len(),
        1,
        "the newer report replaces the older"
    );
    assert_eq!(tool.waiting()[0].title, "Fillet vanishes on the top edge");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_refused_waiting_report_does_not_hold_up_the_others() {
    use std::io::{Read, Write};

    use collet_ui::settings::ReportTo;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let relay = format!("http://{}/report", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        for status in ["400 Bad Request", "200 OK"] {
            let (mut stream, _) = listener.accept().expect("accepts");
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = stream.read(&mut buf).expect("reads");
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_lowercase();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if n == 0 || raw.len() >= at + 4 + length {
                        break;
                    }
                }
            }
            let answer = r#"{"error":"no"}"#;
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
            stream.write_all(reply.as_bytes()).expect("writes");
        }
    });

    let folder = project("report-refused");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let ctx = harness.ctx.clone();
    offline_tool(&mut harness, &folder.join("outbox"), &relay);
    let (mut tool, model) = {
        let app = harness.state_mut();
        (std::mem::take(app.report_tool_mut()), app.model())
    };
    tool.save_for_later(model, ReportTo::Private)
        .expect("saved");
    // A second report, not a new version of the first.
    let kept = folder.join("outbox");
    let first = tool.waiting()[0].clone();
    collet_ui::report::outbox::Outbox::new(&kept)
        .put(first, b"png", b"zip")
        .expect("put");
    tool.use_outbox(&kept);
    assert_eq!(tool.waiting().len(), 2);
    tool.send_all(&ctx);
    finish(&mut tool, &ctx);
    server.join().expect("server");
    assert_eq!(tool.waiting().len(), 1, "the second one went");
    let _ = std::fs::remove_dir_all(&folder);
}
