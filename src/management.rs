//! Read-only management plane. Never forward a scrape through a worker queue.
mod metrics;
use crate::{
    event,
    resources::{Plan, under_pressure},
};
use beecache::engine::Client;
use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    time::timeout,
};

#[derive(Clone, Default)]
pub struct Report {
    ready: bool,
    at: Option<Instant>,
    text: Arc<str>,
}

impl Report {
    fn fresh(&self) -> bool {
        self.at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
    }
}

fn admission(valid: bool, pressure: bool, full: bool, streak: &mut usize) -> bool {
    *streak = if full { streak.saturating_add(1) } else { 0 };
    valid && !pressure && *streak < 3
}

pub async fn monitor(client: Client, plan: Plan, reports: watch::Sender<Report>) {
    let mut streak = 0;
    let mut previous = false;
    loop {
        let system = plan.sample().await;
        let workers = client.snapshots();
        let valid = workers
            .iter()
            .all(|s| s.is_some_and(|w| w.at.elapsed() < Duration::from_secs(3)));
        let active: usize = workers.iter().flatten().map(|w| w.traffic.active).sum();
        let full =
            active >= plan.connections || workers.iter().flatten().any(|w| w.free_slots == 0);
        let ready = admission(valid, under_pressure(), full, &mut streak);
        if ready != previous {
            event(
                "readiness",
                serde_json::json!({"ready":ready,"workers_fresh":valid,"saturated":full}),
            );
            previous = ready;
        }
        let text = metrics::render(plan, &workers, system, ready);
        reports.send_replace(Report {
            ready,
            at: Some(Instant::now()),
            text: text.into(),
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

pub async fn serve(listener: TcpListener, reports: watch::Receiver<Report>) -> io::Result<()> {
    let slots = Arc::new(Semaphore::new(8));
    loop {
        let permit = slots
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        let reports = reports.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = timeout(Duration::from_secs(2), handle(stream, reports)).await;
        });
    }
}

fn route<'a>(request: &[u8], report: &'a Report) -> (&'static str, &'a str, bool) {
    let bad = ("400 Bad Request", "bad request\n", false);
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut req = httparse::Request::new(&mut headers);
    let Ok(httparse::Status::Complete(n)) = req.parse(request) else {
        return bad;
    };
    if n != request.len()
        || req.headers.iter().any(|h| {
            h.name.eq_ignore_ascii_case("transfer-encoding")
                || (h.name.eq_ignore_ascii_case("content-length") && h.value != b"0")
        })
    {
        return bad;
    }
    if req.method != Some("GET") {
        return ("405 Method Not Allowed", "GET only\n", false);
    }
    match req.path {
        Some("/healthz") => ("200 OK", "ok\n", false),
        Some("/readyz") if report.ready && report.fresh() => ("200 OK", "ready\n", false),
        Some("/metrics") if report.fresh() => ("200 OK", &report.text, true),
        Some("/readyz" | "/metrics") => ("503 Service Unavailable", "unavailable\n", false),
        _ => ("404 Not Found", "not found\n", false),
    }
}

async fn handle(mut stream: TcpStream, reports: watch::Receiver<Report>) -> io::Result<()> {
    let mut buf = vec![0; 8192];
    let mut used = 0;
    while used < buf.len() {
        let n = stream.read(&mut buf[used..]).await?;
        if n == 0 {
            return Ok(());
        }
        let start = used.saturating_sub(3);
        used += n;
        if buf[start..used].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let report = reports.borrow().clone();
    let (status, body, metrics) = route(&buf[..used], &report);
    let content = if metrics {
        "text/plain; version=0.0.4; charset=utf-8"
    } else {
        "text/plain; charset=utf-8"
    };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_requires_fresh_workers_and_recovers_after_saturation() {
        let mut streak = 0;
        assert!(!admission(false, false, false, &mut streak));
        assert!(!admission(true, true, false, &mut streak));
        for expected in [true, true, false, false] {
            assert_eq!(admission(true, false, true, &mut streak), expected);
        }
        assert!(admission(true, false, false, &mut streak));
        let mut state = Report::default();
        let ready = b"GET /readyz HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let health = b"GET /healthz HTTP/1.0\r\n\r\n";
        assert_eq!(route(ready, &state).0, "503 Service Unavailable");
        assert_eq!(route(health, &state).0, "200 OK");
        state.ready = true;
        state.at = Some(Instant::now());
        assert_eq!(route(ready, &state).0, "200 OK");
        state.at = Some(Instant::now() - Duration::from_secs(10));
        assert_eq!(route(ready, &state).0, "503 Service Unavailable");
        assert_eq!(route(health, &state).0, "200 OK");
    }

    #[test]
    fn management_rejects_bodies_methods_and_unknown_paths() {
        let state = Report::default();
        for (line, status) in [
            ("POST /metrics HTTP/1.0", "405"),
            ("GET /secret HTTP/1.0", "404"),
            ("GET /metrics HTTP/1.0\r\nContent-Length: 1", "400"),
            ("GET /metrics HTTP/1.0\r\nTransfer-Encoding: chunked", "400"),
            ("GET /metrics HTTP/1.0\r\n\r\nGET /readyz HTTP/1.0", "400"),
            ("not-http", "400"),
        ] {
            let wire = format!("{line}\r\n\r\n");
            let (result, body, _) = route(wire.as_bytes(), &state);
            assert!(result.starts_with(status));
            assert!(!body.contains("secret"));
        }
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    #[test]
    fn management_fragmented_requests_and_bounds() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                timeout(Duration::from_secs(5), async {
                    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = socket.local_addr().unwrap();
                    let (_tx, rx) = watch::channel(Report::default());
                    let listener = tokio::spawn(serve(socket, rx));
                    let mut s = TcpStream::connect(addr).await.unwrap();
                    s.write_all(b"GET /healthz HTTP/1.0\r\n\r").await.unwrap();
                    tokio::task::yield_now().await;
                    s.write_all(b"\n").await.unwrap();
                    let mut body = String::new();
                    s.read_to_string(&mut body).await.unwrap();
                    assert!(body.starts_with("HTTP/1.1 200 OK") && body.ends_with("\r\n\r\nok\n"));
                    let mut s = TcpStream::connect(addr).await.unwrap();
                    s.write_all(&[b'a'; 8192]).await.unwrap();
                    body.clear();
                    s.read_to_string(&mut body).await.unwrap();
                    assert!(body.starts_with("HTTP/1.1 400"));
                    let mut slow = TcpStream::connect(addr).await.unwrap();
                    assert_eq!(slow.read(&mut [0; 1]).await.unwrap(), 0);
                    listener.abort();
                })
                .await
                .unwrap();
            });
    }
}
