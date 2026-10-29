// `http …` (docs/spec/oetd-apps.md §3, #15): an HTTPS request for apps, so that they need no TLS code of their
// own. oetd checks the server's certificate (Mozilla's roots); plain http:// is refused, since apps send personal
// data this way. Socket only: neither the editor's CGI nor the MCP tools pass `http`.
use crate::api::{err, esc, unesc};
use std::{fs::File, io::Read, time::Duration};

/// A reply body is returned up to this size; the rest is dropped.
const MAX_REPLY: u64 = 64 << 10;

/// Redirects drop the Authorization header (ureq's default), so a token never follows a redirect elsewhere.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_body(Some(Duration::from_secs(300)))
        .user_agent("oetd")
        .build()
        .into()
}

/// `Name: value` lines, the name a token, the value without control characters.
fn headers(text: &str) -> Result<Vec<(String, String)>, String> {
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| {
        let (n, v) = l.split_once(':').ok_or(format!("header {l}: expected Name: value"))?;
        let n = n.trim();
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) || v.chars().any(char::is_control) {
            return Err(format!("header {n}: not a valid header"));
        }
        Ok((n.to_string(), v.trim().to_string()))
    }).collect()
}

/// `http get|post|put <https-url> <file or -> [<headers>]`: the file is the request body (streamed, with its
/// length); `-` sends none. Headers are `Name: value` lines in the `ui` escapes (`\n` between them).
pub fn request(method: &str, arg: Option<&str>) -> String {
    let usage = "usage: http get|post|put <https-url> <file or -> [<Name: value lines, \\n-escaped>]";
    let mut w = arg.unwrap_or("").splitn(3, ' ');
    let (Some(url), Some(file)) = (w.next(), w.next()) else { return err(usage) };
    if !["get", "post", "put"].contains(&method) {
        return err(usage);
    }
    if !url.starts_with("https://") {
        return err("https:// only");
    }
    let r = (|| {
        let hs = headers(&unesc(w.next().unwrap_or(""))?)?;
        let a = agent();
        let mut rs = match method {
            "get" if file == "-" => hs.iter().fold(a.get(url), |r, (n, v)| r.header(n, v)).call(),
            "get" => return Err("get takes no file: use -".into()),
            _ => {
                let rq = hs.iter().fold(if method == "post" { a.post(url) } else { a.put(url) }, |r, (n, v)| r.header(n, v));
                match file {
                    "-" => rq.send_empty(),
                    f => rq.send(File::open(f).map_err(|e| format!("{f}: {e}"))?),
                }
            }
        }
        .map_err(|e| format!("{url}: {e}"))?;
        let mut body = vec![];
        rs.body_mut().with_config().limit(u64::MAX).reader().take(MAX_REPLY).read_to_end(&mut body).map_err(|e| e.to_string())?;
        Ok(format!("{{\"ok\":true,\"status\":{},\"body\":{}}}", rs.status().as_u16(), esc(&String::from_utf8_lossy(&body))))
    })();
    r.unwrap_or_else(|e: String| err(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_before_any_connection() {
        assert!(request("post", Some("http://example.com/x -")).contains("https:// only"));
        assert!(request("delete", Some("https://example.com/x -")).contains("usage: http"));
        assert!(request("post", Some("https://example.com/x")).contains("usage: http"));
        assert!(request("get", Some("https://example.com/x /etc/passwd")).contains("get takes no file"));
        assert!(request("post", Some("https://example.com/x - Bad Header: 1")).contains("not a valid header"));
        assert!(request("post", Some(r"https://example.com/x - Authorization: Bearer a\nX-Evil: a\u000db")).contains("not a valid header"));
        assert_eq!(headers("Authorization: Bearer abc\nContent-Type: application/x-tar\n").unwrap()[1], ("Content-Type".into(), "application/x-tar".into()));
    }
}
