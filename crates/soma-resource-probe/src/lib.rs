//! Internal resource diagnostics: lifetime witnesses and the recorder for control, pane-pipe and shutdown scenarios.
//! Probe builds (`--cfg soma_internal_resource_probe`) count and record; ordinary builds retain zero-cost twins.

/// Native resource accounting for the internal diagnostic probe.
#[cfg(soma_internal_resource_probe)]
pub mod census;
pub mod recorder;
pub mod witness;

#[cfg(test)]
mod test_fixtures;
