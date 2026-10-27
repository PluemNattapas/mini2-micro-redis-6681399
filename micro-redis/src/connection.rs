use bytes::{Buf, BytesMut};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use crate::frame::{self, Frame, ParseError};

const MAX_BUFFER: usize = 512 * 1024 * 1024 + 64 * 1024;

#[derive(Debug)]
pub enum ConnError {
    Io(std::io::Error),
    Protocol(String),
}

pub struct Connection {
    stream: TcpStream,
    buf: BytesMut,
}

impl Connection {
    pub fn new(stream: TcpStream) -> Self {
        Connection { stream, buf: BytesMut::with_capacity(4096) }
    }

    pub async fn read_frame(&mut self) -> Result<Option<Frame>, ConnError> {
        loop {
            match frame::parse(&self.buf) {
                Ok(Some((frame, used))) => {
                    self.buf.advance(used);
                    return Ok(Some(frame));
                }
                Ok(None) => {}
                Err(ParseError(msg)) => return Err(ConnError::Protocol(msg)),
            }

            if self.buf.len() > MAX_BUFFER {
                return Err(ConnError::Protocol("request too large".into()));
            }

            let n = self.stream.read_buf(&mut self.buf).await.map_err(ConnError::Io)?;
            if n == 0 {
                return if self.buf.is_empty() {
                    Ok(None)
                } else {
                    Err(ConnError::Io(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "connection closed in the middle of a frame",
                    )))
                };
            }
        }
    }

    pub async fn write_frame(&mut self, frame: &Frame) -> std::io::Result<()> {
        self.stream.write_all(&frame.to_bytes()).await
    }

    pub async fn closed(&mut self) {
        loop {
            if self.buf.len() > MAX_BUFFER {
                return;
            }
            match self.stream.read_buf(&mut self.buf).await {
                Ok(0) | Err(_) => return,
                Ok(_) => continue,
            }
        }
    }
}