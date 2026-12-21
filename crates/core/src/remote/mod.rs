//! Host-side remote access wire protocol and WebSocket server.

pub mod host;
pub(crate) mod hub;
pub mod protocol;

pub use host::{RemoteBinder, RemoteHost, RemoteHostManager, bind_tailscale_listener};
pub use protocol::{
    ClientMessage, DisconnectCode, HelloAuth, HelloErrorCode, PROTOCOL_VERSION, ServerMessage,
};
