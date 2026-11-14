//! Scripted fake SMTP server for worker and queue tests (plan 2.13).
//!
//! Speaks just enough SMTP for lettre (no AUTH, no TLS). The reply to the end of each message
//! (`<CRLF>.<CRLF>`) is taken from the script: the n-th received message uses `script[n]`, and
//! the last entry repeats once the script is used up.
// Not every test file uses every helper.
#![allow(dead_code)]

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use regex::Regex;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// `250 OK` after the message.
    Accept250,
    /// `451` after the message (transient failure).
    Transient451,
    /// `550` after the message (permanent failure).
    Permanent550,
    /// The message is received, then no reply is ever sent.
    AcceptThenHang,
}

/// One message as the server saw it.
#[derive(Debug, Clone)]
pub struct ReceivedMessage {
    /// Envelope recipients (`RCPT TO`).
    pub rcpt: Vec<String>,
    /// Raw `DATA` section (headers and encoded body).
    pub data: String,
}

impl ReceivedMessage {
    /// Decoded text of every MIME part, joined. Handles quoted-printable and base64.
    pub fn decoded_text(&self) -> String {
        fn collect(mail: &mailparse::ParsedMail<'_>, out: &mut String) {
            if mail.subparts.is_empty() {
                if let Ok(body) = mail.get_body() {
                    out.push_str(&body);
                    out.push('\n');
                }
            }
            for part in &mail.subparts {
                collect(part, out);
            }
        }
        let mut out = String::new();
        let parsed = mailparse::parse_mail(self.data.as_bytes()).expect("parse mail");
        collect(&parsed, &mut out);
        out
    }

    /// Decoded body of the first MIME part whose content type is `mimetype`
    /// (`text/plain`, `text/html`).
    pub fn part(&self, mimetype: &str) -> String {
        fn find(mail: &mailparse::ParsedMail<'_>, mimetype: &str) -> Option<String> {
            if mail.subparts.is_empty() && mail.ctype.mimetype == mimetype {
                return mail.get_body().ok();
            }
            mail.subparts.iter().find_map(|p| find(p, mimetype))
        }
        let parsed = mailparse::parse_mail(self.data.as_bytes()).expect("parse mail");
        find(&parsed, mimetype).unwrap_or_else(|| panic!("no {mimetype} part in the mail"))
    }

    /// Value of the top-level header `name` (case-insensitive), decoded.
    pub fn header(&self, name: &str) -> Option<String> {
        use mailparse::MailHeaderMap;
        let parsed = mailparse::parse_mail(self.data.as_bytes()).expect("parse mail");
        parsed.headers.get_first_value(name)
    }

    /// The raw one-time token in the mail link (`?token=<43 url-safe chars>`).
    pub fn token(&self) -> String {
        let re = Regex::new(r"token=([A-Za-z0-9_-]{43})").expect("regex");
        re.captures(&self.decoded_text())
            .unwrap_or_else(|| panic!("no token link in mail:\n{}", self.decoded_text()))[1]
            .to_string()
    }
}

pub struct FakeSmtp {
    addr: std::net::SocketAddr,
    messages: Arc<Mutex<Vec<ReceivedMessage>>>,
    connections: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl FakeSmtp {
    /// Listen on `addr` (use `127.0.0.1:0` for a free port). Retries binding briefly because the
    /// previous test's listener may still be closing.
    pub async fn start(addr: &str, script: Vec<Reply>) -> Self {
        assert!(!script.is_empty(), "script needs at least one reply");
        let mut attempts = 0;
        let listener = loop {
            match TcpListener::bind(addr).await {
                Ok(l) => break l,
                Err(e) if attempts < 40 => {
                    attempts += 1;
                    let _ = e;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => panic!("cannot bind fake SMTP on {addr}: {e}"),
            }
        };
        let addr = listener.local_addr().expect("local addr");
        let messages = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let counter = Arc::new(AtomicUsize::new(0));
        let task = {
            let messages = messages.clone();
            let connections = connections.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        return;
                    };
                    connections.fetch_add(1, Ordering::SeqCst);
                    tokio::spawn(serve(
                        stream,
                        script.clone(),
                        counter.clone(),
                        messages.clone(),
                    ));
                }
            })
        };
        Self {
            addr,
            messages,
            connections,
            task,
        }
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn messages(&self) -> Vec<ReceivedMessage> {
        self.messages.lock().expect("lock").clone()
    }

    /// TCP connections accepted so far.
    pub fn connection_count(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// Wait until `n` messages arrived (or panic after `timeout`).
    pub async fn wait_for_messages(&self, n: usize, timeout: Duration) -> Vec<ReceivedMessage> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let got = self.messages();
            if got.len() >= n {
                return got;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "expected {n} messages, got {}",
                got.len()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for FakeSmtp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(
    stream: tokio::net::TcpStream,
    script: Vec<Reply>,
    counter: Arc<AtomicUsize>,
    messages: Arc<Mutex<Vec<ReceivedMessage>>>,
) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    if write.write_all(b"220 fake.test ESMTP\r\n").await.is_err() {
        return;
    }
    let mut rcpt: Vec<String> = Vec::new();
    while let Ok(Some(line)) = lines.next_line().await {
        let upper = line.to_ascii_uppercase();
        let reply: Option<&[u8]> = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
            Some(b"250 fake.test\r\n")
        } else if upper.starts_with("MAIL FROM") {
            rcpt.clear();
            Some(b"250 OK\r\n")
        } else if upper.starts_with("RCPT TO") {
            rcpt.push(
                line[7..]
                    .trim_start_matches(':')
                    .trim()
                    .trim_matches(|c| c == '<' || c == '>')
                    .to_string(),
            );
            Some(b"250 OK\r\n")
        } else if upper.starts_with("RSET") || upper.starts_with("NOOP") {
            Some(b"250 OK\r\n")
        } else if upper.starts_with("QUIT") {
            let _ = write.write_all(b"221 bye\r\n").await;
            return;
        } else if upper.starts_with("DATA") {
            if write.write_all(b"354 go ahead\r\n").await.is_err() {
                return;
            }
            let mut data = String::new();
            loop {
                match lines.next_line().await {
                    Ok(Some(l)) if l == "." => break,
                    Ok(Some(l)) => {
                        data.push_str(&l);
                        data.push_str("\r\n");
                    }
                    _ => return,
                }
            }
            let n = counter.fetch_add(1, Ordering::SeqCst);
            messages.lock().expect("lock").push(ReceivedMessage {
                rcpt: std::mem::take(&mut rcpt),
                data,
            });
            match script[n.min(script.len() - 1)] {
                Reply::Accept250 => Some(b"250 2.0.0 queued\r\n"),
                Reply::Transient451 => Some(b"451 4.3.0 try again later\r\n"),
                Reply::Permanent550 => Some(b"550 5.1.1 rejected\r\n"),
                Reply::AcceptThenHang => {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    return;
                }
            }
        } else {
            Some(b"502 not implemented\r\n")
        };
        if let Some(reply) = reply {
            if write.write_all(reply).await.is_err() {
                return;
            }
        }
    }
}
