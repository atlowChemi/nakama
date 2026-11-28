//! Types that cross a process boundary in Nakama.
//!
//! Every producer (hook helper, OpenCode plugin, MCP server) and consumer (backend, UI) builds on
//! these types; JSON Schema and TypeScript are generated from them. See
//! `docs/prd/02-schema-and-wire-contract.md`.
