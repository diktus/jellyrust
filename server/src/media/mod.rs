pub mod artwork;
pub mod probe;
pub mod stream;
pub mod subtitle;
#[cfg(feature = "transcoding")]
pub mod transcode;

use std::process::Command;

pub fn check_binary_available(bin: &str) -> bool {
    Command::new(bin)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
