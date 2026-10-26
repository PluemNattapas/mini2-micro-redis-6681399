pub mod frame;
pub mod connection;
pub mod command;
pub mod store;

use tokio::net::{TcpListener, TcpStream};
use connection::{ConnError, Connection};
use frame::Frame;
use command::{Command, Side};
use std::sync::Arc;
use store::{Store, Value};
use std::collections::VecDeque;


pub async fn run(listener: TcpListener) {
    let store = Arc::new(Store::new());
    loop {
        match listener.accept().await {
            Ok((socket, addr)) => {
                let store = Arc::clone(&store);
                tokio::spawn(async move {
                    if let Err(e) = handle_client(socket, store).await {
                        eprintln!("client {addr}: {e:?}");
                    }
                });
            }
            Err(e) => eprintln!("accept failed: {e}"),
        }
    }
}

struct Session {
    db: usize,
    started: bool,
}

async fn handle_client(socket: TcpStream, store: Arc<Store>) -> Result<(), ConnError> {
    let mut conn = Connection::new(socket);
    let mut session = Session { db: 0, started: false };
    loop {
        let frame = match conn.read_frame().await {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(()),
            Err(ConnError::Protocol(msg)) => {
                let reply = Frame::Error(format!("ERR Protocol error: {msg}"));
                let _ = conn.write_frame(&reply).await;
                return Err(ConnError::Protocol(msg));
            }
            Err(e) => return Err(e),
        };

        let reply = handle_frame(frame, &store, &mut session);
        conn.write_frame(&reply).await.map_err(ConnError::Io)?;
    }
}


fn handle_frame(frame: Frame, store: &Store, session: &mut Session) -> Frame {
    let cmd = match Command::from_frame(frame) {
        Ok(cmd) => cmd,
        Err(msg) => return Frame::Error(msg),
    };

    match cmd {
        Command::Ping(None) => Frame::Simple("PONG".into()),
        Command::Ping(Some(msg)) => Frame::Bulk(msg),
        Command::Select(index) => {
            if session.started {
                Frame::Error("ERR SELECT is only allowed at the start of a session".into())
            } else {
                session.db = index;
                Frame::Simple("OK".into())
            }
        }
        data_cmd => {
            session.started = true;
            execute(data_cmd, store, session.db)
        }
    }
}

fn execute(cmd: Command, store: &Store, db_index: usize) -> Frame {
    let mut db = store.lock(db_index);

    match cmd {
        Command::Get { key } => match db.data.get(&key) {
            None => Frame::NullBulk,
            Some(Value::Str(s)) => Frame::Bulk(s.clone()),
            Some(Value::List(_)) => wrong_type(),
        },

        Command::Set { key, value } => {
            db.data.insert(key, Value::Str(value));
            Frame::Simple("OK".into())
        },

        Command::Exists { keys } => {
            let count = keys.iter().filter(|k| db.data.contains_key(k.as_str())).count();
            Frame::Integer(count as i64)
        },

        Command::Push { side, key, values } => {
            let entry = db.data.entry(key).or_insert_with(|| Value::List(VecDeque::new()));
            let list = match entry {
                Value::List(list) => list,
                Value::Str(_) => return wrong_type(),
            };
            for v in values {
                match side {
                    Side::Left => list.push_front(v),
                    Side::Right => list.push_back(v),
                }
            }
            Frame::Integer(list.len() as i64)
        }

        _ => Frame::Error("ERR not implemented yet".into()),
    }
}

fn wrong_type() -> Frame {
    Frame::Error("WRONGTYPE Operation against a key holding the wrong kind of value".into())
}


// fn handle_frame(frame: Frame, _store: &Store, _session: &mut Session) -> Frame {
//     match Command::from_frame(frame) {
//         Err(msg) => Frame::Error(msg),
//         Ok(Command::Ping(None)) => Frame::Simple("PONG".into()),
//         Ok(Command::Ping(Some(msg))) => Frame::Bulk(msg),
//         Ok(_) => Frame::Error("ERR not implemented yet".into()),
//     }
// }


// fn handle_frame(frame: Frame) -> Frame {
//     let Frame::Array(items) = frame else {
//         return Frame::Error("ERR Protocol error: expected an array".into());
//     };
//     let Some(Frame::Bulk(name)) = items.first() else {
//         return Frame::Error("ERR Protocol error: expected a command name".into());
//     };

//     if name.eq_ignore_ascii_case("PING") {
//         match items.len() {
//             1 => Frame::Simple("PONG".into()),
//             2 => items[1].clone(),
//             _ => Frame::Error("ERR wrong number of arguments for 'ping' command".into()),
//         }
//     } else {
//         Frame::Error(format!("ERR unknown command '{name}'"))
//     }
// }


#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> String {
        x.to_string()
    }

    fn push(store: &Store, side: Side, key: &str, values: &[&str]) -> Frame {
        let values = values.iter().map(|v| s(v)).collect();
        execute(Command::Push { side, key: s(key), values }, store, 0)
    }

    /// Peek at a list's contents directly in the store.
    fn list(store: &Store, key: &str) -> Vec<String> {
        match store.lock(0).data.get(key) {
            Some(Value::List(l)) => l.iter().cloned().collect(),
            other => panic!("expected a list, got {other:?}"),
        }
    }

    #[test]
    fn lpush_reverses_order() {
        let store = Store::new();
        assert_eq!(push(&store, Side::Left, "q", &["a", "b", "c"]), Frame::Integer(3));
        assert_eq!(list(&store, "q"), ["c", "b", "a"]);
    }

    #[test]
    fn rpush_keeps_order() {
        let store = Store::new();
        push(&store, Side::Right, "q", &["a", "b", "c"]);
        assert_eq!(list(&store, "q"), ["a", "b", "c"]);
    }

    #[test]
    fn mixed_pushes() {
        let store = Store::new();
        push(&store, Side::Right, "q", &["x"]);
        push(&store, Side::Left, "q", &["y"]);
        assert_eq!(push(&store, Side::Right, "q", &["z"]), Frame::Integer(3));
        assert_eq!(list(&store, "q"), ["y", "x", "z"]);
    }

    #[test]
    fn push_onto_string_changes_nothing() {
        let store = Store::new();
        execute(Command::Set { key: s("k"), value: s("v") }, &store, 0);
        assert_eq!(push(&store, Side::Right, "k", &["a"]), wrong_type());
        assert_eq!(store.lock(0).data.get("k"), Some(&Value::Str(s("v"))));
    }
}