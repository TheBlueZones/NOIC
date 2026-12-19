//! A session watch owns only the read side. Reconnecting can replay events, never commands.
use super::{Sink, Update, should_skip_event};
use crate::api::{Api, EventAbort, Events};
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

struct Progress {
    socket: Option<EventAbort>,
    delivered: u64,
    pending: Option<Value>,
    recovering: bool,
}

impl Progress {
    fn set_recovering(&mut self, sink: &Sink, active: bool) {
        if self.recovering != active {
            self.recovering = active;
            sink.send(Update::Recovering(active));
        }
    }
}

struct Watch {
    progress: Mutex<Progress>,
    stopped: Condvar,
    sink: Sink,
}

pub(super) struct WatchGuard(Arc<Watch>);

impl Drop for WatchGuard {
    fn drop(&mut self) {
        if let Some(socket) = self.0.progress.lock().unwrap().socket.take() {
            socket.abort();
        }
        self.0.stopped.notify_all();
    }
}

impl WatchGuard {
    pub fn start(api: Api, id: String, sink: Sink, delivered: u64, events: Events, abort: EventAbort) -> Self {
        let watch = Arc::new(Watch {
            progress: Mutex::new(Progress {
                socket: Some(abort),
                delivered,
                pending: None,
                recovering: false,
            }),
            stopped: Condvar::new(),
            sink,
        });
        let reader = watch.clone();
        std::thread::spawn(move || reader.run(api, &id, events));
        Self(watch)
    }

    pub fn refresh(&self, data: Value) {
        let mut progress = self.0.progress.lock().unwrap();
        if progress.socket.is_none() {
            return;
        }
        // An HTTP refresh and the event reader are independent. A stale refresh can erase newer output.
        // An early one must not skip events like returned drafts that are absent from the history.
        let seq = data["seq"].as_u64().unwrap_or_default();
        match seq.cmp(&progress.delivered) {
            std::cmp::Ordering::Less => (),
            std::cmp::Ordering::Equal => self.0.sink.send(Update::Snapshot(data)),
            std::cmp::Ordering::Greater => progress.pending = Some(data),
        }
    }
}

impl Watch {
    fn run(&self, api: Api, id: &str, mut events: Events) {
        let mut failures = 0;
        loop {
            if let Ok(event) = events.next() {
                let mut progress = self.progress.lock().unwrap();
                if progress.socket.is_none() {
                    return;
                }
                if event.is_null() {
                    // heartbeat
                    failures = 0;
                    continue;
                }
                if should_skip_event(&event, progress.delivered) {
                    continue;
                }
                if let Some(seq) = event["seq"].as_u64()
                    && Some(seq) == progress.delivered.checked_add(1)
                {
                    failures = 0;
                    progress.delivered = seq;
                    let deleted = event["type"] == "deleted";
                    self.sink.send(Update::Event(event));
                    if deleted {
                        progress.socket = None;
                        return;
                    }
                    if let Some(snapshot) = progress.pending.take_if(|data| data["seq"] == seq) {
                        self.sink.send(Update::Snapshot(snapshot));
                    }
                    if progress.recovering && seq >= events.head {
                        progress.set_recovering(&self.sink, false);
                    }
                    continue;
                }
                // An out-of-sequence frame is as recoverable as a transport failure.
            }
            drop(events);
            let Some(replacement) = self.recover(&api, id, &mut failures) else {
                return;
            };
            events = replacement;
        }
    }

    fn recover(&self, api: &Api, id: &str, failures: &mut usize) -> Option<Events> {
        // The cancellation handle holds a cloned descriptor. Close both halves before asking for another stream.
        {
            let mut progress = self.progress.lock().unwrap();
            progress.socket.as_ref()?.abort();
            progress.set_recovering(&self.sink, true);
        }
        // Count successful handshakes followed by an immediate close against the same retry budget.
        const RETRY_MS: &[u64] = &[100, 350, 1_000];
        while let Some(&delay) = RETRY_MS.get(*failures) {
            *failures += 1;
            let cursor = {
                let (progress, _) = self
                    .stopped
                    .wait_timeout_while(self.progress.lock().unwrap(), Duration::from_millis(delay), |p| {
                        p.socket.is_some()
                    })
                    .unwrap();
                progress.socket.as_ref()?;
                progress.delivered
            };
            let (next, abort) = match api.open_events(id, Some(cursor)) {
                Ok(Some(opened)) => opened,
                Ok(None) => {
                    self.finish(Update::Event(json!({"type":"deleted"})));
                    return None;
                }
                Err(_) => continue,
            };
            {
                let mut progress = self.progress.lock().unwrap();
                progress.socket.as_ref()?;
                progress.socket = Some(abort);
            }
            if !next.resumed {
                // Subscribe before reading the snapshot. Events up to its cursor will be skipped.
                let Ok(snapshot) = api.snapshot(id) else { continue };
                let mut progress = self.progress.lock().unwrap();
                progress.socket.as_ref()?;
                progress.delivered = snapshot["seq"].as_u64()?;
                progress.pending = None;
                self.sink.send(Update::Snapshot(snapshot));
            }
            // Don't offer Send until the replay has caught up with the head announced in hello.
            let mut progress = self.progress.lock().unwrap();
            progress.socket.as_ref()?;
            if progress.delivered >= next.head {
                progress.set_recovering(&self.sink, false);
            }
            return Some(next);
        }
        self.finish(Update::Offline("会话连接已中断，请重新连接".into()));
        None
    }

    fn finish(&self, update: Update) {
        if self.progress.lock().unwrap().socket.take().is_some() {
            self.sink.send(update);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::{Action, Api, Update, Worker, tests::without_workers};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::time::Duration;

    type Inbox = mpsc::Receiver<(u64, Update)>;
    const TIMEOUT: Duration = Duration::from_secs(5);

    fn start() -> (Worker, Inbox, TcpListener) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (mut worker, inbox) = without_workers();
        let addr = listener.local_addr().unwrap();
        worker.api = Api::from_address(&format!("http://{addr}/?token={}", addr.port())).unwrap();
        (worker, inbox, listener)
    }

    fn request(listener: &TcpListener, path: &str, after: Option<u64>) -> TcpStream {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut lines = BufReader::new(&mut stream).lines().map(Result::unwrap);
        let request = lines.next().unwrap();
        assert!(request.starts_with("GET "), "reconnection must never submit a message");
        assert!(request[4..].starts_with(path));
        let mut cursor = None;
        for line in lines.take_while(|l| !l.is_empty()) {
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("last-event-id: ") {
                cursor = Some(value.parse::<u64>().unwrap());
            }
        }
        assert_eq!(cursor, after);
        stream
    }

    fn send(stream: &mut TcpStream, events: &[Value]) {
        for event in events {
            write!(stream, "data: {event}\n\n").unwrap();
        }
    }

    fn stream(listener: &TcpListener, after: Option<u64>, seq: u64, resumed: bool) -> TcpStream {
        let mut socket = request(listener, "/api/sessions/s1/events ", after);
        let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        socket.write_all(header.as_bytes()).unwrap();
        send(
            &mut socket,
            &[json!({"type":"hello","seq":seq,"resumed":resumed,"state":{"id":"s1"}})],
        );
        socket
    }

    fn reply(listener: &TcpListener, path: &str, data: Value) {
        let mut socket = request(listener, path, None);
        let body = data.to_string();
        let header = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n";
        write!(socket, "{header}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }

    fn snapshot(listener: &TcpListener, seq: u64) {
        reply(
            listener,
            "/api/sessions/s1 ",
            json!({"state":{"id":"s1"},"seq":seq,"history":[]}),
        );
    }

    fn receive(inbox: &Inbox) -> Update {
        let (view, message) = inbox.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(view, 1);
        message
    }

    #[test]
    fn a_disconnect_during_replay_uses_only_the_latest_delivered_cursor() {
        let (mut worker, inbox, listener) = start();
        let server = std::thread::spawn(move || {
            let mut socket = stream(&listener, None, 4, false);
            snapshot(&listener, 4);
            send(&mut socket, &[json!({"type":"text","seq":5,"delta":"前半段"})]);
            drop(socket);
            let mut socket = stream(&listener, Some(5), 7, true);
            send(
                &mut socket,
                &[
                    json!({"type":"text","seq":5,"delta":"前半段"}),
                    json!({"type":"text","seq":6,"delta":"后半段"}),
                ],
            );
            drop(socket);
            let mut socket = stream(&listener, Some(6), 7, true);
            send(&mut socket, &[json!({"type":"idle","seq":7})]);
            // Dropping the guard must close the *replacement* socket as well.
            let mut end = [0u8; 1];
            assert_eq!(socket.read(&mut end).unwrap(), 0);
        });
        worker.watch("s1".into(), None).unwrap();
        assert!(matches!(receive(&inbox), Update::Snapshot(data) if data["seq"] == 4));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["seq"] == 5));
        assert!(matches!(receive(&inbox), Update::Recovering(true)));
        for seq in [6, 7] {
            assert!(matches!(receive(&inbox), Update::Event(data) if data["seq"] == seq));
        }
        assert!(matches!(receive(&inbox), Update::Recovering(false)));
        worker.live = None;
        server.join().unwrap();
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn an_expired_cursor_restores_one_snapshot_and_deletion_while_away_ends_the_watch() {
        let (mut worker, inbox, listener) = start();
        let server = std::thread::spawn(move || {
            let socket = stream(&listener, None, 3, false);
            snapshot(&listener, 3);
            drop(socket);
            let mut socket = stream(&listener, Some(3), 640, false);
            snapshot(&listener, 641);
            send(
                &mut socket,
                &[
                    json!({"type":"text","seq":641,"delta":"already in the snapshot"}),
                    json!({"type":"text","seq":642,"delta":"after"}),
                ],
            );
            drop(socket);
            let mut socket = request(&listener, "/api/sessions/s1/events ", Some(642));
            socket
                .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        worker.watch("s1".into(), None).unwrap();
        assert!(matches!(receive(&inbox), Update::Snapshot(data) if data["seq"] == 3));
        assert!(matches!(receive(&inbox), Update::Recovering(true)));
        assert!(matches!(receive(&inbox), Update::Snapshot(data) if data["seq"] == 641));
        assert!(matches!(receive(&inbox), Update::Recovering(false)));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["delta"] == "after"));
        assert!(matches!(receive(&inbox), Update::Recovering(true)));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["type"] == "deleted"));
        server.join().unwrap();
    }

    #[test]
    fn repeated_handshakes_without_progress_end_in_one_offline_notice() {
        let (mut worker, inbox, listener) = start();
        let server = std::thread::spawn(move || {
            let socket = stream(&listener, None, 0, false);
            snapshot(&listener, 0);
            drop(socket);
            for _ in 0..3 {
                drop(stream(&listener, Some(0), 0, true));
            }
        });
        worker.watch("s1".into(), None).unwrap();
        assert!(matches!(receive(&inbox), Update::Snapshot(_)));
        assert!(matches!(receive(&inbox), Update::Recovering(true)));
        for _ in 0..3 {
            // At the head there is no backlog to wait for, but a fresh handshake does not reset the retry count.
            assert!(matches!(receive(&inbox), Update::Recovering(false)));
            assert!(matches!(receive(&inbox), Update::Recovering(true)));
        }
        assert!(matches!(receive(&inbox), Update::Offline(_)));
        server.join().unwrap();
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn switching_sessions_during_a_reconnect_discards_the_old_socket() {
        let (mut worker, inbox, listener) = start();
        let (started, pending) = mpsc::channel();
        let (release, ready) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let socket = stream(&listener, None, 1, false);
            snapshot(&listener, 1);
            drop(socket);
            let mut next = request(&listener, "/api/sessions/s1/events ", Some(1));
            started.send(()).unwrap();
            ready.recv_timeout(TIMEOUT).unwrap();
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            next.write_all(header.as_bytes()).unwrap();
            send(&mut next, &[json!({"type":"hello","seq":1,"resumed":true})]);
            assert_eq!(next.read(&mut [0; 1]).unwrap(), 0);
        });
        worker.watch("s1".into(), None).unwrap();
        assert!(matches!(receive(&inbox), Update::Snapshot(_)));
        assert!(matches!(receive(&inbox), Update::Recovering(true)));
        pending.recv_timeout(TIMEOUT).unwrap();
        worker.live = None;
        release.send(()).unwrap();
        server.join().unwrap();
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn an_out_of_sequence_frame_is_recovered_from_the_previous_cursor() {
        let (mut worker, inbox, listener) = start();
        let server = std::thread::spawn(move || {
            let mut socket = stream(&listener, None, 3, false);
            snapshot(&listener, 3);
            send(&mut socket, &[json!({"type":"text","seq":5,"delta":"out of order"})]);
            assert_eq!(socket.read(&mut [0; 1]).unwrap(), 0);
            let mut next = stream(&listener, Some(3), 5, true);
            send(
                &mut next,
                &[
                    json!({"type":"text","seq":4,"delta":"first"}),
                    json!({"type":"text","seq":5,"delta":"second"}),
                    json!({"type":"deleted","seq":6}),
                ],
            );
        });
        worker.watch("s1".into(), None).unwrap();
        assert!(matches!(receive(&inbox), Update::Snapshot(_)));
        assert!(matches!(receive(&inbox), Update::Recovering(true)));
        for value in ["first", "second"] {
            assert!(matches!(receive(&inbox), Update::Event(data) if data["delta"] == value));
        }
        assert!(matches!(receive(&inbox), Update::Recovering(false)));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["type"] == "deleted"));
        server.join().unwrap();
    }

    #[test]
    fn late_refresh_never_erases_new_events_or_swallows_a_returned_draft() {
        let (mut worker, inbox, listener) = start();
        let (tx, rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = stream(&listener, None, 5, false);
            snapshot(&listener, 5);
            send(&mut socket, &[json!({"type":"user","seq":6})]);
            snapshot(&listener, 5);
            reply(&listener, "/api/state", json!({}));
            snapshot(&listener, 8);
            reply(&listener, "/api/state", json!({}));
            rx.recv_timeout(TIMEOUT).unwrap();
            send(
                &mut socket,
                &[
                    json!({"type":"returned","texts":["原草稿"],"seq":7}),
                    json!({"type":"idle","seq":8}),
                    json!({"type":"deleted","seq":9}),
                ],
            );
        });
        worker.watch("s1".into(), None).unwrap();
        assert!(matches!(receive(&inbox), Update::Snapshot(_)));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["seq"] == 6));
        for _ in 0..2 {
            worker.handle(Action::Refresh).unwrap();
            assert!(matches!(receive(&inbox), Update::Overview(_)));
        }
        tx.send(()).unwrap();
        assert!(matches!(receive(&inbox), Update::Event(data) if data["texts"][0] == "原草稿"));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["type"] == "idle"));
        assert!(matches!(receive(&inbox), Update::Snapshot(data) if data["seq"] == 8));
        assert!(matches!(receive(&inbox), Update::Event(data) if data["type"] == "deleted"));
        server.join().unwrap();
    }
}
