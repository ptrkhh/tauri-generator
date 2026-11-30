//! Packaging core: turns generator inputs into specialized Windows apps
//! and, from G3, Android APKs.
#![forbid(unsafe_code)]

pub mod android;
mod error;
pub mod generate;
pub mod pe;
pub mod spec;

pub use android::{AndroidState, Floor, MAX_VERSION_CODE};
pub use error::PackError;
pub use generate::{
    apk_floor, generate, Android, ApkOutput, Generated, Output, Replaced, Templates,
};
pub use pe::{inspect, machine_of, specialize_raw, Arch, Inspection};
pub use spec::{build_spec, check_icon, derive_slug, AppInput};
