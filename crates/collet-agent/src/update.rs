//! Whether a newer Collet has been released. One GET of the public "latest release" address:
//! no token, no version, no identifier, nothing about the user or their work. Every failure
//! (offline, a private repository, a changed answer) means "nothing to say".

use std::io::Read;
use std::time::Duration;

/// GitHub's latest release that is neither a draft nor a prerelease.
pub const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/omerk83/Collet/releases/latest";

/// The page a person downloads `version` from. Built here, so that no address from the network
/// is ever opened.
pub fn release_page(version: &str) -> String {
    format!("https://github.com/omerk83/Collet/releases/tag/v{version}")
}

/// The version released at `url`, if it is newer than `current`; `None` for anything else.
pub fn newer_release(url: &str, current: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    // GitHub refuses a request without a user agent; this one names the program only.
    let mut response = agent
        .get(url)
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "collet")
        .call()
        .ok()?;
    let mut text = String::new();
    response
        .body_mut()
        .as_reader()
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    let release: serde_json::Value = serde_json::from_str(&text).ok()?;
    let tag = release["tag_name"].as_str()?;
    let version = tag.strip_prefix('v')?;
    (numbers(version)? > numbers(current)?).then(|| version.to_owned())
}

/// `1.2.3` as numbers; `None` if it is anything else.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.');
    let mut out = [0; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    /// Answers one request with `status` and `body`; returns the address and the request.
    fn serve(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}/latest", listener.local_addr().expect("address"));
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a request");
            let mut request = [0; 4096];
            let read = stream.read(&mut request).expect("read");
            stream.write_all(answer.as_bytes()).expect("write");
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        (url, served)
    }

    #[test]
    fn a_newer_release_is_named_and_the_request_says_nothing_about_the_user() {
        let (url, served) = serve("200 OK", r#"{"tag_name":"v0.10.0"}"#);
        assert_eq!(newer_release(&url, "0.9.4").as_deref(), Some("0.10.0"));
        let request = served.join().expect("served").to_ascii_lowercase();
        assert!(request.starts_with("get /latest http/1.1"), "{request}");
        assert!(request.contains("user-agent: collet\r\n"), "{request}");
        for sent in ["authorization", "cookie", "0.9.4"] {
            assert!(!request.contains(sent), "{request}");
        }
    }

    #[test]
    fn quiet_for_the_same_or_older_release_a_private_repository_and_no_network() {
        for (status, body) in [
            ("200 OK", r#"{"tag_name":"v0.2.0"}"#),
            ("200 OK", r#"{"tag_name":"v0.1.9"}"#),
            ("200 OK", r#"{"tag_name":"v9.9.9-rc1"}"#),
            ("200 OK", r#"{"tag_name":"v9.9.9/../../x"}"#),
            ("200 OK", "<html>sign in to the wifi</html>"),
            ("404 Not Found", r#"{"message":"Not Found"}"#),
            ("403 Forbidden", r#"{"tag_name":"v9.9.9"}"#),
        ] {
            let (url, served) = serve(status, body);
            assert_eq!(newer_release(&url, "0.2.0"), None, "{status} {body}");
            served.join().expect("served");
        }
        let unused = TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}/latest", unused.local_addr().expect("address"));
        drop(unused);
        assert_eq!(newer_release(&url, "0.2.0"), None);
    }
}
