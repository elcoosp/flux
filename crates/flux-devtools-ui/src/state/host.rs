//! Host identity + the multi-device session map (FLUX-061) for
//! [`DevToolsState`](super::DevToolsState): the FLUX-088 slice-15 split of the
//! former 1160-line `state.rs`. This module owns who is connected, how the
//! `HostAnnounce` identity is keyed, and the `MAX_SESSIONS` eviction policy
//! that keeps a long DevTools session bounded.

use super::{DevToolsState, DeviceSession};

/// Maximum number of simultaneously-retained host sessions. Each
/// `HostAnnounce` creates or refreshes a session; without a cap a client
/// cycling through distinct identities would grow the map (and each
/// session's 10k-event timeline) without bound. The eviction policy drops the
/// oldest non-active session when the cap is exceeded — a developer rarely
/// inspects more than a handful of devices at once, and the picker would not
/// usefully render more.
const MAX_SESSIONS: usize = 16;

/// Identity of the host device currently streaming telemetry, learned from the
/// dev server's `HostAnnounce` frame (which the server derives from the host's
/// `Hello` handshake). Lets the DevTools UI show *which* device is being
/// inspected (e.g. an iOS Simulator vs an Android phone).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInfo {
    /// Host platform, e.g. `"ios"` or `"android"`.
    pub platform: String,
    /// Device model string (e.g. `iPhone17,1` / `UIDevice.model`).
    pub device: String,
    /// Capabilities the host advertised at handshake (`(name, version, features)`).
    pub capabilities: Vec<(String, u32, Vec<String>)>,
}

impl HostInfo {
    /// A short, human-readable label for the host, e.g. `iOS · iPhone17,1`.
    #[must_use]
    pub fn label(&self) -> String {
        let lowered = self.platform.to_ascii_lowercase();
        let platform = match lowered.as_str() {
            "ios" => "iOS",
            "android" => "Android",
            other => other,
        };
        format!("{platform} · {}", self.device)
    }
}

/// A stable key identifying one connected host within the DevTools session map.
///
/// Derived from the `HostAnnounce` identity (platform + device): a given
/// physical device announces the same key on every reconnect, so its session
/// survives reconnects. When the wire protocol gains a stable per-host id
/// (ADR-0039 extension), that id should take precedence here.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostKey {
    /// Lowercased platform, e.g. `ios` / `android`.
    pub platform: String,
    /// Device model string.
    pub device: String,
}

impl HostKey {
    /// Builds a key from a [`HostInfo`], normalizing the platform to lowercase.
    #[must_use]
    pub fn from_host(host: &HostInfo) -> Self {
        Self {
            platform: host.platform.to_ascii_lowercase(),
            device: host.device.clone(),
        }
    }

    /// The synthetic key used before any host has announced (single-connection
    /// legacy mode). Keeps the public `timeline_len`/`vm_state` API stable when
    /// no `HostAnnounce` has arrived yet.
    #[must_use]
    pub fn anonymous() -> Self {
        Self {
            platform: String::new(),
            device: String::new(),
        }
    }

    /// Human-readable label for the host-picker UI. Anonymous hosts render as
    /// `anonymous`; device-only or platform-only hosts degrade gracefully.
    #[must_use]
    pub fn label(&self) -> String {
        if self.platform.is_empty() && self.device.is_empty() {
            return "anonymous".to_owned();
        }
        match (self.device.is_empty(), self.platform.is_empty()) {
            (false, false) => format!("{} ({})", self.device, self.platform),
            (false, true) => self.device.clone(),
            (true, false) => self.platform.clone(),
            (true, true) => "anonymous".to_owned(),
        }
    }
}

impl DevToolsState {
    /// Records the identity of the host now streaming telemetry.
    ///
    /// Inserts/updates this host's [`DeviceSession`] in the multi-device map
    /// (FLUX-061) and marks it the active session that subsequent
    /// `handle_telemetry` calls route to.
    pub fn set_host(&self, host: HostInfo) {
        let key = HostKey::from_host(&host);
        {
            let mut sessions = self.sessions.write();
            let mut order = self.session_order.write();
            // Promote `key` to most-recently-seen (idempotent: an existing
            // session is refreshed, not duplicated).
            order.retain(|k| k != &key);
            order.push_back(key.clone());
            sessions
                .entry(key.clone())
                .or_insert_with(|| DeviceSession::new(host.clone()));
            // Evict oldest non-active sessions until within the cap. The active
            // session is the one `set_host` is about to mark, so never evict
            // `key` — eviction walks from the front (oldest) and skips it.
            while order.len() > MAX_SESSIONS {
                let Some(oldest) = order.front().cloned() else {
                    break;
                };
                if oldest == key {
                    // Only the active session remains over the cap — stop.
                    break;
                }
                order.pop_front();
                sessions.remove(&oldest);
            }
        }
        *self.host.write() = Some(host);
        *self.active.write() = Some(key);
    }

    /// The key of the host that incoming telemetry currently routes to, or the
    /// [`anonymous`](HostKey::anonymous) key when no host has announced.
    #[must_use]
    pub fn active_host_key(&self) -> HostKey {
        self.active
            .read()
            .clone()
            .unwrap_or_else(HostKey::anonymous)
    }

    /// The host the views render: explicitly-selected host if the user chose
    /// one, else the most-recently-announced active host.
    #[must_use]
    pub fn effective_host_key(&self) -> HostKey {
        if let Some(k) = self.selected_host.read().clone() {
            return k;
        }
        self.active_host_key()
    }

    /// The explicitly-selected host, if any.
    #[must_use]
    pub fn selected_host_key(&self) -> Option<HostKey> {
        self.selected_host.read().clone()
    }

    /// Explicitly selects which host the views inspect.
    pub fn select_host(&self, key: HostKey) {
        *self.selected_host.write() = Some(key);
    }

    /// Clears the explicit selection; views fall back to the active host.
    pub fn clear_host_selection(&self) {
        *self.selected_host.write() = None;
    }

    /// Every host currently known to the state, in deterministic order.
    #[must_use]
    pub fn host_keys(&self) -> Vec<HostKey> {
        self.sessions.read().keys().cloned().collect()
    }

    /// A snapshot of one host session's reconstructed state (FLUX-061), if the
    /// key is known.
    #[must_use]
    pub fn session_state(&self, key: &HostKey) -> Option<DeviceSession> {
        self.sessions.read().get(key).cloned()
    }
}
