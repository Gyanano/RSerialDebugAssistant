//! Pluggable data-plane stages: Framing, Checksums, Protocol Codecs, and Recording/Blackbox Sinks.

pub mod binary_codec;
pub mod checksum;
pub mod codec;
pub mod framing;
pub mod sink;

pub use binary_codec::{BinaryFieldSpec, BinaryFieldType, BinaryFrameCodec, BinaryFrameSchema};

pub use checksum::{append_checksum, calculate_checksum, ChecksumConfig, ChecksumType};
pub use codec::{Codec, JsonLinesCodec, SymbolTable};
pub use framing::{
    FrameDelimiter, FrameSegmentationConfig, FrameSegmentationMode, FrameSegmenter, Framer,
    PassThroughFramer, DEFAULT_MAX_FRAME_BYTES,
};
pub use sink::{BlackboxRecord, BlackboxRingSink, BlackboxSnapshot, FrameSink, RawFileSink, TextFileSink};
