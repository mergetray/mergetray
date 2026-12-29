//! Remote access wire protocol, host WebSocket server, and client connection manager.

pub mod cli;
pub mod client;
pub mod host;
pub(crate) mod hub;
pub mod manager;
pub mod protocol;

pub use client::{
    ClientOptions, PairedHostInfo, RemoteClient, RemoteClientError, RemoteClientIdentity,
    RemoteClientNotice, RemoteDisconnect, RemoteNoticeSink, resolve_host_dial_address,
    resolve_tailscale_peer_address,
};
pub use host::{RemoteBinder, RemoteHost, RemoteHostManager, bind_tailscale_listener};
pub use manager::{
    RemoteClientManager, RemoteConnectionChange, RemoteConnectionErrorCode, RemoteConnectionState,
    RemoteHostConnectionStatus, RemoteManagerEvent, RemoteManagerEventSink, RemoteManagerOptions,
    RemotePairTarget,
};
pub use protocol::{
    ClientMessage, DisconnectCode, HelloAuth, HelloErrorCode, PROTOCOL_VERSION, ServerMessage,
};
