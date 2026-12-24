//! The bridge an AI client launches (`crafthub connect <app>`): stdio on one side, the app's shared
//! server on the other.
//!
//! It starts the server when none is running. If the server restarts on the same port (a new
//! version, a changed setting) it reconnects and repeats the handshake, so the client's session
//! carries on; requests that were in flight get an error answer instead of hanging. A session that
//! was in a private workspace is put back in it (the server says which one each time the session
//! moves), so it doesn't carry on on the shared engine unknowingly.

use crate::clients;
use crate::config::Config;
use crate::connection::Connection;
use crate::control::{self, Conn, Occupant};
use crate::hub::{self, Hub};
use crate::logger::Logger;
use crate::proc;
use crate::protocol::{self, HubMethod};
use crate::rpc;
use crate::sync::lock;
use serde_json::Value;
use session::{Session, Write};
use std::io::{self, BufReader, Write as _};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

mod session;

/// The way to a server. The thread that reads the client writes to it, and the one that reads the
/// server when it takes the session up on another: a line at a time.
type ToServer = Arc<Mutex<Connection>>;

/// The bridge's two sides, each with a thread that reads it: what follows from what they read is
/// the [`Session`]'s to say.
struct Bridge {
    app: String,
    port: u16,
    /// What said that the app was on, as this session began.
    was: On,
    log: Logger,
    session: Mutex<Session<ToServer>>,
    out: Mutex<io::Stdout>,
}

/// How long an open session waits for its server to come back: longer than `crafthub restart` gives
/// one to start, or it would be ended by a restart that goes well.
const GONE_FOR: Duration = Duration::from_secs(40);

/// How long the server has when the session starts it.
const TO_START: Duration = Duration::from_secs(30);

/// How much longer than a server waits for an engine the bridge waits for that server. It hears how
/// that went, then, instead of going on without, while the server does what it was asked after all.
/// The server waits for the engine to start, and up to 5 seconds more for one that didn't to end.
const TO_HEAR_SO: Duration = Duration::from_secs(10);

/// What says that an app is on. A client set up by hand is one the hub knows nothing of: then the
/// app being registered nowhere doesn't mean that it was turned off, and only what was noted says so.
struct On {
    /// It is registered in a client the hub knows.
    registered: bool,
    /// It is in the hub's settings.
    saved: bool,
    /// When it was last turned off.
    off_at: Option<SystemTime>,
}

impl On {
    fn now(app: &str) -> On {
        On { registered: clients::registered_anywhere(app), saved: Config::load().port_of(app).is_some(), off_at: hub::turned_off_at(app) }
    }

    /// Whether the app has been turned off since, or taken out of the hub.
    fn ended_by(&self, now: &On) -> bool {
        (self.registered && !now.registered) || (self.saved && !now.saved) || (now.off_at.is_some() && now.off_at != self.off_at)
    }
}

/// Runs the bridge until the client closes its side. Returns the process exit code.
pub fn run(app_id: &str) -> i32 {
    let Some(app) = Hub::load().app(app_id) else {
        eprintln!("crafthub: `{app_id}` is not an app the hub knows. Run `crafthub list`, or add it with `crafthub add {app_id} --cli <path>`.");
        return 1;
    };
    let log = Logger::new(&format!("{app_id}-client"));
    if !app.available() {
        let why = format!("{} is not installed: its command-line tool was not found", app.name);
        log.write(&format!("Connection failed: {why}"));
        eprintln!("crafthub {app_id}: {why}");
        return 1;
    }
    // Before anything is waited for: an app turned off meanwhile was on as this session began.
    let was = On::now(&app.id);
    // A server that nothing used may be exiting just as this session arrives: then it is started
    // again (`ensure_server` waits for a port such a server still holds). What can't
    // change by trying again (another program on the port, a server that doesn't start) is said
    // then.
    let mut tries = 0;
    let conn = loop {
        tries += 1;
        let conn = control::ensure_server(&app.id, app.port, TO_START)
            .map(|_| Conn::open(app.port, Duration::from_secs(2)).ok_or_else(|| format!("the server on port {} does not answer", app.port)));
        match conn {
            Ok(Err(_)) if tries < 3 => thread::sleep(Duration::from_millis(500)),
            Ok(conn) => break conn,
            Err(why) => break Err(why.to_string()),
        }
    };
    let conn = match conn {
        Ok(conn) => conn,
        Err(why) => {
            log.write(&format!("Connection failed: {why}"));
            eprintln!("crafthub {app_id}: {why}");
            return 1;
        }
    };

    let bridge = Arc::new(Bridge {
        app: app.id.clone(),
        port: app.port,
        was,
        log,
        session: Mutex::new(Session::new(&app.id, to_server(&conn))),
        out: Mutex::new(io::stdout()),
    });
    let from_server = bridge.clone();
    thread::spawn(move || {
        from_server.relay(conn);
        proc::exit(0);
    });

    let mut stdin = BufReader::new(io::stdin());
    while let Some(line) = rpc::read_line(&mut stdin) {
        if !line.trim().is_empty() {
            let writes = lock(&bridge.session).client_said(line);
            bridge.write(writes);
        }
    }
    0
}

fn to_server(conn: &Conn) -> ToServer {
    Arc::new(Mutex::new(conn.writer()))
}

impl Bridge {
    fn write(&self, writes: Vec<Write<ToServer>>) {
        for write in writes {
            match write {
                Write::Client(line) => {
                    self.to_client(&line);
                }
                Write::Server { to, line, request } => {
                    if lock(&to).write_all(&rpc::framed(&line)).is_ok() {
                        continue;
                    }
                    let answer = request.and_then(|request| lock(&self.session).not_sent(&request));
                    if let Some(answer) = answer {
                        self.to_client(&answer);
                    }
                }
            }
        }
    }

    fn to_client(&self, line: &str) -> bool {
        let mut out = lock(&self.out);
        writeln!(out, "{line}").and_then(|_| out.flush()).is_ok()
    }

    /// Everything the server says, on to the client; reconnects when the server goes away. Returns
    /// when the client has gone, or the server for good.
    fn relay(&self, mut conn: Conn) {
        loop {
            while let Some(line) = conn.read_line() {
                let line = lock(&self.session).server_said(line);
                if line.is_some_and(|line| !self.to_client(&line)) {
                    return;
                }
            }
            // On this side too: a server that is stopping waits for that, to go once all it said is read.
            drop(conn);
            let lost = lock(&self.session).lost();
            for line in lost {
                self.to_client(&line);
            }
            self.log.write("The connection to the server is lost: reconnecting");
            let Some((again, server, place)) = self.reconnect() else {
                self.log.write("The server is gone: closing");
                return;
            };
            let writes = lock(&self.session).reconnected(server, place.as_ref());
            self.write(writes);
            conn = again;
            self.log.write("Reconnected to the server");
        }
    }

    /// Takes the session up on another connection. `None` when the server doesn't take it, else
    /// where it says the session is.
    fn resume(&self, conn: &mut Conn) -> Option<Option<Value>> {
        let (resume, was) = {
            let session = lock(&self.session);
            (session.resume(), session.workspace().map(str::to_owned))
        };
        let Some(resume) = resume else { return Some(None) };
        let answer = conn.call("hub-reinit", "initialize", Some(resume.initialize), protocol::START_TIMEOUT + TO_HEAR_SO)?;
        answer.get("result")?;
        conn.send_line(&protocol::initialized().to_string());
        let mut place = None;
        for wanted in resume.places {
            let answer = conn.call("hub-rejoin", HubMethod::Workspace.as_str(), Some(wanted), protocol::ENGINE_START_DEADLINE + TO_HEAR_SO);
            place = answer.and_then(|mut answer| answer.get_mut("result").map(Value::take));
        }
        if let Some(was) = was {
            match place.as_ref().and_then(|place| place.get("workspace")).and_then(Value::as_str) {
                Some(now) => self.log.write(&format!("Back in workspace {now} (was in {was})")),
                None => self.log.write(&format!("The server went, or did not answer, as it was to put the session back in workspace {was}")),
            }
        }
        Some(place)
    }

    /// Waits for the server to come back, and for its engine to start once it has. When it doesn't
    /// (it crashed, or exited as nothing used it while this session was arriving), it is started
    /// again, but only while the app is on: an app turned off is taken out of the AI clients first,
    /// and an open session must not turn it on again. Returns the connection, a way to write to it,
    /// and where the session is on it.
    fn reconnect(&self) -> Option<(Conn, ToServer, Option<Value>)> {
        // Since when there has been no server, and since when there has been one.
        let mut gone = Instant::now();
        let mut found = None;
        let mut started = false;
        loop {
            thread::sleep(Duration::from_millis(500));
            // The server may have come back on another port: the user can move it at any time.
            let port = Config::load().port_of(&self.app).unwrap_or(self.port);
            let occupant = control::occupant_if_slow(&self.app, port);
            if matches!(occupant, Occupant::Ours(_)) {
                let found = *found.get_or_insert_with(Instant::now);
                if let Some(taken_up) = self.take_up(port) {
                    return Some(taken_up);
                }
                if found.elapsed() >= protocol::ENGINE_START_DEADLINE {
                    return None;
                }
                gone = Instant::now();
                continue;
            }
            if gone.elapsed() >= GONE_FOR {
                return None;
            }
            if occupant == Occupant::Free && !started && gone.elapsed() > Duration::from_secs(2) && !self.was.ended_by(&On::now(&self.app)) {
                started = true;
                self.log.write("The server has not come back, and the app is on: starting it");
                if let Err(why) = control::ensure_server(&self.app, port, TO_START) {
                    self.log.write(&format!("Could not start the server: {why}"));
                }
            }
        }
    }

    /// Connects to the server and takes the session up there.
    fn take_up(&self, port: u16) -> Option<(Conn, ToServer, Option<Value>)> {
        let mut conn = Conn::open(port, Duration::from_millis(500))?;
        let place = self.resume(&mut conn)?;
        let server = to_server(&conn);
        Some((conn, server, place))
    }
}
