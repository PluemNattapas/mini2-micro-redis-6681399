use std::time::Duration;

use crate::frame::Frame;

pub const NUM_DBS: usize = 16;
pub const MAX_BPOP_KEYS: usize = 5;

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


impl Command {
    
    pub fn from_frame(frame: Frame) -> Result<Command, String> {
        let Frame::Array(items) = frame else {
            return Err("ERR Protocol error: expected an array".into());
        };
        let mut args = Vec::with_capacity(items.len());
        for item in items {
            match item {
                Frame::Bulk(s) => args.push(s),
                _ => return Err("ERR Protocol error: expected bulk strings".into()),
            }
        }
        if args.is_empty() {
            return Err("ERR Protocol error: empty command".into());
        }

        let original_name = args.remove(0);
        let name = original_name.to_ascii_lowercase();
        let n = args.len();

        match name.as_str() {
            "ping" => {
                check_num_arg(&name, n <= 1)?;
                Ok(Command::Ping(args.into_iter().next()))
            }
            "select" => {
                check_num_arg(&name, n == 1)?;
                let index: i64 = args[0]
                    .parse()
                    .map_err(|_| "ERR value is not an integer or out of range".to_string())?;
                if !(0..NUM_DBS as i64).contains(&index) {
                    return Err("ERR DB index is out of range".into());
                }
                Ok(Command::Select(index as usize))
            }
            "get" => {
                check_num_arg(&name, n == 1)?;
                Ok(Command::Get { key: args.remove(0) })
            }
            "set" => {
                check_num_arg(&name, n >= 2)?;
                if n > 2 {
                    return Err("ERR syntax error".into());
                }
                let value = args.remove(1);
                let key = args.remove(0);
                Ok(Command::Set { key, value })
            }
            "exists" => {
                check_num_arg(&name, n >= 1)?;
                Ok(Command::Exists { keys: args })
            }
            "lpush" | "rpush" => {
                check_num_arg(&name, n >= 2)?;
                let side = if name == "lpush" {Side::Left} else {Side::Right};
                let key = args.remove(0);
                Ok(Command::Push { side, key, values: args })
            }
            "blpop" | "brpop" => {
                check_num_arg(&name, n >= 2)?;
                let side = if name == "blpop" {Side::Left} else {Side::Right};
                let timeout = parse_timeout(&args[n - 1])?;
                args.truncate(n - 1);
                if args.len() > MAX_BPOP_KEYS {
                    return Err(format!("ERR {name} supports at most {MAX_BPOP_KEYS} keys"));
                }
                Ok(Command::Bpop { side, keys: args, timeout })
            }
            _ => {
                let shown: String = args.iter().map(|a| format!("'{a}' ")).collect();
                Err(format!(
                    "ERR unknown command '{original_name}', with args beginning with: {shown}"
                ))
            }
        }
    }
}


fn check_num_arg(name: &str, ok: bool) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("ERR wrong number of arguments for '{name}' command"))
    }
}

fn parse_timeout(s: &str) -> Result<Option<Duration>, String> {
    let not_a_float = || "ERR timeout is not a float or out of range".to_string();
    let secs: f64 = s.parse().map_err(|_| not_a_float())?;
    if !secs.is_finite() {
        return Err(not_a_float());
    }
    if secs < 0.0 {
        return Err("ERR timeout is negative".into());
    }
    if secs == 0.0 {
        return Ok(None);
    }
    Duration::try_from_secs_f64(secs).map(Some).map_err(|_| not_a_float())
}