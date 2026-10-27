use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};
use tokio::sync::oneshot;

use crate::command::{NUM_DBS, Side};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    List(VecDeque<String>),
}

pub type WaiterId = u64;

struct Blocked {
    side: Side,
    keys: Vec<String>,
    tx: oneshot::Sender<(String, String)>,
}

#[derive(Default)]
pub struct Db {
    pub data: HashMap<String, Value>,
    queues: HashMap<String, VecDeque<WaiterId>>,
    blocked: HashMap<WaiterId, Blocked>,
    next_id: WaiterId,
}

#[derive(Debug, PartialEq)]
pub struct WrongType;


impl Db {
    pub fn pop_first(
        &mut self,
        side: Side,
        keys: &[String],
    ) -> Result<Option<(String, String)>, WrongType> {
        for key in keys {
            match self.data.get_mut(key) {
                None => continue,
                Some(Value::Str(_)) => return Err(WrongType),
                Some(Value::List(list)) => {
                    let item = match side {
                        Side::Left => list.pop_front(),
                        Side::Right => list.pop_back(),
                    }
                    .expect("invariant broken: stored lists are never empty");
                    if list.is_empty() {
                        self.data.remove(key);
                    }
                    return Ok(Some((key.clone(), item)));
                }
            }
        }
        Ok(None)
    }

    pub fn block(
        &mut self,
        side: Side,
        keys: Vec<String>,
    ) -> (WaiterId, oneshot::Receiver<(String, String)>) {
        let (tx, rx) = oneshot::channel();
        let id = self.next_id;
        self.next_id += 1;
        for key in &keys {
            self.queues.entry(key.clone()).or_default().push_back(id);
        }
        self.blocked.insert(id, Blocked { side, keys, tx });
        (id, rx)
    }

    pub fn unblock(&mut self, id: WaiterId) -> bool {
        self.take_waiter(id).is_some()
    }

    fn take_waiter(&mut self, id: WaiterId) -> Option<Blocked> {
        let waiter = self.blocked.remove(&id)?;
        for key in &waiter.keys {
            if let Some(queue) = self.queues.get_mut(key) {
                queue.retain(|&w| w != id);
                if queue.is_empty() {
                    self.queues.remove(key);
                }
            }
        }
        Some(waiter)
    }

    pub fn serve_waiters(&mut self, key: &str) {
        loop {
            let has_item = matches!(self.data.get(key), Some(Value::List(_)));
            let next = self.queues.get(key).and_then(|q| q.front().copied());
            let (true, Some(id)) = (has_item, next) else {
                return;
            };

            let waiter = self.take_waiter(id).expect("queued waiter is always registered");
            let Some(Value::List(list)) = self.data.get_mut(key) else {
                unreachable!("cehcked above");
            };

            let item = match waiter.side {
                Side::Left => list.pop_front(),
                Side::Right => list.pop_back(),
            }
            .expect("invariant broken: stored lists are never empty");

            match waiter.tx.send((key.to_string(), item)) {
                Ok(()) => {
                    if list.is_empty() {
                        self.data.remove(key);
                    }
                }
                Err((_, item)) => {
                    match waiter.side {
                        Side::Left => list.push_front(item),
                        Side::Right => list.push_back(item),
                    }
                }
            }
        }
    }
}

pub struct Store {
    dbs: [Mutex<Db>; NUM_DBS]
}

impl Store {
    pub fn new() -> Self {
        Store {
            dbs: std::array::from_fn(|_| Mutex::new(Db::default())),
        }
    }

    pub fn lock(&self, index: usize) -> MutexGuard<'_, Db> {
        self.dbs[index].lock().expect("database lock poisoned")
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}