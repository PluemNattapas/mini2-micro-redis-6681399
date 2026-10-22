use bytes::{BytesMut};
use tokio::net::TcpStream;


pub struct Connection {
    stream: TcpStream,
    buf: BytesMut,
}

impl Connection {
    pub fn new(stream: TcpStream) -> Self {
        Connection { stream, buf: BytesMut::with_capacity(4096) }
    }
}