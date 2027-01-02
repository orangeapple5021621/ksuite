//! Scanners as SANE has them, and pictures without Windows.

pub mod picture;
pub mod scanner;

/// Before a thread does anything with either.
pub fn begin() {}
