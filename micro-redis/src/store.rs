use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use crate::command::{NUM_DBS, Side};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    List(VecDeque<String>),
}

#[derive(Debug, Default)]
pub struct Db {
    pub data: HashMap<String, Value>,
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