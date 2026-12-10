//! Automation runtime for OmniDebug: L1 EdgeTriggerEngine + end-to-end ChannelRuntime.

pub mod runner;
pub mod trigger;

pub use runner::{ChannelRuntime, RuntimeEStopRecord};
pub use trigger::{
    EdgeTriggerEngine, SignalWindowStats, TriggerCondition, TriggerRule, TriggerSeverity,
    WakeupBudget, WakeupDigest,
};
