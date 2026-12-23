//! milkcloud: wire protocol, authentication and RLE frame codec for MILKOS Cloud (beta).
//! Uses only the Rust standard library and the MILKOS SHA-1 implementation.

pub mod proto;
pub mod rle;

pub use proto::{
    auth_digest, encode_message, read_msg, verify_digest, write_msg, Hello, Message, Welcome,
    MAX_NAME, MAX_PAYLOAD, NONCE_LEN, PROTOCOL_VERSION,
};
pub use rle::{decode_frame, encode_frame, Frame, Run};
