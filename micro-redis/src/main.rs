use clap::Parser;
use tokio::net::TcpListener;

#[derive(Parser)]
#[command(about = "A tiny Redis-compatible server")]
struct Args {
    #[arg(long, default_value_t = 6379)]
    port: u16,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args = Args::parse();
    let listener = TcpListener::bind(("0.0.0.0", args.port)).await?;
    println!("port: {}", args.port);

    micro_redis::run(listener).await;
    Ok(())
}