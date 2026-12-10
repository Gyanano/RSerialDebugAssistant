//! Pluggable data-plane stages: Framing, Checksums, and Protocol Codecs.

pub mod checksum;
pub mod codec;
pub mod framing;

pub use checksum::{append_checksum, calculate_checksum, ChecksumConfig, ChecksumType};
pub use codec::{Codec, JsonLinesCodec, SymbolTable};
pub use framing::{
    FrameDelimiter, FrameSegmentationConfig, FrameSegmentationMode, FrameSegmenter, Framer,
    PassThroughFramer, DEFAULT_MAX_FRAME_BYTES,
};
