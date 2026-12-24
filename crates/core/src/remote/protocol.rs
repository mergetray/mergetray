//! Versioned JSON wire protocol for remote access over WebSocket text frames.
//!
//! Every connection begins with a [`ClientMessage::Hello`] handshake carrying
//! the protocol version, app version, client device identity, and either a
//! one-time pairing code or a previously issued per-device bearer token.
//!
//! After [`ServerMessage::HelloOk`], clients send correlated
//! [`ClientMessage::Request`] frames wrapping [`crate::Request`] and receive
//! [`ServerMessage::Response`] or [`ServerMessage::Error`] replies alongside
//! host-pushed [`ServerMessage::StateChanged`] and
//! [`ServerMessage::StreamGitChanged`] notices.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::device::DeviceIdentity;
use crate::error::ApiError;
use crate::ids::{DeviceId, SessionId, StreamId, TerminalId};
use crate::request::{Request, Response};
use crate::sessions::SessionEvent;
use crate::terminals::TerminalEvent;

/// Wire protocol version negotiated during the initial WebSocket handshake.
pub const PROTOCOL_VERSION: u32 = 1;

/// Authentication credentials presented in [`ClientMessage::Hello`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum HelloAuth {
    /// Redeem the host's active one-time pairing code and receive a bearer token.
    Pair { code: String },
    /// Authenticate an already-paired device with its bearer token.
    Token { token: String },
}

impl fmt::Debug for HelloAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pair { .. } => f.debug_struct("Pair").field("code", &"[redacted]").finish(),
            Self::Token { .. } => f
                .debug_struct("Token")
                .field("token", &"[redacted]")
                .finish(),
        }
    }
}

/// Frames sent by a remote client to the host over WebSocket text messages.
///
/// Unknown fields are rejected so clients cannot smuggle provenance fields.
#[derive(Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ClientMessage {
    /// First message on every connection: version check plus pairing or token auth.
    Hello {
        protocol_version: u32,
        app_version: String,
        device_id: DeviceId,
        device_name: String,
        auth: HelloAuth,
    },
    /// Correlated core request executed through [`crate::Core::handle_with_context`].
    Request { id: u64, request: Box<Request> },
    /// Streams a session as [`ServerMessage::SessionEvent`] frames whose
    /// `channel_id` is this `id`. Answered by [`ServerMessage::SessionAttached`].
    AttachSession { id: u64, session_id: SessionId },
    /// Streams a terminal as [`ServerMessage::TerminalEvent`] frames whose
    /// `channel_id` is this `id`, scrollback first. Answered by
    /// [`ServerMessage::TerminalAttached`]. `resume` reattaches after a lost
    /// connection, without taking the terminal from another device.
    AttachTerminal {
        id: u64,
        terminal_id: TerminalId,
        resume: bool,
    },
    /// Ends a channel. Not answered.
    Detach { channel_id: u64 },
    /// Types into a terminal. One terminal's writes and resizes run in the
    /// order they were sent.
    WriteTerminal {
        id: u64,
        terminal_id: TerminalId,
        data: String,
    },
    ResizeTerminal {
        id: u64,
        terminal_id: TerminalId,
        rows: u16,
        cols: u16,
    },
    /// Application-level keepalive probe answered with [`ServerMessage::Pong`].
    Ping {
        #[serde(default)]
        seq: Option<u64>,
    },
}

impl ClientMessage {
    /// The id the host answers with, for messages it answers.
    pub(crate) const fn id(&self) -> Option<u64> {
        match self {
            Self::Request { id, .. }
            | Self::AttachSession { id, .. }
            | Self::AttachTerminal { id, .. }
            | Self::WriteTerminal { id, .. }
            | Self::ResizeTerminal { id, .. } => Some(*id),
            Self::Hello { .. } | Self::Detach { .. } | Self::Ping { .. } => None,
        }
    }
}

impl fmt::Debug for ClientMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hello {
                protocol_version,
                app_version,
                device_id,
                device_name,
                auth,
            } => f
                .debug_struct("Hello")
                .field("protocol_version", protocol_version)
                .field("app_version", app_version)
                .field("device_id", device_id)
                .field("device_name", device_name)
                .field("auth", auth)
                .finish(),
            Self::Request { id, request } => f
                .debug_struct("Request")
                .field("id", id)
                .field("request", request)
                .finish(),
            Self::AttachSession { id, session_id } => f
                .debug_struct("AttachSession")
                .field("id", id)
                .field("session_id", session_id)
                .finish(),
            Self::AttachTerminal {
                id,
                terminal_id,
                resume,
            } => f
                .debug_struct("AttachTerminal")
                .field("id", id)
                .field("terminal_id", terminal_id)
                .field("resume", resume)
                .finish(),
            Self::Detach { channel_id } => f
                .debug_struct("Detach")
                .field("channel_id", channel_id)
                .finish(),
            // What someone types may be a password.
            Self::WriteTerminal {
                id,
                terminal_id,
                data,
            } => f
                .debug_struct("WriteTerminal")
                .field("id", id)
                .field("terminal_id", terminal_id)
                .field("data_len", &data.len())
                .finish(),
            Self::ResizeTerminal {
                id,
                terminal_id,
                rows,
                cols,
            } => f
                .debug_struct("ResizeTerminal")
                .field("id", id)
                .field("terminal_id", terminal_id)
                .field("rows", rows)
                .field("cols", cols)
                .finish(),
            Self::Ping { seq } => f.debug_struct("Ping").field("seq", seq).finish(),
        }
    }
}

/// Machine-readable reason a [`ClientMessage::Hello`] handshake was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelloErrorCode {
    ProtocolMismatch,
    VersionMismatch,
    PairingFailed,
    AuthFailed,
    ProtocolError,
}

/// Machine-readable reason the host closed an authenticated connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisconnectCode {
    Revoked,
    HostDisabled,
    HostShuttingDown,
    SlowClient,
    ProtocolError,
}

/// Frames sent by the host to a remote client over WebSocket text messages.
#[derive(Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ServerMessage {
    /// Handshake accepted; subsequent requests execute as this client device.
    HelloOk {
        protocol_version: u32,
        app_version: String,
        host: DeviceIdentity,
        /// Fresh per-device bearer token, returned once on [`HelloAuth::Pair`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issued_token: Option<String>,
    },
    /// Handshake refused; the host closes the connection immediately after.
    HelloError {
        code: HelloErrorCode,
        message: String,
        host_protocol_version: u32,
        host_app_version: String,
    },
    /// Successful reply to a [`ClientMessage::Request`], or to a terminal
    /// write or resize.
    Response { id: u64, response: Box<Response> },
    /// Failed reply to any client message with an `id`.
    Error { id: u64, error: ApiError },
    /// Answers [`ClientMessage::AttachSession`].
    SessionAttached { id: u64 },
    SessionEvent {
        channel_id: u64,
        event: Box<SessionEvent>,
    },
    /// Answers [`ClientMessage::AttachTerminal`]. `attached` is false when the
    /// channel has already ended: the terminal exited, or another device has it.
    TerminalAttached { id: u64, attached: bool },
    TerminalEvent {
        channel_id: u64,
        event: TerminalEvent,
    },
    /// Host state changed (action, sync, session, terminal, automation, etc.).
    StateChanged,
    /// Cached local git facts changed for one stream on the host.
    StreamGitChanged { stream_id: StreamId },
    /// Reply to [`ClientMessage::Ping`].
    Pong {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
    },
    /// Host is closing this connection for an explicit reason.
    Disconnected {
        code: DisconnectCode,
        message: String,
    },
}

impl fmt::Debug for ServerMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HelloOk {
                protocol_version,
                app_version,
                host,
                issued_token,
            } => f
                .debug_struct("HelloOk")
                .field("protocol_version", protocol_version)
                .field("app_version", app_version)
                .field("host", host)
                .field("issued_token", &issued_token.as_ref().map(|_| "[redacted]"))
                .finish(),
            Self::HelloError {
                code,
                message,
                host_protocol_version,
                host_app_version,
            } => f
                .debug_struct("HelloError")
                .field("code", code)
                .field("message", message)
                .field("host_protocol_version", host_protocol_version)
                .field("host_app_version", host_app_version)
                .finish(),
            Self::Response { id, response } => f
                .debug_struct("Response")
                .field("id", id)
                .field("response", response)
                .finish(),
            Self::Error { id, error } => f
                .debug_struct("Error")
                .field("id", id)
                .field("error", error)
                .finish(),
            Self::SessionAttached { id } => {
                f.debug_struct("SessionAttached").field("id", id).finish()
            }
            Self::SessionEvent { channel_id, event } => f
                .debug_struct("SessionEvent")
                .field("channel_id", channel_id)
                .field("event", event)
                .finish(),
            Self::TerminalAttached { id, attached } => f
                .debug_struct("TerminalAttached")
                .field("id", id)
                .field("attached", attached)
                .finish(),
            Self::TerminalEvent { channel_id, event } => f
                .debug_struct("TerminalEvent")
                .field("channel_id", channel_id)
                .field("event", event)
                .finish(),
            Self::StateChanged => f.write_str("StateChanged"),
            Self::StreamGitChanged { stream_id } => f
                .debug_struct("StreamGitChanged")
                .field("stream_id", stream_id)
                .finish(),
            Self::Pong { seq } => f.debug_struct("Pong").field("seq", seq).finish(),
            Self::Disconnected { code, message } => f
                .debug_struct("Disconnected")
                .field("code", code)
                .field("message", message)
                .finish(),
        }
    }
}
