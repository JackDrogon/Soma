/// The result published by the role's job pass, after the job's stream and child have both ended or it was closed.
#[derive(Debug, Eq, PartialEq)]
pub enum JobOutcome {
    /// Normal completion transfers the output not already consumed by the job's owner.
    Finished {
        /// Unread output, preserving the child's raw bytes.
        output: Vec<u8>,
        /// Raw `waitpid()` status, not an exit code.
        status: i32,
    },
    /// The job was closed before its completion report was applied.
    Cancelled,
}
