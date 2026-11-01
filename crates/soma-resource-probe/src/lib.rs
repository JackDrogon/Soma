//! The internal resource probe: Soma's own diagnostic recorder for control, pane-pipe and shutdown scenarios.
//! Probe builds (`--cfg soma_internal_resource_probe`) record; ordinary builds compile an empty twin.

// Only the recording build reads the census; the ordinary twin needs nothing from the runtime.

pub mod recorder;
