//! One running app, which later starts and the command line talk to.

use crate::Event;
use sozle_core::store::create_private;
use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Show,
    Toggle,
    Start,
    Stop,
    Cancel,
    Quit,
}

pub const COMMANDS: [(&str, Command); 6] =
    [("show", Command::Show), ("toggle", Command::Toggle), ("start", Command::Start), ("stop", Command::Stop), ("cancel", Command::Cancel), ("quit", Command::Quit)];

/// Held for as long as this is the running app.
pub struct Instance(#[allow(dead_code)] File);

/// None: the app runs already.
pub fn claim(dir: &Path) -> Result<Option<Instance>, String> {
    let file = File::create(dir.join("lock")).map_err(|e| e.to_string())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Instance(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.to_string()),
    }
}

/// Only this computer can connect, and only programs that can read the user's files know the key: a web page that tries
/// local ports does not.
pub fn listen(dir: &Path, send: impl Fn(Event) + Send + 'static) -> std::io::Result<()> {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let key = key();
    write!(create_private(&dir.join("port"))?, "{} {key}", server.local_addr()?.port())?;
    std::thread::spawn(move || {
        for mut c in server.incoming().flatten() {
            let _ = c.set_read_timeout(Some(Duration::from_secs(1)));
            let mut said = String::new();
            let _ = (&c).take(100).read_to_string(&mut said);
            let command = said.strip_prefix(&key).and_then(|name| COMMANDS.iter().find(|(n, _)| *n == name.trim()));
            if let Some((_, command)) = command {
                send(Event::Command(*command));
                let _ = c.write_all(b"ok");
            }
        }
    });
    Ok(())
}

/// std's hasher is seeded by the system's random numbers.
fn key() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..2).map(|i| format!("{:016x}", RandomState::new().hash_one(i))).collect()
}

/// False: the app does not run.
pub fn tell(dir: &Path, command: &str) -> bool {
    let ask = || -> Option<()> {
        let text = std::fs::read_to_string(dir.join("port")).ok()?;
        let (port, key) = text.split_once(' ')?;
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse().ok()?)).ok()?;
        c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        c.write_all(format!("{key} {command}").as_bytes()).ok()?;
        c.shutdown(std::net::Shutdown::Write).ok()?;
        let mut answer = String::new();
        c.read_to_string(&mut answer).ok()?;
        (answer == "ok").then_some(())
    };
    ask().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obeys_only_who_has_the_key() {
        let dir = std::env::temp_dir().join(format!("sozle-instance-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!tell(&dir, "toggle"));
        let first = claim(&dir).unwrap();
        assert!(first.is_some() && claim(&dir).unwrap().is_none());
        let (send, got) = std::sync::mpsc::channel();
        listen(&dir, move |e| drop(send.send(e))).unwrap();
        assert!(tell(&dir, "toggle") && !tell(&dir, "format c:"));
        let port = std::fs::read_to_string(dir.join("port")).unwrap().split(' ').next().unwrap().to_string();
        std::fs::write(dir.join("port"), format!("{port} 0000")).unwrap();
        assert!(!tell(&dir, "quit"));
        let events: Vec<Event> = got.try_iter().collect();
        assert!(matches!(events[..], [Event::Command(Command::Toggle)]));
        drop(first);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
