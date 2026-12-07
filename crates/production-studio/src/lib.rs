//! Production Studio: game-neutral, hash-bound human review of generated content candidates
//! (docs/PRODUCTION_STUDIO.md, ADR 0020).
//!
//! Producers (tools, agents) upload bytes by digest and submit a [`manifest::Manifest`];
//! authenticated human reviewers claim, comment and decide; producers read the feedback, revise
//! and record integration of exactly the approved revision. The service knows no game's rules
//! and has no write path into any game: it stores digests, bytes and decisions.
#![forbid(unsafe_code)]
pub mod auth;
pub mod github;
pub mod limit;
pub mod manifest;
pub mod review;
pub mod server;
pub mod session;
pub mod studio;
