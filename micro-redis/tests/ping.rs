mod common;

#[tokio::test]
async fn ping_pong() {
    let port = common::start_server().await;
    let mut con = common::connect(port).await;

    let reply: String = redis::cmd("PING").query_async(&mut con).await.unwrap();
    assert_eq!(reply, "PONG");

    let echo: String = redis::cmd("PING").arg("hi").query_async(&mut con).await.unwrap();
    assert_eq!(echo, "hi");
}