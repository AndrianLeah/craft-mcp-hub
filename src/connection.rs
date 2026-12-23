//! A connection that one thread reads while others write.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::ops::Deref;
use std::sync::Arc;

/// A connection, for each of those who read it, write to it or end it: they have the same one, not a
/// copy each. On Windows a program we start is given every copy of a socket there is at that moment
/// (one can be made private only once it is there), and keeps the connection open for as long as it
/// runs, also when we have ended.
#[derive(Clone)]
pub struct Connection(Arc<TcpStream>);

impl From<TcpStream> for Connection {
    fn from(stream: TcpStream) -> Connection {
        Connection(Arc::new(stream))
    }
}

impl Deref for Connection {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.0
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(buf)
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

/// What a program we start has of ours it keeps for as long as it runs: a connection we have ended
/// goes on then, and whoever is at its other end waits.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::proc::Owned;
    use std::ffi::c_void;
    use std::net::TcpListener;
    use std::os::windows::io::AsRawSocket;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn neither_end_of_a_connection_is_given_to_a_program() {
        extern "system" {
            fn GetHandleInformation(handle: *mut c_void, flags: *mut u32) -> i32;
        }
        const HANDLE_FLAG_INHERIT: u32 = 1;
        let given = |stream: &TcpStream| {
            let mut flags = 0;
            // SAFETY: the handle of a stream that lives, and a pointer to a live local.
            assert_ne!(unsafe { GetHandleInformation(stream.as_raw_socket() as *mut c_void, &mut flags) }, 0);
            flags & HANDLE_FLAG_INHERIT != 0
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (taken, _) = listener.accept().unwrap();
        assert_eq!((given(&ours), given(&taken)), (false, false));
    }

    /// Not even one that is started just as other threads take the connection to read or write it.
    #[test]
    fn a_connection_ends_with_us_whatever_was_started_meanwhile() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ours = Connection::from(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
        let (mut other_end, _) = listener.accept().unwrap();
        let done = AtomicBool::new(false);
        let mut programs: Vec<Owned> = thread::scope(|threads| {
            for _ in 0..8 {
                threads.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        drop(ours.clone());
                    }
                });
            }
            let start = |_| Owned::spawn(Command::new("ping").args(["-n", "61", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()));
            let programs = (0..10).map(start).collect::<io::Result<_>>();
            done.store(true, Ordering::Relaxed);
            programs.expect("ping starts")
        });
        drop(ours);
        other_end.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let end = other_end.read(&mut [0]);
        for program in &mut programs {
            program.end_tree();
            let _ = program.child.wait();
        }
        assert!(matches!(end, Ok(0)), "it goes on though we have ended it: {end:?}");
    }
}
