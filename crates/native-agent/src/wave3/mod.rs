//! Wave 3 strategic native policies (lane 3B).
//!
//! Everything here is a pure, deterministic function of the 0.9 INIT frame, the chronological
//! lawful OBSERVATION frames and the policy's own earlier plans. No clock, randomness, network,
//! environment, file or Scenario-seed input is read at decision time. The code is written so it can
//! be included as a module from the `native-policy` executable and from the integration tests;
//! paths inside it are therefore `self::`/`super::` only.
#![allow(dead_code)]

pub mod agent;
pub mod amm;
pub mod book;
pub mod config;
pub mod dispatch;
pub mod learning;
pub mod merchant;
pub mod obs;
pub mod policies;
pub mod rules;
pub mod sha256;
