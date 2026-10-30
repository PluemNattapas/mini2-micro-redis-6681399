mod common;

use redis::RedisResult;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn select_at_start_is_ok() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let r: String = redis::cmd("SELECT").arg(3).query_async(&mut con).await.unwrap();
    assert_eq!(r, "OK");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn select_twice_before_data_is_ok() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let _: () = redis::cmd("PING").query_async(&mut con).await.unwrap(); // PING doesn't end the start
    let _: () = redis::cmd("SELECT").arg(1).query_async(&mut con).await.unwrap();
    let _: () = redis::cmd("SELECT").arg(2).query_async(&mut con).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn select_after_data_command_fails() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    // GET touches data (even though it just says "not implemented" for now)
    let _: RedisResult<()> = redis::cmd("GET").arg("k").query_async(&mut con).await;

    let r: RedisResult<()> = redis::cmd("SELECT").arg(1).query_async(&mut con).await;
    let err = r.unwrap_err().to_string();
    assert!(err.contains("start of a session"), "got: {err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_argument_check_does_not_end_start() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let _: RedisResult<()> = redis::cmd("GET").query_async(&mut con).await; // no key: arity error
    let r: String = redis::cmd("SELECT").arg(1).query_async(&mut con).await.unwrap();
    assert_eq!(r, "OK");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn select_out_of_range() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let r: RedisResult<()> = redis::cmd("SELECT").arg(16).query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("out of range"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sessions_are_separate() {
    let port = common::start_server().await;
    let mut a = common::connect(port).await;
    let mut b = common::connect(port).await;

    // A touches data, so A can no longer SELECT...
    let _: RedisResult<()> = redis::cmd("GET").arg("k").query_async(&mut a).await;
    let ra: RedisResult<()> = redis::cmd("SELECT").arg(1).query_async(&mut a).await;
    assert!(ra.is_err());

    // ...but B is a different session, still at its start
    let rb: String = redis::cmd("SELECT").arg(1).query_async(&mut b).await.unwrap();
    assert_eq!(rb, "OK");
}