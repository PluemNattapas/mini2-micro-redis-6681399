pub mod frame;
pub mod connection;

use tokio::net::{TcpListener, TcpStream};
use connection::{ConnError, Connection};
use frame::Frame;


pub async fn run(listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((socket, addr)) => {
                tokio::spawn(async move {
                    if let Err(e) = handle_client(socket).await {
                        eprintln!("client {addr}: {e:?}");
                    }
                });
            }
            Err(e) => eprintln!("accept failed: {e}"),
        }
    }
}

async fn handle_client(socket: TcpStream) -> Result<(), ConnError> {
    let mut conn = Connection::new(socket);
    loop {
        let frame = match conn.read_frame().await {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(()),
            Err(ConnError::Protocol(msg)) => {
                let reply = Frame::Error(format!("ERR Protocol error: {msg}"));
                let _ = conn.write_frame(&reply).await;
                return Err(ConnError::Protocol(msg));
            }
            Err(e) => return Err(e),
        };

        let reply = handle_frame(frame);
        conn.write_frame(&reply).await.map_err(ConnError::Io)?;
    }
}


fn handle_frame(frame: Frame) -> Frame {
    let Frame::Array(items) = frame else {
        return Frame::Error("ERR Protocol error: expected an array".into());
    };
    let Some(Frame::Bulk(name)) = items.first() else {
        return Frame::Error("ERR Protocol error: expected a command name".into());
    };

    if name.eq_ignore_ascii_case("PING") {
        match items.len() {
            1 => Frame::Simple("PONG".into()),
            2 => items[1].clone(),
            _ => Frame::Error("ERR wrong number of arguments for 'ping' command".into()),
        }
    } else {
        Frame::Error(format!("ERR unknown command '{name}'"))
    }
}