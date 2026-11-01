use std::io::{self, Write};

/// Writes raw chunks to the process standard output under one stream lock.
pub fn write_stdout(chunks: &[&[u8]]) {
    write_chunks(io::stdout().lock(), chunks);
}

/// Preserves an explicit standard-output flush point.
pub fn flush_stdout() {
    let _ = io::stdout().flush();
}

/// Writes raw chunks to the process standard error under one stream lock.
pub fn write_stderr(chunks: &[&[u8]]) {
    write_chunks(io::stderr().lock(), chunks);
}

/// Writes chunks in order, stopping at the first stream error under the callers' best-effort policy.
fn write_chunks(mut output: impl Write, chunks: &[&[u8]]) {
    // The replaced C callers ignored stream errors; keep their best-effort policy.
    for chunk in chunks {
        if output
            .write_all(chunk)
            .is_err()
        {
            break;
        }
    }
}
