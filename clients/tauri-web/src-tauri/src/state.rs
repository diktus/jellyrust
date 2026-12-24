use jellyrust_client::JellyRustClient;
use tokio::sync::Mutex;

#[derive(Default)]
pub struct TauriSessionState {
    pub client: Mutex<Option<JellyRustClient>>,
}
