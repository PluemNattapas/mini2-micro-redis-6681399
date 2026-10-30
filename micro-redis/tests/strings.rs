mod common;

use redis::RedisResult;

async fn get(con: &mut redis::aio::MultiplexedConnection, key: &str) -> Option<String> {
    redis::cmd("GET").arg(key).query_async(con).await.unwrap()
}

async fn set(con: &mut redis::aio::MultiplexedConnection, key: &str, value: &str) {
    let ok: String = redis::cmd("SET").arg(key).arg(value).query_async(con).await.unwrap();
    assert_eq!(ok, "OK");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_missing_is_nil() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    assert_eq!(get(&mut con, "nope").await, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_then_get() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    set(&mut con, "name", "alice").await;
    assert_eq!(get(&mut con, "name").await, Some("alice".into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_overwrites() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    set(&mut con, "k", "one").await;
    set(&mut con, "k", "two").await;
    assert_eq!(get(&mut con, "k").await, Some("two".into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn odd_values_survive_the_round_trip() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    for v in ["", "with spaces", "héllo wörld 🎉", "line\r\nbreak"] {
        set(&mut con, "k", v).await;
        assert_eq!(get(&mut con, "k").await.as_deref(), Some(v));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exists_counts_each_argument() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    set(&mut con, "a", "1").await;
    set(&mut con, "b", "2").await;

    let n: i64 = redis::cmd("EXISTS").arg("a").arg("b").arg("c").query_async(&mut con).await.unwrap();
    assert_eq!(n, 2);
    let n: i64 = redis::cmd("EXISTS").arg("a").arg("a").query_async(&mut con).await.unwrap();
    assert_eq!(n, 2); // duplicates count twice, like real Redis
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn databases_are_separate() {
    let port = common::start_server().await;

    let mut in_db3 = common::connect(port).await;
    let _: () = redis::cmd("SELECT").arg(3).query_async(&mut in_db3).await.unwrap();
    set(&mut in_db3, "k", "three").await;

    let mut in_db0 = common::connect(port).await; // no SELECT: database 0
    assert_eq!(get(&mut in_db0, "k").await, None);

    let mut also_db3 = common::connect(port).await;
    let _: () = redis::cmd("SELECT").arg(3).query_async(&mut also_db3).await.unwrap();
    assert_eq!(get(&mut also_db3, "k").await, Some("three".into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_write_is_seen_by_every_later_read() {
    // linearizability in its simplest form: once A's SET has returned,
    // any GET that starts afterwards, from ANY client, must see it.
    let port = common::start_server().await;
    let mut a = common::connect(port).await;
    let mut b = common::connect(port).await;
    for i in 0..100 {
        let v = i.to_string();
        set(&mut a, "k", &v).await;
        assert_eq!(get(&mut b, "k").await, Some(v));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_clients_writing_at_once() {
    let port = common::start_server().await;
    let mut tasks = Vec::new();
    for i in 0..50 {
        tasks.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let _: () = redis::cmd("SET").arg(format!("k{i}")).arg(i).query_async(&mut con).await.unwrap();
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }

    let mut con = common::connect(port).await;
    let keys: Vec<String> = (0..50).map(|i| format!("k{i}")).collect();
    let n: i64 = redis::cmd("EXISTS").arg(&keys).query_async(&mut con).await.unwrap();
    assert_eq!(n, 50); // no write was lost
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_with_options_is_rejected() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;
    let r: RedisResult<()> = redis::cmd("SET").arg("k").arg("v").arg("EX").arg(10).query_async(&mut con).await;
    assert!(r.unwrap_err().to_string().contains("syntax error"));
}