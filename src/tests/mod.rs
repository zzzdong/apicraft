//! Headless integration tests.

mod features;
mod http;
mod regressions;
mod runner;
mod ui;
mod workspace;

use crate::app::{WINDOW_SIZE, spec};
use crate::state::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rune::{App, Env, Key, KeyEvent, Runtime, TextEdit};

#[derive(Clone, Debug)]
struct Captured {
    request_line: String,
    headers: Vec<(String, String)>,
    body: String,
}

struct TestServer {
    base: String,
    captured: mpsc::Receiver<Captured>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(expected: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().expect("server address");
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            for _ in 0..expected {
                let (mut stream, _) = listener.accept().expect("accept connection");
                let captured = read_request(&stream);
                let method = captured
                    .request_line
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                let path = captured
                    .request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("");
                let header_test =
                    header(&captured.headers, "x-test").unwrap_or_else(|| "<none>".to_owned());
                let body = format!(
                    "method={method}\npath={path}\nbody={}\nx-test={header_test}",
                    captured.body
                );
                tx.send(captured).ok();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream
                    .write_all(response.as_bytes())
                    .expect("write response");
                stream.flush().ok();
            }
        });
        Self {
            base: format!("http://{addr}"),
            captured: rx,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn join(mut self) -> Vec<Captured> {
        let mut requests = Vec::new();
        while let Ok(request) = self.captured.try_recv() {
            requests.push(request);
        }
        if let Some(handle) = self.handle.take() {
            handle.join().expect("test server thread");
        }
        while let Ok(request) = self.captured.try_recv() {
            requests.push(request);
        }
        requests
    }
}

fn read_request(stream: &TcpStream) -> Captured {
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut request_line = String::new();
    reader.read_line(&mut request_line).expect("request line");
    let request_line = request_line.trim_end().to_owned();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("header line");
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    let length = header(&headers, "content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body).expect("request body");
    }
    Captured {
        request_line,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

fn header(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
}

fn runtime() -> Runtime<PostmanState> {
    let mut rt = App::new(spec()).headless_runtime(WINDOW_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}

fn wait_for_reply(rt: &mut Runtime<PostmanState>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        rt.frame(0.05);
        let draft = rt.state.active_draft().expect("active draft");
        if !draft.in_flight && (draft.response.is_some() || draft.error.is_some()) {
            rt.frame(0.05);
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the response"
        );
        thread::sleep(Duration::from_millis(5));
    }
}
