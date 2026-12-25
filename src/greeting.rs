//! How a connection to a hub server begins: each side shows the other that it has the hub's token,
//! and neither sends it.
//!
//! 1. Who connects sends a number made up for this connection.
//! 2. The server answers with one of its own, and its proof.
//! 3. Who connected checks it, and only then sends a proof back. What it asks for follows at once.
//!
//! A proof is a hash (HMAC-SHA256) of the two numbers, the port and who gives it, made with the
//! token: it can be checked only with the token, and is worth nothing on another connection, on
//! another port or from the other side.

use crate::protocol::{self, Challenge, Hello};
use crate::rpc;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, Write};

/// Who gives a proof.
#[derive(Clone, Copy)]
enum Side {
    Client,
    Server,
}

/// The proof that a side has the token, on a connection to `port` with these two numbers.
fn proof(token: &str, side: Side, port: u16, client: &str, server: &str) -> String {
    let side = match side {
        Side::Client => "client",
        Side::Server => "server",
    };
    hex(&hmac(token.as_bytes(), format!("crafthub {side} {port} {client} {server}").as_bytes()))
}

/// HMAC-SHA256 (RFC 2104).
fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new().chain_update(block.map(|byte| byte ^ 0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(block.map(|byte| byte ^ 0x5c)).chain_update(inner).finalize().into()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether two texts are the same. Every byte is compared whatever the outcome, so how long the
/// comparison takes says nothing about how much of a guess was right.
pub(crate) fn same(one: &str, other: &str) -> bool {
    one.len() == other.len() && one.bytes().zip(other.bytes()).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// A number for one connection: 32 random bytes, in hex. `None` when the system gives none.
fn number() -> Option<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(hex(&bytes))
}

/// Whether a number the other side made up is one: of that length and nothing else, so what a proof
/// is made from can be read in one way only.
fn is_number(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The greeting on the side that connects.
pub struct Greeting {
    port: u16,
    number: String,
}

impl Greeting {
    /// For a connection to this port.
    pub fn to(port: u16) -> Option<Greeting> {
        Some(Greeting { port, number: number()? })
    }

    /// The first line to send.
    pub fn hello(&self) -> Value {
        protocol::hello(&self.number)
    }

    /// The second, once the server's answer has shown that it has the token. `None`: it hasn't, so
    /// there is nothing to say to it.
    pub fn answer(&self, token: &str, server: &Challenge) -> Option<Value> {
        let theirs = server.number;
        let right = is_number(theirs) && same(server.proof, &proof(token, Side::Server, self.port, &self.number, theirs));
        right.then(|| protocol::proof(&proof(token, Side::Client, self.port, &self.number, theirs)))
    }
}

/// The greeting on the server's side, once the first line has come.
struct Guest<'a> {
    port: u16,
    theirs: &'a str,
    ours: String,
}

impl Guest<'_> {
    /// Whoever sent this number to this port.
    fn at(port: u16, theirs: &str) -> Option<Guest<'_>> {
        Some(Guest { port, theirs: is_number(theirs).then_some(theirs)?, ours: number()? })
    }

    fn challenge(&self, token: &str) -> Value {
        protocol::challenge(&self.ours, &proof(token, Side::Server, self.port, self.theirs, &self.ours))
    }

    fn has(&self, token: &str, its_proof: &str) -> bool {
        same(its_proof, &proof(token, Side::Client, self.port, self.theirs, &self.ours))
    }
}

/// Greets whoever has connected to a server on this port, and returns whether to let it in: it has
/// shown that it has the token, or `earlier` takes what it presents, as programs up to 1.3.0 do.
/// What is read is the greeting alone.
pub fn let_in(reader: &mut impl BufRead, writer: &mut impl Write, port: u16, token: &str, earlier: impl Fn(&str) -> bool) -> bool {
    let mut said = || serde_json::from_str::<Value>(&rpc::read_line(reader)?).ok();
    let Some(first) = said() else { return false };
    match protocol::hello_of(&first) {
        Some(Hello::Earlier { token }) => earlier(token),
        Some(Hello::Number(theirs)) => {
            let Some(guest) = Guest::at(port, theirs) else { return false };
            let sent = writer.write_all(&rpc::framed(&guest.challenge(token).to_string())).is_ok();
            sent && said().is_some_and(|second| protocol::proof_of(&second).is_some_and(|its| guest.has(token, its)))
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::BufReader;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::thread;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// The examples of RFC 4231 with a short key, one of the usual length and one past a block.
    #[test]
    fn the_hash_is_the_one_everyone_calls_hmac_sha256() {
        let cases: [(Vec<u8>, &str, &str); 3] = [
            (b"Jefe".to_vec(), "what do ya want for nothing?", "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"),
            (vec![0x0b; 20], "Hi There", "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"),
            (vec![0xaa; 131], "Test Using Larger Than Block-Size Key - Hash Key First", "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"),
        ];
        for (key, message, hash) in cases {
            assert_eq!(hex(&hmac(&key, message.as_bytes())), hash);
        }
    }

    /// Greets a server that is on `port` and has `theirs`, as a client that has `ours` and connects
    /// to `dialled`. Returns whether the client went on, whether it was let in, and all it sent.
    fn greet(ours: &str, dialled: u16, theirs: &str, port: u16) -> (bool, bool, String) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let theirs = theirs.to_string();
        let server = thread::spawn(move || let_in(&mut BufReader::new(&server), &mut &server, port, &theirs, |_| false));
        let mut sent = String::new();
        let mut send = |mut to: &TcpStream, line: Value| {
            sent.push_str(&line.to_string());
            to.write_all(&rpc::framed(&line.to_string())).unwrap();
        };
        let greeting = Greeting::to(dialled).unwrap();
        send(&client, greeting.hello());
        let said: Value = serde_json::from_str(&rpc::read_line(&mut BufReader::new(&client)).unwrap()).unwrap();
        let answer = greeting.answer(ours, &protocol::challenge_of(&said).unwrap());
        let went_on = answer.is_some();
        if let Some(answer) = answer {
            send(&client, answer);
        }
        let _ = client.flush();
        drop(client);
        (went_on, server.join().unwrap(), sent)
    }

    #[test]
    fn who_has_the_token_is_let_in_and_never_sends_it() {
        let (went_on, let_in, sent) = greet(TOKEN, 7801, TOKEN, 7801);
        assert!(went_on && let_in);
        assert!(!sent.contains(TOKEN), "{sent}");
    }

    /// Neither with another token, nor when what has the port passes everything on to a server on
    /// another: the client leaves before its own proof.
    #[test]
    fn a_server_with_another_token_or_on_another_port_gets_no_proof() {
        for (theirs, port) in [("f".repeat(64).as_str(), 7801), (TOKEN, 7802)] {
            let (went_on, let_in, _) = greet(TOKEN, 7801, theirs, port);
            assert!(!went_on && !let_in, "a server on {port}");
        }
    }

    /// What a server hears that it lets nobody in for.
    #[test]
    fn a_server_lets_in_only_a_proof_made_for_this_connection() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        // The second line, made from the server's answer to the first.
        let second = |with: &dyn Fn(&str, &Challenge) -> Value| {
            let client = TcpStream::connect(address).unwrap();
            let (server, _) = listener.accept().unwrap();
            let server = thread::spawn(move || let_in(&mut BufReader::new(&server), &mut &server, 7801, TOKEN, |_| false));
            let greeting = Greeting::to(7801).unwrap();
            (&client).write_all(&rpc::framed(&greeting.hello().to_string())).unwrap();
            let said: Value = serde_json::from_str(&rpc::read_line(&mut BufReader::new(&client)).unwrap()).unwrap();
            let line = with(&greeting.number, &protocol::challenge_of(&said).unwrap());
            (&client).write_all(&rpc::framed(&line.to_string())).unwrap();
            server.join().unwrap()
        };
        let made = |token: &str, side: Side, port: u16, client: &str, server: &str| protocol::proof(&proof(token, side, port, client, server));
        let before = "a".repeat(64);
        assert!(second(&|ours, server| made(TOKEN, Side::Client, 7801, ours, server.number)), "the right one");
        assert!(!second(&|_, server| protocol::proof(server.proof)), "the server's own, sent back");
        assert!(!second(&|ours, server| made(&before, Side::Client, 7801, ours, server.number)), "with another token");
        assert!(!second(&|ours, server| made(TOKEN, Side::Client, 7802, ours, server.number)), "for another port");
        assert!(!second(&|_, server| made(TOKEN, Side::Client, 7801, &before, server.number)), "from another connection");
        assert!(!second(&|ours, _| made(TOKEN, Side::Client, 7801, ours, &before)), "from an earlier one");
        assert!(!second(&|_, _| json!({ "jsonrpc": "2.0", "id": 1, "method": "hub/status" })), "none");
    }

    /// Two numbers that end where they like could be cut elsewhere and give the same proof.
    #[test]
    fn a_number_that_isnt_one_is_refused_by_both_sides() {
        for number in ["", "12", &"a".repeat(63), &"a".repeat(65), &format!("{} ", "a".repeat(63)), &"é".repeat(32)] {
            assert!(Guest::at(7801, number).is_none(), "{number:?}");
            let greeting = Greeting::to(7801).unwrap();
            let theirs = proof(TOKEN, Side::Server, 7801, &greeting.number, number);
            assert!(greeting.answer(TOKEN, &Challenge { number, proof: &theirs }).is_none(), "{number:?}");
        }
        let (one, other) = (number().unwrap(), number().unwrap());
        assert!(is_number(&one) && one != other);
    }

    #[test]
    fn texts_are_the_same_only_when_every_byte_is() {
        assert!(same("abc", "abc") && same("", ""));
        assert!(!same("abc", "abd") && !same("abc", "ab") && !same("", "a"));
    }
}
