//! Core domain primitives for the next-generation media-agnostic debugging kernel.
//!
//! Zero UI or hardware-driver dependencies: shared across the headless daemon,
//! Tauri desktop client, CLI, and MCP AI Agent server.

pub mod bus;
pub mod clock;
pub mod types;

pub use bus::{BatchPolicy, ChannelFilter, EventBus, FrameBatch, Subscription, GUI_DEFAULT};
pub use clock::mono_now_ns;
pub use types::{
    ChannelId, Direction, Seq, SessionId, SignalDescriptor, SignalSample, SignalValue,
    TransportFrame, TransportMeta,
};
