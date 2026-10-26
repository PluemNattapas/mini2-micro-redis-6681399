mod common;

use redis::aio::MultiplexedConnection;

async fn rpush(con: &mut MultiplexedConnection, key: &str, items: &[&str]) -> i64 {
    redis::cmd("RPUSH").arg(key).arg(items).query_async(con).await.unwrap()
}

async fn blpop(con: &mut MultiplexedConnection, keys: &[&str], timeout: f64) -> Option<(String, String)> {
    redis::cmd("BLPOP").arg(keys).arg(timeout).query_async(con).await.unwrap()
}

#[tokio::test]
async fn blpop_takes_from_the_left() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["a", "b", "c"]).await;

    assert_eq!(blpop(&mut con, &["q"], 1.0).await, Some(("q".into(), "a".into())));
    assert_eq!(blpop(&mut con, &["q"], 1.0).await, Some(("q".into(), "b".into())));
}

#[tokio::test]
async fn brpop_takes_from_the_right() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["a", "b", "c"]).await;

    let r: Option<(String, String)> =
        redis::cmd("BRPOP").arg("q").arg(1).query_async(&mut con).await.unwrap();
    assert_eq!(r, Some(("q".into(), "c".into())));
}

#[tokio::test]
async fn first_key_with_items_wins() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "second", &["x"]).await;
    rpush(&mut con, "third", &["y"]).await;

    let r = blpop(&mut con, &["first", "second", "third"], 1.0).await;
    assert_eq!(r, Some(("second".into(), "x".into())));
}

#[tokio::test]
async fn popping_everything_removes_the_key() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    rpush(&mut con, "q", &["only"]).await;
    blpop(&mut con, &["q"], 1.0).await;

    let n: i64 = redis::cmd("EXISTS").arg("q").query_async(&mut con).await.unwrap();
    assert_eq!(n, 0);
}