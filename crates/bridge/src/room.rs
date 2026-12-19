//! A JSON text WebSocket to one realtime room, like the original's Pages room.

use crate::cloud::{Outgoing, open, spawn};
use anyhow::{Result, anyhow};
use async_channel::Receiver;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;

/// The sending half of a room; dropping it closes the socket.
pub struct Room(Outgoing);

impl Room {
    /// Opens `url` with the one WebSocket subprotocol `protocol`, off the UI thread.
    /// The receiver yields each text frame and closes with the socket.
    /// Errors never include `url`, whose query may hold the room token.
    pub fn connect(url: &str, protocol: &str) -> Result<(Self, Receiver<String>)> {
        let mut request = url
            .into_client_request()
            .map_err(|_| anyhow!("invalid room endpoint"))?;
        let protocol =
            HeaderValue::from_str(protocol).map_err(|_| anyhow!("invalid room protocol"))?;
        request
            .headers_mut()
            .insert("sec-websocket-protocol", protocol);
        let (socket, _) = open(request)?;
        let (sender, receiver) = async_channel::unbounded();
        let outgoing = spawn(
            socket,
            "pages-room",
            move |text| {
                sender
                    .try_send(text.to_owned())
                    .map_err(|_| anyhow!("room reader closed"))
            },
            || {},
        )?;
        Ok((Self(outgoing), receiver))
    }

    /// Queues one text frame; fails once the room has closed.
    pub fn send(&self, text: String) -> Result<()> {
        self.0.send(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::Message;
    use tungstenite::handshake::server::{Request, Response};

    #[test]
    // The handshake callback's error type is tungstenite's `ErrorResponse`.
    #[allow(clippy::result_large_err)]
    fn room_offers_its_protocol_and_carries_text_both_ways() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/ws?token=secret", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket =
                tungstenite::accept_hdr(stream, |request: &Request, mut response: Response| {
                    assert_eq!(request.uri().query(), Some("token=secret"));
                    let protocol = request.headers()["sec-websocket-protocol"].clone();
                    assert_eq!(protocol, "pages-realtime-room.page_1");
                    response
                        .headers_mut()
                        .insert("sec-websocket-protocol", protocol);
                    Ok(response)
                })
                .unwrap();
            assert_eq!(socket.read().unwrap(), Message::Text("hello".into()));
            socket.send(Message::Text("world".into())).unwrap();
            let _ = socket.close(None);
            let _ = socket.flush();
        });
        let (room, frames) = Room::connect(&url, "pages-realtime-room.page_1").unwrap();
        room.send("hello".into()).unwrap();
        assert_eq!(frames.recv_blocking().unwrap(), "world");
        assert!(frames.recv_blocking().is_err());
        server.join().unwrap();
    }
}
