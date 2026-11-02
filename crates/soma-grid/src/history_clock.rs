/// Role-local time facts sampled immediately before a history operation.
/// The server turn's time is stable during the operation; do not retain this value across turns.
#[derive(Clone, Copy)]
pub struct HistoryClock {
    /// Epoch seconds sampled at the start of the server turn; zero means no recorded time.
    pub current_time: i64,
    /// Epoch seconds at role startup, used as the origin for stored line times.
    pub start_time_seconds: i64,
}
