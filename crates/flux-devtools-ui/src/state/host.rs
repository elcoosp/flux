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
/// When the wire carries the server-assigned per-connection `host_id`
/// (ADR-0062, FLUX-061), the id takes precedence: two hosts reporting the
/// same platform+device identity (two identical simulators) stay distinct
/// sessions, keyed by connection. A key without an id (legacy `0x12`
/// announces, anonymous ingest) keeps the identity-only semantics.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostKey {
    /// Server-assigned per-connection id (`Some` on tagged announces and
    /// tagged telemetry, ADR-0062); `None` for legacy identity-only keys.
    pub id: Option<u32>,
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
            id: None,
            platform: host.platform.to_ascii_lowercase(),
            device: host.device.clone(),
        }
    }

    /// Builds the key for a server-tagged connection (ADR-0062): the id
    /// disambiguates connections that report identical identities.
    #[must_use]
    pub fn from_tagged(host_id: u32, host: &HostInfo) -> Self {
        Self {
            id: Some(host_id),
            platform: host.platform.to_ascii_lowercase(),
            device: host.device.clone(),
        }
    }

    /// The synthetic key for telemetry that arrived before its host's
    /// announce (ADR-0062): keyed by the connection id alone, identity
    /// unknown until the tagged announce lands.
    #[must_use]
    pub fn unknown_connection(host_id: u32) -> Self {
        Self {
            id: Some(host_id),
            platform: String::new(),
            device: String::new(),
        }
    }

    /// The synthetic key used before any host has announced (single-connection
    /// legacy mode). Keeps the public `timeline_len`/`vm_state` API stable when
    /// no `HostAnnounce` has arrived yet.
    #[must_use]
    pub fn anonymous() -> Self {
        Self {
            id: None,
            platform: String::new(),
            device: String::new(),
        }
    }

    /// Human-readable label for the host-picker UI. Anonymous hosts render as
    /// `anonymous`; device-only or platform-only hosts degrade gracefully;
    /// tagged connections carry their `#id` so identical identities stay
    /// distinguishable (ADR-0062).
    #[must_use]
    pub fn label(&self) -> String {
        if self.platform.is_empty() && self.device.is_empty() {
            return match self.id {
                Some(id) => format!("host #{id}"),
                None => "anonymous".to_owned(),
            };
        }
        let base = match (self.device.is_empty(), self.platform.is_empty()) {
            (false, false) => format!("{} ({})", self.device, self.platform),
            (false, true) => self.device.clone(),
            (true, false) => self.platform.clone(),
            (true, true) => "anonymous".to_owned(),
        };
        match self.id {
            Some(id) => format!("{base} #{id}"),
            None => base,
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
        self.insert_session(&key, &host);
        *self.host.write() = Some(host);
        *self.active.write() = Some(key);
    }

    /// Records a server-tagged host identity (ADR-0062, FLUX-061): the
    /// server-assigned `host_id` disambiguates connections reporting the same
    /// platform+device identity, so each gets its own session and tagged
    /// telemetry can route to it via [`DevToolsState::handle_telemetry_for`].
    pub fn set_host_tagged(&self, host_id: u32, host: HostInfo) {
        let key = HostKey::from_tagged(host_id, &host);
        self.host_ids.write().insert(host_id, key.clone());
        self.insert_session(&key, &host);
        *self.host.write() = Some(host);
        *self.active.write() = Some(key);
    }

    /// Inserts or refreshes `key`'s session (most-recently-seen promotion)
    /// and evicts the oldest non-active session when `MAX_SESSIONS` is
    /// exceeded. The insertion core shared by [`DevToolsState::set_host`]
    /// and [`DevToolsState::set_host_tagged`].
    fn insert_session(&self, key: &HostKey, host: &HostInfo) {
        let mut sessions = self.sessions.write();
        let mut order = self.session_order.write();
        // Promote `key` to most-recently-seen (idempotent: an existing
        // session is refreshed, not duplicated).
        order.retain(|k| k != key);
        order.push_back(key.clone());
        sessions
            .entry(key.clone())
            .or_insert_with(|| DeviceSession::new(host.clone()));
        // Evict oldest non-active sessions until within the cap. The active
        // session is the one being inserted, so never evict it — eviction
        // walks from the front (oldest) and skips it.
        while order.len() > MAX_SESSIONS {
            let Some(oldest) = order.front().cloned() else {
                break;
            };
            if oldest == *key {
                // Only the active session remains over the cap — stop.
                break;
            }
            order.pop_front();
            sessions.remove(&oldest);
        }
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
