//! Conversation items and the stream's commands and events. They cross into the webview, so they
//! live in `nakama_schema::transcript`, where they get their TypeScript; this module names them for
//! the reader.

pub use nakama_schema::transcript::*;
