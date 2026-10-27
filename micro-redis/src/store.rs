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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn databases_are_independent() {
        let store = Store::new();
        store.lock(0).data.insert("k".into(), Value::Str("zero".into()));
        store.lock(3).data.insert("k".into(), Value::Str("three".into()));

        assert_eq!(store.lock(0).data.get("k"), Some(&Value::Str("zero".into())));
        assert_eq!(store.lock(3).data.get("k"), Some(&Value::Str("three".into())));
        assert_eq!(store.lock(5).data.get("k"), None);
    }

    #[test]
    fn a_key_holds_one_type() {
        let store = Store::new();
        let mut db = store.lock(0);
        db.data.insert("k".into(), Value::Str("s".into()));
        db.data.insert("k".into(), Value::List(VecDeque::from(["a".to_string()])));
        // the list replaced the string; there is never "both"
        assert!(matches!(db.data.get("k"), Some(Value::List(_))));
    }
    
    fn s(x: &str) -> String {
        x.to_string()
    }

    fn db_with(entries: &[(&str, Value)]) -> Db {
        let mut db = Db::default();
        for (k, v) in entries {
            db.data.insert(s(k), v.clone());
        }
        db
    }

    fn list(items: &[&str]) -> Value {
        Value::List(items.iter().map(|i| s(i)).collect())
    }

    #[test]
    fn pop_left_and_right() {
        let mut db = db_with(&[("q", list(&["a", "b", "c"]))]);
        assert_eq!(db.pop_first(Side::Left, &[s("q")]), Ok(Some((s("q"), s("a")))));
        assert_eq!(db.pop_first(Side::Right, &[s("q")]), Ok(Some((s("q"), s("c")))));
    }

    #[test]
    fn popping_last_item_deletes_key() {
        let mut db = db_with(&[("q", list(&["only"]))]);
        db.pop_first(Side::Left, &[s("q")]).unwrap();
        assert!(!db.data.contains_key("q")); // the invariant holds
    }

    #[test]
    fn first_existing_key_wins() {
        let mut db = db_with(&[("b", list(&["from b"])), ("c", list(&["from c"]))]);
        let keys = [s("a"), s("b"), s("c")]; // a is missing, so b is first
        assert_eq!(db.pop_first(Side::Left, &keys), Ok(Some((s("b"), s("from b")))));
    }

    #[test]
    fn all_missing_is_none() {
        let mut db = Db::default();
        assert_eq!(db.pop_first(Side::Left, &[s("x"), s("y")]), Ok(None));
    }

    #[test]
    fn string_key_is_wrongtype() {
        let mut db = db_with(&[("k", Value::Str(s("v")))]);
        assert_eq!(db.pop_first(Side::Left, &[s("k")]), Err(WrongType));
        assert_eq!(db.data.get("k"), Some(&Value::Str(s("v")))); // untouched
    }
}