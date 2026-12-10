//! Multi-channel zero-copy frame bus evolved from RFC #3 (`src-tauri/src/bus.rs`).
//!
//! Guarantees:
//! - Strictly monotonic `seq` starting at 1 per `(channel_id, session)`; TX and RX share one sequence.
//! - Zero-copy fan-out via `bytes::Bytes` cloning.
//! - Drop-oldest bounded per-subscriber queues with explicit `dropped_before` gap reporting.
//! - Nagle-style batching (`BatchPolicy`) so publishers never block on slow sinks.

use crate::clock::mono_now_ns;
use crate::types::{ChannelId, Direction, SessionId, TransportFrame, TransportMeta};
use bytes::Bytes;
use chrono::Utc;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelFilter {
    All,
    Only(ChannelId),
}

impl ChannelFilter {
    #[inline]
    fn matches(&self, channel_id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Only(target) => target == channel_id,
        }
    }
}

#[derive(Debug)]
pub struct FrameBatch {
    pub dropped_before: u64,
    pub frames: Vec<TransportFrame>,
}

#[derive(Debug, Clone, Copy)]
pub struct BatchPolicy {
    pub max_delay: Duration,
    pub min_interval: Duration,
    pub max_bytes: usize,
    pub max_frames: usize,
    pub queue_frames: usize,
}

/// GUI default (~60 fps worst case, bounded IPC batch budget).
pub const GUI_DEFAULT: BatchPolicy = BatchPolicy {
    max_delay: Duration::from_millis(16),
    min_interval: Duration::from_millis(4),
    max_bytes: 64 * 1024,
    max_frames: 512,
    queue_frames: 4096,
};

struct ChannelCounters {
    /// Protects `(session, seq)` together so session resets and frame allocation never tear.
    inner: Mutex<(SessionId, u64)>,
}

impl ChannelCounters {
    fn new(session: SessionId) -> Self {
        Self {
            inner: Mutex::new((session, 0)),
        }
    }

    fn reset_session(&self, session: SessionId) {
        let mut g = self.inner.lock().unwrap();
        *g = (session, 0);
    }

    fn current_session(&self) -> SessionId {
        self.inner.lock().unwrap().0
    }

    fn next_identity(&self) -> (SessionId, u64) {
        let mut g = self.inner.lock().unwrap();
        g.1 += 1;
        (g.0, g.1)
    }
}

struct SubscriberState {
    queue: VecDeque<TransportFrame>,
    dropped: u64,
    last_flush: Instant,
}

struct SubscriberShared {
    filter: ChannelFilter,
    state: Mutex<SubscriberState>,
    cond: Condvar,
    queue_frames: usize,
}

pub struct Subscription {
    shared: Arc<SubscriberShared>,
    policy: BatchPolicy,
}

impl Subscription {
    pub fn recv_batch(&self) -> Option<FrameBatch> {
        let policy = &self.policy;
        let mut st = self.shared.state.lock().unwrap();

        while st.queue.is_empty() {
            let (g, timed_out) = self
                .shared
                .cond
                .wait_timeout(st, policy.max_delay)
                .unwrap();
            st = g;
            if st.queue.is_empty() && timed_out.timed_out() {
                return None;
            }
        }

        let now = Instant::now();

        if st.queue.len() == 1 && now.duration_since(st.last_flush) >= policy.min_interval {
            let frame = st.queue.pop_front().unwrap();
            let dropped_before = std::mem::take(&mut st.dropped);
            st.last_flush = Instant::now();
            return Some(FrameBatch {
                dropped_before,
                frames: vec![frame],
            });
        }

        let mut frames: Vec<TransportFrame> = st.queue.drain(..).collect();
        let mut bytes: usize = frames.iter().map(|f| f.payload.len()).sum();
        let deadline = Instant::now() + policy.max_delay;
        loop {
            if frames.len() >= policy.max_frames || bytes >= policy.max_bytes {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (g, _) = self.shared.cond.wait_timeout(st, remaining).unwrap();
            st = g;
            while let Some(f) = st.queue.pop_front() {
                bytes += f.payload.len();
                frames.push(f);
            }
            if Instant::now() >= deadline {
                break;
            }
        }

        let dropped_before = std::mem::take(&mut st.dropped);
        st.last_flush = Instant::now();
        Some(FrameBatch {
            dropped_before,
            frames,
        })
    }
}

pub struct EventBus {
    global_session_counter: AtomicU64,
    channels: Mutex<HashMap<ChannelId, Arc<ChannelCounters>>>,
    subscribers: Mutex<Vec<Weak<SubscriberShared>>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            global_session_counter: AtomicU64::new(0),
            channels: Mutex::new(HashMap::new()),
            subscribers: Mutex::new(Vec::new()),
        }
    }

    /// Start a new logical session for a specific channel; resets that channel's `seq` to 0.
    pub fn start_session(&self, channel_id: &str) -> SessionId {
        let id = self.global_session_counter.fetch_add(1, Ordering::SeqCst) + 1;
        let mut map = self.channels.lock().unwrap();
        let entry = map
            .entry(channel_id.to_string())
            .or_insert_with(|| Arc::new(ChannelCounters::new(id)));
        entry.reset_session(id);
        id
    }

    pub fn current_session(&self, channel_id: &str) -> SessionId {
        self.channels
            .lock()
            .unwrap()
            .get(channel_id)
            .map(|c| c.current_session())
            .unwrap_or(0)
    }

    /// Allocate a stamped `TransportFrame` for `channel_id`.
    pub fn alloc_frame(
        &self,
        channel_id: &str,
        dir: Direction,
        payload: impl Into<Bytes>,
        meta: TransportMeta,
    ) -> TransportFrame {
        let counters = {
            let mut map = self.channels.lock().unwrap();
            Arc::clone(
                map.entry(channel_id.to_string())
                    .or_insert_with(|| {
                        let sid = self.global_session_counter.fetch_add(1, Ordering::SeqCst) + 1;
                        Arc::new(ChannelCounters::new(sid))
                    }),
            )
        };
        let (session, seq) = counters.next_identity();

        TransportFrame {
            channel_id: channel_id.to_string(),
            session,
            seq,
            dir,
            t_mono_ns: mono_now_ns(),
            t_wall: Utc::now(),
            payload: payload.into(),
            meta,
        }
    }

    /// Fan out to all live matching subscribers without blocking on I/O.
    pub fn publish(&self, frame: &TransportFrame) {
        let mut subs = self.subscribers.lock().unwrap();
        subs.retain(|weak| {
            if let Some(shared) = weak.upgrade() {
                if shared.filter.matches(&frame.channel_id) {
                    let mut st = shared.state.lock().unwrap();
                    if st.queue.len() >= shared.queue_frames {
                        st.queue.pop_front();
                        st.dropped += 1;
                    }
                    st.queue.push_back(frame.clone());
                    drop(st);
                    shared.cond.notify_one();
                }
                true
            } else {
                false
            }
        });
    }

    pub fn subscribe(&self, filter: ChannelFilter, policy: BatchPolicy) -> Subscription {
        let queue_frames = policy.queue_frames.max(1);
        let shared = Arc::new(SubscriberShared {
            filter,
            state: Mutex::new(SubscriberState {
                queue: VecDeque::new(),
                dropped: 0,
                last_flush: Instant::now() - policy.min_interval,
            }),
            cond: Condvar::new(),
            queue_frames,
        });
        self.subscribers.lock().unwrap().push(Arc::downgrade(&shared));
        Subscription { shared, policy }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Seq;

    fn fast_policy() -> BatchPolicy {
        BatchPolicy {
            max_delay: Duration::from_millis(5),
            min_interval: Duration::from_millis(2),
            max_bytes: 1024,
            max_frames: 4,
            queue_frames: 3,
        }
    }

    #[test]
    fn multi_channel_sequences_are_independent_and_filterable() {
        let bus = EventBus::new();
        let s_uart = bus.start_session("uart:COM3");
        let s_can = bus.start_session("can:can0");
        assert_ne!(s_uart, s_can);

        let sub_all = bus.subscribe(ChannelFilter::All, fast_policy());
        let sub_can = bus.subscribe(ChannelFilter::Only("can:can0".into()), fast_policy());

        let f1 = bus.alloc_frame(
            "uart:COM3",
            Direction::Rx,
            Bytes::from_static(b"AT\r\n"),
            TransportMeta::Uart { baud_rate: 115200 },
        );
        let f2 = bus.alloc_frame(
            "can:can0",
            Direction::Rx,
            Bytes::from_static(&[0x01, 0x02]),
            TransportMeta::Can {
                id: 0x123,
                extended: false,
                is_fd: false,
                brs: false,
                dlc: 2,
            },
        );
        assert_eq!(f1.seq, 1);
        assert_eq!(f2.seq, 1);

        bus.publish(&f1);
        bus.publish(&f2);

        let all_batch = sub_all.recv_batch().unwrap();
        assert_eq!(all_batch.frames.len(), 2);

        let can_batch = sub_can.recv_batch().unwrap();
        assert_eq!(can_batch.frames.len(), 1);
        assert_eq!(can_batch.frames[0].channel_id, "can:can0");
    }

    #[test]
    fn slow_subscriber_drops_oldest_and_reports_gap() {
        let bus = EventBus::new();
        bus.start_session("uart:COM3");
        let sub = bus.subscribe(ChannelFilter::All, fast_policy()); // queue_frames = 3

        for i in 0..5u8 {
            let f = bus.alloc_frame(
                "uart:COM3",
                Direction::Rx,
                Bytes::from(vec![i]),
                TransportMeta::Uart { baud_rate: 115200 },
            );
            bus.publish(&f);
        }

        let batch = sub.recv_batch().unwrap();
        assert_eq!(batch.dropped_before, 2);
        let seqs: Vec<Seq> = batch.frames.iter().map(|f| f.seq).collect();
        assert_eq!(seqs, vec![3, 4, 5]);
    }
}
