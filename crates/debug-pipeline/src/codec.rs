//! Protocol Codec trait and SymbolTable registry for strongly-typed telemetry extraction.

use anyhow::Result;
use debug_core::{SignalDescriptor, SignalSample, SignalValue, TransportFrame};
use std::collections::{HashMap, HashSet};

/// Active signal symbol table used by `debug-safety` to reject hallucinated signal names.
#[derive(Debug, Default, Clone)]
pub struct SymbolTable {
    descriptors: HashMap<String, SignalDescriptor>,
}

impl SymbolTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, descriptor: SignalDescriptor) {
        self.descriptors.insert(descriptor.name.clone(), descriptor);
    }

    pub fn contains(&self, signal_name: &str) -> bool {
        self.descriptors.contains_key(signal_name)
    }

    pub fn names(&self) -> HashSet<String> {
        self.descriptors.keys().cloned().collect()
    }
}

pub trait Codec: Send + Sync {
    fn name(&self) -> &'static str;
    fn declared_signals(&self) -> Vec<SignalDescriptor>;
    fn decode(&self, frame: &TransportFrame) -> Result<Vec<SignalSample>>;
}

/// Built-in JSON-lines telemetry codec (e.g. `{"motor.temp": 62.5, "bus.v": 24.1}`).
pub struct JsonLinesCodec {
    declared: Vec<SignalDescriptor>,
}

impl JsonLinesCodec {
    pub fn new(declared: Vec<SignalDescriptor>) -> Self {
        Self { declared }
    }
}

impl Codec for JsonLinesCodec {
    fn name(&self) -> &'static str {
        "jsonl"
    }

    fn declared_signals(&self) -> Vec<SignalDescriptor> {
        self.declared.clone()
    }

    fn decode(&self, frame: &TransportFrame) -> Result<Vec<SignalSample>> {
        let map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&frame.payload)?;
        let mut samples = Vec::with_capacity(map.len());
        for (k, v) in map {
            let value = match v {
                serde_json::Value::Number(n) => {
                    if let Some(i) = n.as_i64() {
                        SignalValue::Int(i)
                    } else if let Some(f) = n.as_f64() {
                        SignalValue::Float(f)
                    } else {
                        continue;
                    }
                }
                serde_json::Value::Bool(b) => SignalValue::Bool(b),
                serde_json::Value::String(s) => SignalValue::Text(s),
                _ => continue,
            };
            let unit = self
                .declared
                .iter()
                .find(|d| d.name == k)
                .and_then(|d| d.unit.clone());
            samples.push(SignalSample {
                channel_id: frame.channel_id.clone(),
                signal: k,
                value,
                unit,
                t_mono_ns: frame.t_mono_ns,
                seq: frame.seq,
            });
        }
        Ok(samples)
    }
}
