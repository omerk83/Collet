//! Uploads a bug report (Help > Report a problem) to a private GitHub repository: the files
//! are committed under `reports/<id>/` and an issue is opened that embeds the screenshot and
//! links the zip. The token comes from the keychain ([`crate::keys::Keychain::reports`]) and is
//! taken out of every error message.

use std::io::Read as _;
use std::time::Duration;

use serde_json::{Value, json};

use crate::keys::{ApiKey, redact};

/// GitHub's API.
pub const GITHUB_API: &str = "https://api.github.com";

/// How a message starts when the server could not be reached (no connection): the report can
/// be kept and sent later.
pub const UNREACHABLE: &str = "could not reach";

/// What goes up.
pub struct Upload<'a> {
    /// The API address (a test points it at a local server).
    pub api: &'a str,
    /// `owner/name` of the reports repository.
    pub repo: &'a str,
    /// A unique folder name for this report.
    pub id: &'a str,
    /// The issue's title.
    pub title: &'a str,
    /// The issue's text, before the screenshot and the link are added.
    pub body: &'a str,
    /// The issue's label.
    pub label: &'a str,
    /// The screenshot with the marks (PNG).
    pub screenshot: &'a [u8],
    /// The report zip.
    pub zip: &'a [u8],
    /// Tells the relay a second try of the same report from a new one.
    pub report_id: &'a str,
    /// What goes on a public issue as well; only the relay makes one.
    pub public: Option<PublicCopy<'a>>,
}

/// The public copy of a report: exactly what the person was shown.
pub struct PublicCopy<'a> {
    /// The public issue's title.
    pub title: &'a str,
    /// The public issue's text.
    pub body: &'a str,
    /// True to show the screenshot there too.
    pub picture: bool,
}

/// The biggest zip (in bytes) the relay takes; the relay checks the same limit.
pub const RELAY_MAX_ZIP: usize = 26 * 1024 * 1024;

/// Posts the report to the relay (`services/report-relay`), which files it with its own GitHub
/// App: no token and no GitHub account on this side. Returns the address of the public issue,
/// if one was asked for and made.
pub fn send_to_relay(relay: &str, upload: &Upload<'_>) -> Result<Option<String>, String> {
    if upload.zip.len() > RELAY_MAX_ZIP {
        return Err(format!(
            "The report is {} MB; the limit is {} MB. Leave the project files out and send again.",
            upload.zip.len() / (1024 * 1024),
            RELAY_MAX_ZIP / (1024 * 1024)
        ));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();
    let mut body = json!({
        "reportId": upload.report_id,
        "title": upload.title,
        "body": upload.body,
        "label": upload.label,
        "screenshot": base64(upload.screenshot),
        "zip": base64(upload.zip),
    });
    if let Some(public) = &upload.public {
        body["public"] =
            json!({"title": public.title, "body": public.body, "picture": public.picture});
    }
    let mut response = agent
        .post(relay)
        .header("content-type", "application/json")
        .header("user-agent", "collet")
        .send(body.to_string())
        .map_err(|e| format!("{UNREACHABLE} the report server: {e}"))?;
    let status = response.status().as_u16();
    let mut text = String::new();
    let _ = response
        .body_mut()
        .as_reader()
        .take(64 * 1024)
        .read_to_string(&mut text);
    if (200..300).contains(&status) {
        let public = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["public"].as_str().map(str::to_owned));
        return Ok(public);
    }
    let message = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("status {status}"));
    Err(format!("The report server said: {message}"))
}

/// Commits the files and opens the issue; the address of the issue.
pub fn send(token: &ApiKey, upload: &Upload<'_>) -> Result<String, String> {
    run(token, upload).map_err(|e| redact(&e, token))
}

fn run(token: &ApiKey, up: &Upload<'_>) -> Result<String, String> {
    let shot = put(token, up, "screenshot.png", up.screenshot)?;
    let zip = put(token, up, "report.zip", up.zip)?;
    let picture = format!(
        "{}?raw=true",
        shot["content"]["html_url"].as_str().unwrap_or("")
    );
    let link = zip["content"]["html_url"].as_str().unwrap_or("");
    let body = format!(
        "{}\n\n![screenshot]({picture})\n\n[report.zip (project files, details)]({link})",
        up.body
    );
    let issue = call(
        token,
        "POST",
        &format!("{}/repos/{}/issues", up.api, up.repo),
        &json!({"title": up.title, "body": body, "labels": [up.label]}),
    )?;
    issue["html_url"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "GitHub did not return the issue's address.".to_owned())
}

fn put(token: &ApiKey, up: &Upload<'_>, name: &str, bytes: &[u8]) -> Result<Value, String> {
    call(
        token,
        "PUT",
        &format!(
            "{}/repos/{}/contents/reports/{}/{name}",
            up.api, up.repo, up.id
        ),
        &json!({"message": format!("report {}", up.id), "content": base64(bytes)}),
    )
}

fn call(token: &ApiKey, method: &str, url: &str, body: &Value) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();
    let request = if method == "PUT" {
        agent.put(url)
    } else {
        agent.post(url)
    };
    let mut response = request
        .header("authorization", format!("Bearer {}", token.expose()))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "collet")
        .header("content-type", "application/json")
        .send(body.to_string())
        .map_err(|e| format!("{UNREACHABLE} GitHub: {e}"))?;
    let status = response.status().as_u16();
    let mut text = String::new();
    let _ = response
        .body_mut()
        .as_reader()
        .take(2 * 1024 * 1024)
        .read_to_string(&mut text);
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(value);
    }
    let message = value["message"].as_str().unwrap_or("no message");
    Err(match status {
        401 => "GitHub refused the token (expired or wrong). Set it again.".to_owned(),
        403 | 404 => format!(
            "GitHub said {status}: {message}. The token needs write access to Contents and Issues of the reports repository, and the repository name must be right."
        ),
        _ => format!("GitHub said {status}: {message}"),
    })
}

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn base64_matches_the_standard_examples() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    /// A GitHub that answers each request in turn; the requests it saw come back.
    fn fake_github(answers: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().expect("accepts");
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let (head_end, length) = loop {
                    let n = stream.read(&mut buf).expect("reads");
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..at]).to_lowercase();
                        let length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (at + 4, length);
                    }
                };
                while raw.len() < head_end + length {
                    let n = stream.read(&mut buf).expect("reads");
                    raw.extend_from_slice(&buf[..n]);
                }
                seen.push(String::from_utf8_lossy(&raw).into_owned());
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).expect("writes");
            }
            seen
        });
        (url, handle)
    }

    fn upload<'a>(api: &'a str) -> Upload<'a> {
        Upload {
            api,
            repo: "me/reports",
            id: "r1",
            title: "Fillet fails",
            body: "It broke",
            label: "bug",
            screenshot: b"png",
            zip: b"zip",
            report_id: "abcdef0123456789",
            public: None,
        }
    }

    #[test]
    fn two_files_are_committed_then_the_issue_embeds_them() {
        let content = |name: &str| {
            format!(
                r#"{{"content":{{"html_url":"https://github.com/me/reports/blob/main/reports/r1/{name}"}}}}"#
            )
        };
        let (api, server) = fake_github(vec![
            (201, content("screenshot.png")),
            (201, content("report.zip")),
            (
                201,
                r#"{"html_url":"https://github.com/me/reports/issues/7"}"#.to_owned(),
            ),
        ]);
        let token = ApiKey::new("secret-token");
        let url = send(&token, &upload(&api)).expect("sent");
        assert_eq!(url, "https://github.com/me/reports/issues/7");
        let seen = server.join().expect("server");
        assert!(seen[0].starts_with("PUT /repos/me/reports/contents/reports/r1/screenshot.png"));
        assert!(seen[0].contains("cG5n"), "the file is base64 in the body");
        assert!(seen[1].starts_with("PUT /repos/me/reports/contents/reports/r1/report.zip"));
        assert!(seen[2].starts_with("POST /repos/me/reports/issues"));
        assert!(seen[2].contains("screenshot.png?raw=true"));
        assert!(seen[2].to_lowercase().contains("bearer secret-token"));
    }

    #[test]
    fn a_refusal_is_explained_and_never_shows_the_token() {
        let (api, server) = fake_github(vec![(
            404,
            r#"{"message":"Not Found secret-token"}"#.to_owned(),
        )]);
        let token = ApiKey::new("secret-token");
        let error = send(&token, &upload(&api)).expect_err("refused");
        let _ = server.join();
        assert!(error.contains("404") && error.contains("Contents and Issues"));
        assert!(!error.contains("secret-token"), "{error}");
    }

    #[test]
    fn the_relay_gets_one_json_post_and_its_refusal_is_shown() {
        let (api, server) = fake_github(vec![(200, r#"{"ok":true,"public":"u/1"}"#.to_owned())]);
        let mut shared = upload(&api);
        shared.public = Some(PublicCopy {
            title: "shown",
            body: "words",
            picture: false,
        });
        let public = send_to_relay(&format!("{api}/report"), &shared).expect("sent");
        assert_eq!(public.as_deref(), Some("u/1"));
        let seen = server.join().expect("server");
        assert!(seen[0].starts_with("POST /report"));
        assert!(seen[0].contains("\"label\":\"bug\"") && seen[0].contains("\"zip\":\"emlw\""));
        assert!(seen[0].contains("\"reportId\":\"abcdef0123456789\""));
        assert!(seen[0].contains("\"picture\":false"));

        let (api, server) = fake_github(vec![(429, r#"{"error":"Too many reports."}"#.to_owned())]);
        let error = send_to_relay(&format!("{api}/report"), &upload(&api)).expect_err("refused");
        let _ = server.join();
        assert_eq!(error, "The report server said: Too many reports.");
    }

    #[test]
    fn a_zip_over_the_limit_is_refused_before_it_is_sent() {
        let big = vec![0u8; RELAY_MAX_ZIP + 1];
        let mut up = upload("http://127.0.0.1:9");
        up.zip = &big;
        assert!(
            send_to_relay("http://127.0.0.1:9/report", &up)
                .expect_err("too big")
                .contains("Leave the project files out")
        );
    }

    #[test]
    fn a_bad_token_says_so() {
        let (api, server) = fake_github(vec![(401, r#"{"message":"Bad credentials"}"#.to_owned())]);
        let error = send(&ApiKey::new("x"), &upload(&api)).expect_err("refused");
        let _ = server.join();
        assert!(error.contains("refused the token"));
    }
}
