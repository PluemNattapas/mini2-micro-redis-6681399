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