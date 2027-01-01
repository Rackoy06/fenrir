//! Remembers the sign-in in browsers, so an app opened from a home screen
//! does not ask for the password every time. The desktop client does not yet.

use fenrir_domain::api::Session;

#[cfg(target_arch = "wasm32")]
const KEY: &str = "fenrir.session";

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

pub fn load() -> Option<Session> {
    #[cfg(target_arch = "wasm32")]
    return serde_json::from_str(&storage()?.get_item(KEY).ok()??).ok();
    #[cfg(not(target_arch = "wasm32"))]
    None
}

pub fn save(_session: Option<&Session>) {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = storage() {
        // Failure (private browsing) only means signing in again next time.
        let _ = match _session.and_then(|s| serde_json::to_string(s).ok()) {
            Some(json) => storage.set_item(KEY, &json),
            None => storage.remove_item(KEY),
        };
    }
}

/// Small per-browser choices, such as sort order.
pub fn load_choice(_name: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    return storage()?.get_item(&format!("fenrir.{_name}")).ok()?;
    #[cfg(not(target_arch = "wasm32"))]
    None
}

pub fn save_choice(_name: &str, _value: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = storage() {
        let _ = storage.set_item(&format!("fenrir.{_name}"), _value);
    }
}
