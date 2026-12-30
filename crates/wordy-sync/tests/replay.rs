//! What survives a connection that drops, against a room played by the test.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use tungstenite::{Message, WebSocket};
use wordy_doc::{NodeKind, Project, Space};
use wordy_sync::cloud::{fetch_project, RoomEvent, RoomHandle, RoomOptions};
use wordy_sync::loro::ExportMode;

const PATIENCE: Duration = Duration::from_secs(20);
const UPLOAD: &[u8] = b"notes from the desk";

struct Server {
    listener: TcpListener,
    url: String,
}

impl Server {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        Self { listener, url }
    }

    fn accept(&self) -> Client {
        let (tcp, _) = self.listener.accept().unwrap();
        tcp.set_read_timeout(Some(PATIENCE)).unwrap();
        Client(tungstenite::accept(tcp).unwrap())
    }

    fn take_upload(&self) {
        let (mut tcp, _) = self.listener.accept().unwrap();
        tcp.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut request = Vec::new();
        while !request.ends_with(UPLOAD) {
            let mut chunk = [0; 1024];
            let n = tcp.read(&mut chunk).unwrap();
            assert!(n > 0, "the upload was cut short");
            request.extend_from_slice(&chunk[..n]);
        }
        tcp.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    }
}

/// The app's end of the socket, as the server sees it.
struct Client(WebSocket<TcpStream>);

impl Client {
    fn hello(&mut self) -> u64 {
        loop {
            if let Message::Text(text) = self.0.read().unwrap() {
                let msg: serde_json::Value = serde_json::from_str(&text).unwrap();
                assert_eq!(msg["t"], "hello");
                return msg["since"].as_u64().unwrap();
            }
        }
    }

    fn expect(&mut self, kind: &str) {
        loop {
            if let Message::Text(text) = self.0.read().unwrap() {
                let msg: serde_json::Value = serde_json::from_str(&text).unwrap();
                assert_eq!(msg["t"], kind);
                return;
            }
        }
    }

    fn say(&mut self, msg: serde_json::Value) {
        self.0.send(Message::Text(msg.to_string().into())).unwrap();
    }

    fn welcome(&mut self, head: u64, reset: bool) {
        self.say(serde_json::json!({
            "t": "welcome", "version": 1, "head": head, "base": 0, "from": 0, "reset": reset, "role": "owner"
        }));
    }

    fn update(&mut self, seq: u64, bytes: &[u8]) {
        let mut frame = seq.to_be_bytes().to_vec();
        frame.extend_from_slice(bytes);
        self.0.send(Message::Binary(frame.into())).unwrap();
    }

    fn ack(&mut self, seq: u64) {
        self.say(serde_json::json!({ "t": "ack", "seq": seq }));
    }

    fn synced(&mut self, head: u64) {
        self.say(serde_json::json!({ "t": "synced", "head": head }));
    }
}

fn join(server: &Server, since: u64) -> (RoomHandle, mpsc::Receiver<RoomEvent>) {
    join_with(server, since, "/nonexistent/assets".into())
}

fn join_with(server: &Server, since: u64, assets_dir: PathBuf) -> (RoomHandle, mpsc::Receiver<RoomEvent>) {
    let (tx, rx) = mpsc::channel();
    let room = RoomHandle::start(
        RoomOptions {
            server: server.url.clone(),
            token: "token".into(),
            project_id: "project".into(),
            project_name: "Novel".into(),
            assets_dir,
            since,
            dictionary: Vec::new(),
        },
        move |ev| {
            let _ = tx.send(ev);
        },
    );
    (room, rx)
}

/// Everything the room delivers up to and including the next `Synced`.
fn until_synced(events: &mpsc::Receiver<RoomEvent>) -> Vec<RoomEvent> {
    let mut seen = Vec::new();
    loop {
        let ev = events.recv_timeout(PATIENCE).expect("synced");
        let done = matches!(ev, RoomEvent::Synced { .. });
        seen.push(ev);
        if done {
            return seen;
        }
    }
}

fn seqs(events: &[RoomEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|ev| match ev {
            RoomEvent::Updates(batch) => Some(batch),
            _ => None,
        })
        .flatten()
        .map(|(seq, _)| *seq)
        .collect()
}

#[test]
fn a_replay_cut_short_is_sent_again() {
    let server = Server::new();
    let (_room, events) = join(&server, 0);

    let mut first = server.accept();
    assert_eq!(first.hello(), 0);
    first.welcome(3, false);
    first.update(1, b"one");
    first.update(2, b"two");
    drop(first);

    let mut second = server.accept();
    let since = second.hello();
    second.welcome(3, false);
    for (seq, bytes) in [(1, b"one"), (2, b"two"), (3, b"tri")] {
        if seq > since {
            second.update(seq, bytes);
        }
    }
    second.synced(3);

    assert_eq!(seqs(&until_synced(&events)), [1, 2, 3]);
}

#[test]
fn an_answer_meant_for_the_last_connection_hides_nothing() {
    let server = Server::new();
    let (_room, events) = join(&server, 5);

    let mut client = server.accept();
    assert_eq!(client.hello(), 5);
    client.ack(8);
    client.welcome(8, false);
    for seq in [6, 7, 8] {
        client.update(seq, b"edit");
    }
    client.synced(8);

    let seen = until_synced(&events);
    assert_eq!(seqs(&seen), [6, 7, 8]);
    assert!(
        !seen.iter().any(|ev| matches!(ev, RoomEvent::Pushed { .. })),
        "{seen:?}"
    );
}

#[test]
fn an_answer_names_the_push_it_is_for() {
    let server = Server::new();
    let (room, events) = join(&server, 0);
    let mut client = server.accept();
    client.hello();
    let dropped = room.push(b"for the last connection".to_vec());
    // The room reads commands between messages, so by its reply it saw that one.
    client.welcome(0, false);
    client.synced(0);
    until_synced(&events);

    let sent = room.push(b"edit".to_vec());
    assert_ne!(sent, dropped);
    while !matches!(client.0.read().unwrap(), Message::Binary(_)) {}
    client.ack(1);
    client.ack(2);
    let pushed: Vec<_> = std::iter::from_fn(|| events.recv_timeout(PATIENCE).ok())
        .filter(|ev| matches!(ev, RoomEvent::Pushed { .. }))
        .take(2)
        .collect();
    let answer = |seq, push| RoomEvent::Pushed { seq, push };
    assert_eq!(pushed, [answer(1, Some(sent)), answer(2, None)]);
}

#[test]
fn a_recreated_room_is_replayed_from_its_start() {
    let server = Server::new();
    let (_room, events) = join(&server, 90);

    let mut client = server.accept();
    assert_eq!(client.hello(), 90);
    client.welcome(2, true);
    client.synced(2);
    assert_eq!(client.hello(), 0);
    client.welcome(2, false);
    client.update(1, b"one");
    client.update(2, b"two");
    client.synced(2);

    let seen = until_synced(&events);
    assert_eq!(seqs(&seen), [1, 2]);
    assert!(seen.contains(&RoomEvent::Reset));
}

/// A snapshot of a new project, then one update per chapter.
fn project_log() -> Vec<Vec<u8>> {
    let project = Project::new_in_memory("Novel").unwrap();
    let mut log = vec![project.export_snapshot().unwrap()];
    for title in ["One", "Two"] {
        let before = project.doc.oplog_vv();
        project
            .create_node(project.root(Space::Manuscript), NodeKind::Chapter, title)
            .unwrap();
        log.push(project.doc.export(ExportMode::updates(&before)).unwrap());
    }
    log
}

fn fetch(updates: Vec<(u64, Vec<u8>)>, dir: &std::path::Path) -> anyhow::Result<()> {
    let server = Server::new();
    let url = server.url.clone();
    let room = std::thread::spawn(move || {
        let mut client = server.accept();
        client.hello();
        client.welcome(3, false);
        for (seq, bytes) in updates {
            client.update(seq, &bytes);
        }
        client.synced(3);
        while client.0.read().is_ok() {}
    });
    let result = fetch_project(&url, "token", "project", "Novel", dir);
    room.join().unwrap();
    result
}

#[test]
fn a_download_with_a_hole_in_it_fails_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Novel");
    let log = project_log();

    assert!(fetch(vec![(1, log[0].clone()), (3, log[2].clone())], &dir).is_err());
    assert!(!dir.exists());

    assert!(fetch(
        vec![(1, log[0].clone()), (2, b"garbled".to_vec()), (3, log[2].clone())],
        &dir
    )
    .is_err());
    assert!(!dir.exists());

    fetch((1..).zip(log).collect(), &dir).unwrap();
    let copy = Project::open(&dir).unwrap();
    assert_eq!(copy.children(copy.root(Space::Manuscript)).len(), 2);
}

#[test]
fn hearing_the_whole_room_again_adds_only_what_was_lost() {
    let log = project_log();
    let titles = |p: &Project| -> Vec<String> {
        let chapters = p.children(p.root(Space::Manuscript));
        chapters.iter().map(|id| p.node(*id).unwrap().title()).collect()
    };
    for trimmed in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(wordy_doc::storage::snapshot_path(tmp.path()), &log[0]).unwrap();
        let mut copy = Project::open(tmp.path()).unwrap();
        let ours = copy
            .create_node(copy.root(Space::Manuscript), NodeKind::Chapter, "Ours")
            .unwrap();
        copy.node(ours).unwrap().body().unwrap().insert(0, "Our words").unwrap();
        copy.import_many(&log[1..2]).unwrap();
        copy.save().unwrap();
        if trimmed {
            copy.compact_history().unwrap();
            copy = Project::open(tmp.path()).unwrap();
            assert!(copy.doc.is_shallow());
            assert_eq!(copy.import_many(&log[..2]).unwrap(), [0; 0]);
            assert_eq!(titles(&copy).len(), 2);
        } else {
            assert_eq!(copy.import_many(&log).unwrap(), [0; 0]);
            assert_eq!(copy.import_many(&log).unwrap(), [0; 0]);
            assert_eq!(titles(&copy).len(), 3);
        }
        assert_eq!(copy.node(ours).unwrap().plain_text(), "Our words");
    }
}

/// Uploads a file and returns whether this copy then counts it as arrived.
fn upload_counts_as_arrived(answer: impl FnOnce(&mut Client)) -> bool {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), UPLOAD).unwrap();
    let server = Server::new();
    let (room, events) = join_with(&server, 0, dir.path().to_path_buf());
    let mut client = server.accept();
    client.hello();
    client.welcome(0, false);
    client.synced(0);
    server.take_upload();
    client.expect("asset");
    client.expect("ping");
    answer(&mut client);
    // Whatever was said before this has been dealt with once it is heard.
    client.say(serde_json::json!({ "t": "presence", "devices": [] }));
    while !matches!(events.recv_timeout(PATIENCE).unwrap(), RoomEvent::Presence(_)) {}
    drop(room);
    let record = std::fs::read(dir.path().join(".synced.json")).unwrap();
    let record: serde_json::Value = serde_json::from_slice(&record).unwrap();
    record["notes.txt"]["agreed"] != ""
}

#[test]
fn an_upload_arrived_once_the_room_answers_what_came_after_it() {
    let pong = || serde_json::json!({ "t": "pong" });
    assert!(upload_counts_as_arrived(|client| client.say(pong())));
    assert!(!upload_counts_as_arrived(|_| {}));
    assert!(!upload_counts_as_arrived(|client| {
        client.say(serde_json::json!({ "t": "role", "role": "reader" }));
        client.say(pong());
    }));
}
