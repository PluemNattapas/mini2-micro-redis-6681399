mod common;

use redis::aio::MultiplexedConnection;
use std::collections::HashSet;

const PRODUCERS: usize = 8;
const CONSUMERS: usize = 8;
const ITEMS_PER_PRODUCER: usize = 200;

async fn get(con: &mut MultiplexedConnection, key: &str) -> Option<String> {
    redis::cmd("GET").arg(key).query_async(con).await.unwrap()
}

async fn set(con: &mut MultiplexedConnection, key: &str, value: &str) {
    let _: () = redis::cmd("SET").arg(key).arg(value).query_async(con).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queue_conservation_and_per_producer_order() {
    let port = common::start_server().await;

    // consumers: pop until the queue stays empty for 1s
    let mut consumers = Vec::new();
    for _ in 0..CONSUMERS {
        consumers.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let mut got: Vec<(usize, usize)> = Vec::new(); // (producer, seq)
            loop {
                let r: Option<(String, String)> =
                    redis::cmd("BLPOP").arg("q").arg(1.0).query_async(&mut con).await.unwrap();
                let Some((_, item)) = r else { break };
                let (p, i) = item.split_once(':').unwrap();
                got.push((p.parse().unwrap(), i.parse().unwrap()));
            }
            got
        }));
    }

    // producers: each pushes its items one at a time, in order
    let mut producers = Vec::new();
    for p in 0..PRODUCERS {
        producers.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            for i in 0..ITEMS_PER_PRODUCER {
                let _: i64 = redis::cmd("RPUSH").arg("q").arg(format!("{p}:{i}"))
                    .query_async(&mut con).await.unwrap();
            }
        }));
    }
    for p in producers {
        p.await.unwrap();
    }

    let mut all = HashSet::new();
    for c in consumers {
        let got = c.await.unwrap();
        // per-producer order: within one consumer, each producer's seq numbers only increase
        let mut last = vec![None::<usize>; PRODUCERS];
        for &(p, i) in &got {
            if let Some(prev) = last[p] {
                assert!(i > prev, "producer {p}: got {i} after {prev}");
            }
            last[p] = Some(i);
            // conservation: no duplicates
            assert!(all.insert((p, i)), "item {p}:{i} delivered twice");
        }
    }
    // conservation: nothing lost
    assert_eq!(all.len(), PRODUCERS * ITEMS_PER_PRODUCER);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reads_never_go_back_in_time() {
    const LAST: i64 = 500;
    let port = common::start_server().await;

    let mut readers = Vec::new();
    for _ in 0..6 {
        readers.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let mut prev = -1;
            loop {
                let now = get(&mut con, "counter").await.map_or(-1, |v| v.parse().unwrap());
                assert!(now >= prev, "time travel: saw {now} after {prev}");
                prev = now;
                if now == LAST {
                    break;
                }
            }
        }));
    }

    let mut writer = common::connect(port).await;
    for v in 0..=LAST {
        set(&mut writer, "counter", &v.to_string()).await;
    }
    for r in readers {
        r.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn read_your_writes_under_load() {
    let port = common::start_server().await;
    let mut clients = Vec::new();
    for c in 0..30 {
        clients.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let key = format!("k{c}");
            for i in 0..100 {
                let v = i.to_string();
                set(&mut con, &key, &v).await;
                assert_eq!(get(&mut con, &key).await, Some(v));
            }
        }));
    }
    for c in clients {
        c.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn databases_stay_isolated_under_load() {
    let port = common::start_server().await;
    let mut clients = Vec::new();
    for db in 0..16 {
        clients.push(tokio::spawn(async move {
            let mut con = common::connect(port).await;
            let _: () = redis::cmd("SELECT").arg(db).query_async(&mut con).await.unwrap();
            for i in 0..100 {
                let v = format!("db{db}-{i}");
                set(&mut con, "shared", &v).await;
                assert_eq!(get(&mut con, "shared").await, Some(v));
            }
        }));
    }
    for c in clients {
        c.await.unwrap();
    }
}