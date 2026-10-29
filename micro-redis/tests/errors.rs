mod common;

use redis::RedisResult;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn garbage_gets_protocol_error_then_close() {
    let port = common::start_server().await;
    let mut s = common::raw(port).await;

    let reply = common::raw_request(&mut s, b"hello there\r\n").await;
    assert!(reply.starts_with(b"-ERR Protocol error"), "{:?}", String::from_utf8_lossy(&reply));
    assert!(common::is_closed(&mut s).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invalid_utf8_is_rejected() {
    let port = common::start_server().await;
    let mut s = common::raw(port).await;

    // SET k <0xFF 0xFE>: not valid UTF-8 (our string-based design)
    let reply = common::raw_request(&mut s, b"*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$2\r\n\xff\xfe\r\n").await;
    assert!(reply.starts_with(b"-ERR Protocol error"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_bad_client_does_not_affect_others() {
    let port = common::start_server().await;
    let mut good = common::connect(port).await;
    let _: () = redis::cmd("SET").arg("k").arg("v").query_async(&mut good).await.unwrap();

    let mut bad = common::raw(port).await;
    common::raw_request(&mut bad, b"\x00\x01garbage\r\n").await;

    let v: Option<String> = redis::cmd("GET").arg("k").query_async(&mut good).await.unwrap();
    assert_eq!(v.as_deref(), Some("v"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn command_errors_keep_the_connection_usable() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let r: RedisResult<()> = redis::cmd("FLY").arg("away").query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("unknown command"));

    let r: RedisResult<()> = redis::cmd("GET").query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("wrong number of arguments"));

    let pong: String = redis::cmd("PING").query_async(&mut con).await.unwrap();
    assert_eq!(pong, "PONG"); // still alive
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blpop_errors_over_the_wire() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let _: () = redis::cmd("SET").arg("s").arg("v").query_async(&mut con).await.unwrap();
    let r: RedisResult<()> = redis::cmd("BLPOP").arg("s").arg(0).query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("WRONGTYPE"));

    let r: RedisResult<()> = redis::cmd("BLPOP").arg(&["a", "b", "c", "d", "e", "f"]).arg(0).query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("at most 5 keys"));

    let r: RedisResult<()> = redis::cmd("BLPOP").arg("q").arg(-1).query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("negative"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_commands_in_one_write_both_answered_in_order() {
    // not required by the spec (no pipelining), but our buffer handles it for free
    let port = common::start_server().await;
    let mut s = common::raw(port).await;

    s.write_all(b"*1\r\n$4\r\nPING\r\n*2\r\n$4\r\nPING\r\n$2\r\nhi\r\n").await.unwrap();
    let expected = b"+PONG\r\n$2\r\nhi\r\n";
    let mut got = vec![0u8; expected.len()];
    s.read_exact(&mut got).await.unwrap(); // waits for exactly this many bytes
    assert_eq!(got, expected);
}