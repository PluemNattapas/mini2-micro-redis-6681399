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
use tokio::sync::oneshot;
use std::time::Duration;
use store::WaiterId;

use crate::store::WrongType;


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

enum Outcome {
    Reply(Frame),
    Block {
        id: WaiterId,
        rx: oneshot::Receiver<(String, String)>,
        timeout: Option<Duration>,
    },
}

fn pair(key: String, item: String) -> Frame {
    Frame::Array(vec![Frame::Bulk(key), Frame::Bulk(item)])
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

        let reply = match handle_frame(frame, &store, &mut session) {
            Outcome::Reply(frame) => frame,
            Outcome::Block { id, mut rx, timeout } => {
                let timer = async {
                    match timeout {
                        Some(d) => tokio::time::sleep(d).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    delivered = &mut rx => {
                        let (key, item) = delivered
                            .expect("sender is only dropped after delivering or after we unblock");
                        pair(key, item)
                    }

                    _ = timer => match give_up_waiting(&store, session.db, id, &mut rx) {
                        Some((key, item)) => pair(key, item),
                        None => Frame::NullArray,
                    },

                    _ = conn.closed() => {
                        store.lock(session.db).unblock(id);
                        return Ok(());
                    }
                }
            }
        };
        conn.write_frame(&reply).await.map_err(ConnError::Io)?;
    }
}


fn give_up_waiting(store: &Store, db_index: usize, id: WaiterId, rx: &mut oneshot::Receiver<(String, String)>,) -> Option<(String, String)> {
    let mut db = store.lock(db_index);
    if db.unblock(id) {
        None
    } else {
        Some(rx.try_recv().expect("a served waiter always has its item"))
    }
}


fn handle_frame(frame: Frame, store: &Store, session: &mut Session) -> Outcome {
    let cmd = match Command::from_frame(frame) {
        Ok(cmd) => cmd,
        Err(msg) => return Outcome::Reply(Frame::Error(msg)),
    };

    match cmd {
        Command::Ping(None) => Outcome::Reply(Frame::Simple("PONG".into())),
        Command::Ping(Some(msg)) => Outcome::Reply(Frame::Bulk(msg)),
        Command::Select(index) => {
            if session.started {
                Outcome::Reply(Frame::Error("ERR SELECT is only allowed at the start of a session".into()))
            } else {
                session.db = index;
                Outcome::Reply(Frame::Simple("OK".into()))
            }
        }
        data_cmd => {
            session.started = true;
            execute(data_cmd, store, session.db)
        }
    }
}

fn execute(cmd: Command, store: &Store, db_index: usize) -> Outcome {
    let mut db = store.lock(db_index);

    let reply = match cmd {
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
            let entry = db.data.entry(key.clone()).or_insert_with(|| Value::List(VecDeque::new()));
            let list = match entry {
                Value::List(list) => list,
                Value::Str(_) => return Outcome::Reply(wrong_type()),
            };
            for v in values {
                match side {
                    Side::Left => list.push_front(v),
                    Side::Right => list.push_back(v),
                }
            }
            let len = list.len() as i64;
            db.serve_waiters(&key);
            Frame::Integer(len)
        }

        Command::Bpop { side, keys, timeout } => match db.pop_first(side, &keys) {
            Ok(Some((key, item))) => pair(key, item),
            Err(WrongType) => wrong_type(),
            Ok(None) => {
                let (id, rx) = db.block(side, keys);
                return Outcome::Block { id, rx, timeout };
            }
        },

        Command::Ping(_) | Command::Select(_) => unreachable!("handled in handle_frame"),
    };
    Outcome::Reply(reply)
}

fn wrong_type() -> Frame {
    Frame::Error("WRONGTYPE Operation against a key holding the wrong kind of value".into())
}