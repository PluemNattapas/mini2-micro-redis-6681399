use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use crate::command::NUM_DBS;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    List(VecDeque<String>),
}

#[derive(Debug, Default)]
pub struct Db {
    pub data: HashMap<String, Value>,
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