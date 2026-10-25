use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Ping(Option<String>),
    Select(usize),
    Get { key: String },
    Set { key: String, value: String },
    Exists { keys: Vec<String> },
    Push { side: Side, key: String, values: Vec<String> }, // lpush, rpush
    Bpop { side: Side, keys: Vec<String>, timeout: Option<Duration> }, // bl, br
}