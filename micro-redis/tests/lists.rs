mod common;

use redis::RedisResult;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pushes_return_new_length() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let n: i64 = redis::cmd("RPUSH").arg("q").arg("a").query_async(&mut con).await.unwrap();
    assert_eq!(n, 1);
    let n: i64 = redis::cmd("RPUSH").arg("q").arg("b").arg("c").query_async(&mut con).await.unwrap();
    assert_eq!(n, 3);
    let n: i64 = redis::cmd("LPUSH").arg("q").arg("z").query_async(&mut con).await.unwrap();
    assert_eq!(n, 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrongtype_both_ways() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let _: () = redis::cmd("SET").arg("s").arg("v").query_async(&mut con).await.unwrap();
    let r: RedisResult<i64> = redis::cmd("RPUSH").arg("s").arg("x").query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("WRONGTYPE"));

    let _: i64 = redis::cmd("RPUSH").arg("l").arg("x").query_async(&mut con).await.unwrap();
    let r: RedisResult<Option<String>> = redis::cmd("GET").arg("l").query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("WRONGTYPE"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_overwrites_a_list() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let _: i64 = redis::cmd("RPUSH").arg("k").arg("a").query_async(&mut con).await.unwrap();
    let _: () = redis::cmd("SET").arg("k").arg("now a string").query_async(&mut con).await.unwrap();
    let v: Option<String> = redis::cmd("GET").arg("k").query_async(&mut con).await.unwrap();
    assert_eq!(v.as_deref(), Some("now a string"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exists_sees_lists() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let _: i64 = redis::cmd("LPUSH").arg("q").arg("a").query_async(&mut con).await.unwrap();
    let n: i64 = redis::cmd("EXISTS").arg("q").query_async(&mut con).await.unwrap();
    assert_eq!(n, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_pushes_lose_nothing() {
    let port = common::start_server().await;
    let mut tasks = Vec::new();
    for i in 0..50 {
        tasks.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let _: i64 = redis::cmd("RPUSH").arg("q").arg(i).query_async(&mut con).await.unwrap();
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }

    // one more push tells us the length: 50 earlier pushes + this one
    let mut con = common::connect(port).await;
    let n: i64 = redis::cmd("RPUSH").arg("q").arg("last").query_async(&mut con).await.unwrap();
    assert_eq!(n, 51);
}