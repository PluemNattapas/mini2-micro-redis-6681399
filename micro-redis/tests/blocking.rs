mod common;

use redis::aio::MultiplexedConnection;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time::sleep;

async fn rpush(con: &mut MultiplexedConnection, key: &str, items: &[&str]) -> i64 {
    redis::cmd("RPUSH").arg(key).arg(items).query_async(con).await.unwrap()
}

async fn blpop(con: &mut MultiplexedConnection, keys: &[&str], timeout: f64) -> Option<(String, String)> {
    redis::cmd("BLPOP").arg(keys).arg(timeout).query_async(con).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blpop_takes_from_the_left() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["a", "b", "c"]).await;

    assert_eq!(blpop(&mut con, &["q"], 1.0).await, Some(("q".into(), "a".into())));
    assert_eq!(blpop(&mut con, &["q"], 1.0).await, Some(("q".into(), "b".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn brpop_takes_from_the_right() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["a", "b", "c"]).await;

    let r: Option<(String, String)> =
        redis::cmd("BRPOP").arg("q").arg(1).query_async(&mut con).await.unwrap();
    assert_eq!(r, Some(("q".into(), "c".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_key_with_items_wins() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "second", &["x"]).await;
    rpush(&mut con, "third", &["y"]).await;

    let r = blpop(&mut con, &["first", "second", "third"], 1.0).await;
    assert_eq!(r, Some(("second".into(), "x".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn popping_everything_removes_the_key() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["only"]).await;
    blpop(&mut con, &["q"], 1.0).await;

    let n: i64 = redis::cmd("EXISTS").arg("q").query_async(&mut con).await.unwrap();
    assert_eq!(n, 0);
}

async fn settle() {
    sleep(Duration::from_millis(100)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocked_client_is_woken_by_push() {
    let port = common::start_server().await;
    let waiter = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q"], 0.0).await
    });
    settle().await;

    let mut pusher = common::connect(port).await;
    assert_eq!(rpush(&mut pusher, "q", &["a", "b", "c"]).await, 3); // length before handoff
    assert_eq!(waiter.await.unwrap(), Some(("q".into(), "a".into())));

    // what's left: b, c
    assert_eq!(blpop(&mut pusher, &["q"], 0.0).await, Some(("q".into(), "b".into())));
    assert_eq!(blpop(&mut pusher, &["q"], 0.0).await, Some(("q".into(), "c".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_to_block_is_first_served() {
    let port = common::start_server().await;
    let w1 = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q"], 0.0).await
    });
    settle().await;
    let w2 = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q"], 0.0).await
    });
    settle().await;

    let mut pusher = common::connect(port).await;
    rpush(&mut pusher, "q", &["one"]).await;
    assert_eq!(w1.await.unwrap(), Some(("q".into(), "one".into())));
    rpush(&mut pusher, "q", &["two"]).await;
    assert_eq!(w2.await.unwrap(), Some(("q".into(), "two".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn waiter_on_several_keys() {
    let port = common::start_server().await;
    let waiter = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["a", "b", "c"], 0.0).await
    });
    settle().await;

    let mut pusher = common::connect(port).await;
    rpush(&mut pusher, "b", &["hello"]).await;
    assert_eq!(waiter.await.unwrap(), Some(("b".into(), "hello".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn push_in_other_database_does_not_wake() {
    let port = common::start_server().await;
    let waiter = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        let _: () = redis::cmd("SELECT").arg(3).query_async(&mut con).await.unwrap();
        blpop(&mut con, &["q"], 0.0).await
    });
    settle().await;

    let mut db0 = common::connect(port).await;
    rpush(&mut db0, "q", &["wrong db"]).await;
    settle().await;
    assert!(!waiter.is_finished()); // still blocked

    let mut db3 = common::connect(port).await;
    let _: () = redis::cmd("SELECT").arg(3).query_async(&mut db3).await.unwrap();
    rpush(&mut db3, "q", &["right db"]).await;
    assert_eq!(waiter.await.unwrap(), Some(("q".into(), "right db".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_waiters_many_pushers_nothing_lost_or_duplicated() {
    let port = common::start_server().await;
    let mut waiters = Vec::new();
    for _ in 0..20 {
        waiters.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            blpop(&mut con, &["q"], 0.0).await.unwrap().1
        }));
    }
    settle().await;

    let mut pushers = Vec::new();
    for i in 0..20 {
        pushers.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            rpush(&mut con, "q", &[&i.to_string()]).await;
        }));
    }
    for p in pushers {
        p.await.unwrap();
    }

    let mut got: Vec<i32> = Vec::new();
    for w in waiters {
        got.push(w.await.unwrap().parse().unwrap());
    }
    got.sort();
    assert_eq!(got, (0..20).collect::<Vec<_>>()); // each item delivered exactly once
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn timeout_returns_nil() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let start = Instant::now();
    assert_eq!(blpop(&mut con, &["q"], 0.3).await, None);
    let waited = start.elapsed();
    assert!(waited >= Duration::from_millis(300), "returned too early: {waited:?}");
    assert!(waited < Duration::from_secs(2), "returned too late: {waited:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn item_arriving_before_timeout_is_delivered() {
    let port = common::start_server().await;
    let waiter = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q"], 5.0).await
    });
    settle().await;

    let mut pusher = common::connect(port).await;
    rpush(&mut pusher, "q", &["in time"]).await;
    assert_eq!(waiter.await.unwrap(), Some(("q".into(), "in time".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn timed_out_waiter_does_not_take_later_items() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    assert_eq!(blpop(&mut con, &["q"], 0.1).await, None); // gave up

    rpush(&mut con, "q", &["for someone else"]).await;
    let n: i64 = redis::cmd("EXISTS").arg("q").query_async(&mut con).await.unwrap();
    assert_eq!(n, 1); // the item is still in the list, not given to the old waiter
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnected_waiter_does_not_take_items() {
    let port = common::start_server().await;

    // a raw TCP client sends BLPOP q 0 by hand (RESP from Phase 1!), then vanishes
    let mut raw = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    raw.write_all(b"*3\r\n$5\r\nBLPOP\r\n$1\r\nq\r\n$1\r\n0\r\n").await.unwrap();
    settle().await;
    drop(raw);
    settle().await;

    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["precious"]).await;
    // the item must still be there for a live client
    assert_eq!(blpop(&mut con, &["q"], 1.0).await, Some(("q".into(), "precious".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn timeouts_and_pushes_racing_lose_nothing() {
    // waiters with tiny timeouts race against pushes; every item must end up
    // either delivered to exactly one waiter or still in the list, never both, never neither
    let port = common::start_server().await;
    let mut waiters = Vec::new();
    for i in 0..30 {
        waiters.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let timeout = 0.01 * (i % 5 + 1) as f64; // 10–50 ms
            blpop(&mut con, &["q"], timeout).await.map(|(_, item)| item)
        }));
    }
    let mut pushers = Vec::new();
    for i in 0..30 {
        pushers.push(tokio::spawn(async move {
            sleep(Duration::from_millis((i % 6) * 10)).await; // spread over ~50 ms
            let mut con = common::connect(port).await;
            rpush(&mut con, "q", &[&i.to_string()]).await;
        }));
    }
    for p in pushers {
        p.await.unwrap();
    }

    let mut all: Vec<i32> = Vec::new();
    for w in waiters {
        if let Some(item) = w.await.unwrap() {
            all.push(item.parse().unwrap());
        }
    }
    // collect whatever wasn't delivered
    let mut con = common::connect(port).await;
    while let Some((_, item)) = blpop(&mut con, &["q"], 0.05).await {
        all.push(item.parse().unwrap());
    }

    all.sort();
    assert_eq!(all, (0..30).collect::<Vec<_>>()); // each item exactly once
}


#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_push_serves_several_waiters_in_order() {
    let port = common::start_server().await;
    let w1 = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q"], 0.0).await
    });
    settle().await;
    let w2 = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q"], 0.0).await
    });
    settle().await;

    let mut pusher = common::connect(port).await;
    assert_eq!(rpush(&mut pusher, "q", &["a", "b", "c"]).await, 3);
    assert_eq!(w1.await.unwrap(), Some(("q".into(), "a".into())));
    assert_eq!(w2.await.unwrap(), Some(("q".into(), "b".into())));
    assert_eq!(blpop(&mut pusher, &["q"], 0.1).await, Some(("q".into(), "c".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn duplicate_keys_are_served_once() {
    let port = common::start_server().await;
    let waiter = tokio::spawn(async move {
        let mut con = common::connect(port).await;
        blpop(&mut con, &["q", "q"], 0.0).await
    });
    settle().await;

    let mut pusher = common::connect(port).await;
    rpush(&mut pusher, "q", &["one", "two"]).await;
    assert_eq!(waiter.await.unwrap(), Some(("q".into(), "one".into())));
    // "two" must still be there: the waiter was not served twice
    assert_eq!(blpop(&mut pusher, &["q"], 0.1).await, Some(("q".into(), "two".into())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connection_still_works_after_timeout() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    assert_eq!(blpop(&mut con, &["q"], 0.1).await, None);

    let pong: String = redis::cmd("PING").query_async(&mut con).await.unwrap();
    assert_eq!(pong, "PONG");
}