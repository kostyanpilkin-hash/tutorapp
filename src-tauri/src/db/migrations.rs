//! The schema moved to the `tutor-schema` crate so the sync infrastructure
//! can build the same database outside the desktop shell. This re-export
//! keeps every call site untouched.

pub use tutor_schema::run;
