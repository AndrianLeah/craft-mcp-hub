//! A session as the server knows it: its connection, what its AI client can do, and where it works.

use super::*;

/// How many lines may wait for a session that doesn't read them before it is disconnected.
const SESSION_QUEUE: usize = 1024;

/// How long a write to a session may wait for it to take what it is sent.
const SESSION_WRITE_LIMIT: Duration = Duration::from_secs(30);

/// A line on its way to a session.
pub(super) struct Line {
    pub(super) text: Vec<u8>,
    /// A server that has stopped would never write it.
    _keeps_the_server: InUse,
}

pub(super) struct Client {
    pub(super) id: u64,
    /// Lines for this session, written by its own thread so a slow session can't stall the others.
    out: SyncSender<Line>,
    /// The server's (see `Server::uses`).
    uses: Arc<AtomicUsize>,
    /// Ends its connection, for one that stops reading.
    hang_up: Box<dyn Fn() + Send + Sync>,
    /// It stopped reading what it is sent, and was disconnected for it.
    pub(super) stalled: Arc<AtomicBool>,
    pub(super) name: Mutex<String>,
    pub(super) initialized: AtomicBool,
    /// What the session's AI client said it can do, in its `initialize`.
    pub(super) capabilities: Mutex<Map<String, Value>>,
    /// Cleared, under the lock of each workspace's `asked`, when the session goes away.
    pub(super) connected: AtomicBool,
    /// The name of the workspace whose engine the session uses: [`SHARED`] until it opens a
    /// private one. Changed only with `Server::private` held.
    pub(super) workspace: Mutex<String>,
    /// What the session's next tool call is told instead of being run: after the server
    /// restarted, that its workspace came back empty.
    pub(super) owed: Mutex<Option<String>>,
    /// When it last asked the engine to do something (a tool call, reading a resource, a
    /// prompt); never yet, or let go with app_release, is `None`. Connecting and listing don't
    /// count: an AI client may connect to every app it knows and never use most of them.
    pub(super) last_work: Mutex<Option<Instant>>,
    /// It has been told that another session is working in its workspace: only once.
    pub(super) told_busy: AtomicBool,
}

impl Client {
    /// The session of a connection, with a thread that writes to it. `None` when the system gives
    /// no more handles on it.
    pub(super) fn on(id: u64, stream: &TcpStream, uses: &Arc<AtomicUsize>) -> Option<Client> {
        let (writing, conn) = (stream.try_clone().ok()?, stream.try_clone().ok()?);
        let _ = writing.set_write_timeout(Some(SESSION_WRITE_LIMIT));
        let (out, lines) = mpsc::sync_channel(SESSION_QUEUE);
        let stalled = Arc::new(AtomicBool::new(false));
        let writer_stalled = stalled.clone();
        thread::spawn(move || write_lines(lines, writing, &writer_stalled));
        let hang_up = move || {
            let _ = conn.shutdown(Shutdown::Both);
        };
        Some(Client { stalled, ..Client::new(id, out, uses, Box::new(hang_up)) })
    }

    pub(super) fn new(id: u64, out: SyncSender<Line>, uses: &Arc<AtomicUsize>, hang_up: Box<dyn Fn() + Send + Sync>) -> Client {
        Client {
            id,
            out,
            uses: uses.clone(),
            hang_up,
            stalled: Arc::new(AtomicBool::new(false)),
            name: Mutex::new(String::new()),
            initialized: AtomicBool::new(false),
            capabilities: Mutex::new(Map::new()),
            connected: AtomicBool::new(true),
            workspace: Mutex::new(SHARED.to_string()),
            owed: Mutex::new(None),
            last_work: Mutex::new(None),
            told_busy: AtomicBool::new(false),
        }
    }

    /// Whether its AI client can put a question to the person (MCP elicitation).
    pub(super) fn can_ask_person(&self) -> bool {
        lock(&self.capabilities).contains_key("elicitation")
    }

    pub(super) fn send(&self, line: &str) {
        let mut text = Vec::with_capacity(line.len() + 1);
        text.extend_from_slice(line.as_bytes());
        text.push(b'\n');
        // A session that has stopped reading would hold everything sent its way in memory: it is
        // disconnected instead (its bridge reconnects if its client is still there).
        if let Err(TrySendError::Full(_)) = self.out.try_send(Line { text, _keeps_the_server: InUse::of(&self.uses) }) {
            if !self.stalled.swap(true, Ordering::SeqCst) {
                (self.hang_up)();
            }
        }
    }

    pub(super) fn send_value(&self, value: &Value) {
        self.send(&value.to_string());
    }
}

/// Writes a session's lines until there are no more. One that can't be written ends the connection
/// with the writing: left open, its requests would go on being taken, and never answered. The
/// session's bridge connects again.
fn write_lines(lines: Receiver<Line>, mut conn: TcpStream, stalled: &AtomicBool) {
    for line in lines {
        let Err(e) = conn.write_all(&line.text) else { continue };
        if gave_up_waiting(&e) {
            stalled.store(true, Ordering::SeqCst);
        }
        let _ = conn.shutdown(Shutdown::Both);
        return;
    }
}

/// Whether a read or a write ended because its time was up, with the connection as it was.
pub(super) fn gave_up_waiting(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client that stalls longer than a write may wait, with answers bigger than the connection
    /// holds on their way.
    #[test]
    fn a_session_that_does_not_take_its_answers_in_time_is_disconnected() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stalled = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut ours, _) = listener.accept().unwrap();
        let writing = ours.try_clone().unwrap();
        writing.set_write_timeout(Some(Duration::from_millis(200))).unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let (out, lines) = mpsc::channel();
        let uses = Arc::new(AtomicUsize::new(0));
        for _ in 0..8 {
            out.send(Line { text: vec![b'x'; 4 << 20], _keeps_the_server: InUse::of(&uses) }).unwrap();
        }
        let stopped_reading = AtomicBool::new(false);
        write_lines(lines, writing, &stopped_reading);
        assert!(stopped_reading.load(Ordering::SeqCst), "the log says why");

        // What reads the connection finds it ended, and whoever stalled does too once it reads again.
        let began = Instant::now();
        let ended = |read: std::io::Result<usize>| match read {
            Ok(read) => read == 0,
            Err(e) => !gave_up_waiting(&e),
        };
        while !ended(ours.read(&mut [0; 16])) {
            assert!(began.elapsed() < Duration::from_secs(20), "the connection is still open");
        }
        stalled.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut rest = vec![0; 1 << 20];
        while !ended((&stalled).read(&mut rest)) {}
        // Nothing is left on its way that would keep an unused server.
        assert_eq!(uses.load(Ordering::SeqCst), 0);
    }
}
