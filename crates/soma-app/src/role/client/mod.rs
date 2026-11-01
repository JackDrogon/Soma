#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

pub(crate) mod client_role;
pub(crate) mod server_lock;
