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
use crate::control::{self, Conn};
use crate::hub::Hub;
use crate::logger::Logger;
use crate::rpc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

struct Shim {
    app: String,
    port: u16,
    log: Logger,
    /// The way to the server; `None` while reconnecting.
    server: Mutex<Option<TcpStream>>,
    /// Requests the client is waiting on, by their id as text.
    pending: Mutex<HashMap<String, Value>>,
    /// The client's `initialize`, to repeat after a reconnect.
    init_line: Mutex<Option<String>>,
    /// Its id, as text.
    init_id: Mutex<Option<String>>,
    /// The client has had the answer to its `initialize`.
    initialized: AtomicBool,
    /// The private workspace the session is in, as the server last said; `None` on the shared
    /// engine.
    workspace: Mutex<Option<String>>,
    out: Mutex<std::io::Stdout>,
}

/// The two fields of a message the bridge needs. Reading only these skips over the rest of the
/// message instead of building it in memory, which matters for answers that carry whole images.
#[derive(Default, Deserialize)]
struct Head {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<String>,
}

impl Head {
    fn of(line: &str) -> Head {
        serde_json::from_str(line).unwrap_or_default()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Runs the bridge until the client closes its side. Returns the process exit code.
pub fn run(app_id: &str) -> i32 {
    let Some(app) = Hub::load().app(app_id) else {
        eprintln!("crafthub: `{app_id}` is not an app the hub knows. Run `crafthub list`, or add it with `crafthub add {app_id} --cli <path>`.");
        return 1;
    };
    let log = Logger::new(&format!("{app_id}-client"));
    // A server that nothing used may be exiting just as this session arrives: then it is started
    // again (`ensure_server` waits a moment for a port such a server still holds). What can't
    // change by trying again (another program on the port, a server that doesn't start) is said
    // then.
    let mut tries = 0;
    let conn = loop {
        tries += 1;
        let conn = control::ensure_server(&app.id, app.port, Duration::from_secs(20))
            .map(|_| Conn::open(app.port, Duration::from_secs(2)).ok_or_else(|| format!("the server on port {} does not answer", app.port)));
        match conn {
            Ok(Err(_)) if tries < 3 => thread::sleep(Duration::from_millis(500)),
            Ok(conn) => break conn,
            Err(why) => break Err(why),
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

    let shim = Arc::new(Shim {
        app: app.id.clone(),
        port: app.port,
        log,
        server: Mutex::new(conn.writer()),
        pending: Mutex::new(HashMap::new()),
        init_line: Mutex::new(None),
        init_id: Mutex::new(None),
        initialized: AtomicBool::new(false),
        workspace: Mutex::new(None),
        out: Mutex::new(std::io::stdout()),
    });
    let from_server = shim.clone();
    thread::spawn(move || from_server.relay_from_server(conn));

    let mut stdin = BufReader::new(std::io::stdin());
    while let Some(line) = rpc::read_line(&mut stdin) {
        if line.trim().is_empty() {
            continue;
        }
        shim.forward(&line);
    }
    0
}

impl Shim {
    fn to_client(&self, line: &str) -> bool {
        let mut out = lock(&self.out);
        writeln!(out, "{line}").and_then(|_| out.flush()).is_ok()
    }

    fn answer_error(&self, id: &Value, why: &str) {
        lock(&self.pending).remove(&id.to_string());
        self.to_client(&rpc::error(id, -32000, why).to_string());
    }

    /// One line from the client, on to the server.
    fn forward(&self, line: &str) {
        let head = Head::of(line);
        let method = head.method.as_deref();
        let request_id = if method.is_some() { head.id.clone() } else { None };
        // A request the client gives up on won't be answered: not one to answer on a reconnect.
        // (A notification, so it has no id of its own.)
        if method == Some("notifications/cancelled") {
            if let Some(cancelled) = serde_json::from_str::<Value>(line).ok().and_then(|said| said.pointer("/params/requestId").cloned()) {
                lock(&self.pending).remove(&cancelled.to_string());
            }
        }
        if let Some(id) = &request_id {
            if method == Some("initialize") {
                *lock(&self.init_line) = Some(line.to_string());
                *lock(&self.init_id) = Some(id.to_string());
            }
            lock(&self.pending).insert(id.to_string(), id.clone());
        }
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        let sent = lock(&self.server).as_mut().is_some_and(|server| server.write_all(&data).is_ok());
        if !sent {
            // The `initialize` is sent again on the reconnect, and its answer comes from there.
            if let Some(id) = request_id.filter(|_| method != Some("initialize")) {
                self.answer_error(&id, &format!("the {} server is restarting: try again in a few seconds", self.app));
            }
        }
    }

    /// Everything the server says, on to the client; reconnects when the server goes away.
    fn relay_from_server(&self, mut conn: Conn) {
        loop {
            while let Some(line) = conn.read_line() {
                let head = Head::of(&line);
                // The server saying which workspace the session is in now: for the bridge only.
                if head.id.is_none() && head.method.as_deref() == Some("hub/workspace") {
                    self.keep_workspace(&line);
                    continue;
                }
                if let Head { id: Some(id), method: None } = head {
                    let id = id.to_string();
                    if lock(&self.init_id).as_deref() == Some(id.as_str()) {
                        self.initialized.store(true, Ordering::SeqCst);
                    }
                    lock(&self.pending).remove(&id);
                }
                if !self.to_client(&line) {
                    std::process::exit(0);
                }
            }

            *lock(&self.server) = None;
            // The client's `initialize`, if it hasn't been answered yet, waits for the new server's
            // answer instead (the server it reached was exiting as it arrived).
            let waiting_init = (!self.initialized.load(Ordering::SeqCst)).then(|| lock(&self.init_id).clone()).flatten();
            let lost: Vec<Value> = lock(&self.pending).values().filter(|id| Some(id.to_string()) != waiting_init).cloned().collect();
            for id in lost {
                self.answer_error(&id, &format!("the {} server restarted during the request", self.app));
            }
            self.log.write("The server closed the connection: reconnecting");
            match self.reconnect() {
                Some(new_conn) => {
                    *lock(&self.server) = new_conn.writer();
                    conn = new_conn;
                    self.log.write("Reconnected to the server");
                }
                None => {
                    self.log.write("The server is gone: closing");
                    std::process::exit(0);
                }
            }
        }
    }

    /// Keeps the workspace a `hub/workspace` notification names.
    fn keep_workspace(&self, line: &str) {
        let said = serde_json::from_str::<Value>(line).ok();
        let name = said.as_ref().and_then(|said| said.get("params")).and_then(|params| params.get("name")).and_then(Value::as_str);
        *lock(&self.workspace) = name.filter(|name| *name != "shared").map(str::to_owned);
    }

    /// Puts the session back in its private workspace on a server that has just restarted. The
    /// workspace's engine starts again, empty, and the session's next tool call is told so.
    fn rejoin(&self, conn: &mut Conn) {
        let Some(name) = lock(&self.workspace).clone() else { return };
        // As long as a private engine may take to start.
        let answer = conn.call("hub-rejoin", "hub/workspace", Some(json!({ "name": name })), Duration::from_secs(60));
        match answer.as_ref().and_then(|answer| answer.get("result")).and_then(|result| result.get("workspace")).and_then(Value::as_str) {
            Some(now) => {
                self.log.write(&format!("Back in workspace {now} (was in {name})"));
                *lock(&self.workspace) = Some(now.to_string()).filter(|now| now != "shared");
            }
            None => {
                self.log.write(&format!("Could not put the session back in workspace {name}: it is on the shared engine"));
                *lock(&self.workspace) = None;
            }
        }
    }

    /// Waits for the server to come back. When it doesn't (it crashed, or exited as nothing used
    /// it while this session was arriving), it is started again, but only while the app is on: an
    /// app turned off is taken out of the AI clients first, and an open session must not turn it
    /// on again.
    fn reconnect(&self) -> Option<Conn> {
        let began = Instant::now();
        let deadline = began + Duration::from_secs(20);
        let mut started = false;
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(500));
            // The server may have come back on another port: the user can move it at any time.
            let port = Config::load().port_of(&self.app).unwrap_or(self.port);
            if !control::port_in_use(port) {
                if !started && began.elapsed() > Duration::from_secs(2) && clients::registered_anywhere(&self.app) {
                    started = true;
                    self.log.write("The server has not come back, and the app is on: starting it");
                    if let Err(why) = control::ensure_server(&self.app, port, Duration::from_secs(15)) {
                        self.log.write(&format!("Could not start the server: {why}"));
                    }
                }
                continue;
            }
            let Some(mut conn) = Conn::open(port, Duration::from_millis(500)) else { continue };
            // A client still waiting for the answer to its `initialize` gets the new server's.
            if !self.initialized.load(Ordering::SeqCst) {
                if let Some(line) = lock(&self.init_line).clone() {
                    if !conn.send_line(&line) {
                        continue;
                    }
                }
                return Some(conn);
            }
            let init = lock(&self.init_line).clone().and_then(|line| serde_json::from_str::<Value>(&line).ok());
            if let Some(init) = init {
                let answer = conn.call("hub-reinit", "initialize", init.get("params").cloned(), Duration::from_secs(30));
                if !answer.is_some_and(|a| a.get("result").is_some()) {
                    continue;
                }
                conn.send_line(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string());
            }
            self.rejoin(&mut conn);
            return Some(conn);
        }
        None
    }
}
