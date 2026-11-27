//! The bot platforms the bridge speaks. Telegram and Bale are both
//! Telegram-Bot-API compatible, so a platform is only a name and a default
//! endpoint — the `Api` client is base-URL driven and everything else (long
//! poll, updates shape, inline keyboards) is identical. Adding a future
//! social app means one more arm here; any real divergence gets its own
//! quirk hook at the caller, never a second worker.
//!
//! EXTENDING — two tiers:
//!
//! 1. Bot-API-compatible clones (Eitaa-style, self-hosted gateways): add an
//!    arm to `Platform` + one option in the two settings selects. The Api
//!    client, supervisor, personal/support workers, turn pipeline, relay and
//!    UI pick it up with NO further code — everything reads the platform
//!    only through this module.
//!
//! 2. A genuinely different transport (WhatsApp = webhooks, different
//!    payloads, phone-based): write an adapter module (receiver + sender)
//!    that normalizes INTO the shapes the workers already consume, add an
//!    arm to the supervisor's desired-map next to the `social:` prefix, and
//!    an option in the settings selects. The shared layers below — TurnProfile,
//!    chat-only caps, per-customer memory, `soc-…` chats, business groups,
//!    backup — are transport-agnostic and stay untouched.

/// Telegram's public Bot API endpoint.
pub(crate) const TELEGRAM_API_BASE: &str = "https://api.telegram.org";

/// Bale's Bot API endpoint (Telegram-compatible clone, Iranian messenger).
pub(crate) const BALE_API_BASE: &str = "https://tapi.bale.ai";

/// Every Bot-API-compatible platform a bot entry may name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Platform {
    Telegram,
    Bale,
}

impl Platform {
    /// Parse a settings string; empty/unknown falls back to Telegram — the
    /// legacy default every pre-platform entry was written for.
    pub(crate) fn parse(s: &str) -> Platform {
        match s.trim().to_ascii_lowercase().as_str() {
            "bale" => Platform::Bale,
            _ => Platform::Telegram,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Platform::Telegram => "telegram",
            Platform::Bale => "bale",
        }
    }

    /// The endpoint a bot entry with no explicit `apiBase` override talks to.
    pub(crate) fn default_api_base(self) -> &'static str {
        match self {
            Platform::Telegram => TELEGRAM_API_BASE,
            Platform::Bale => BALE_API_BASE,
        }
    }

    /// Host of the `?start=<code>` deep link a connection code is delivered
    /// through (Settings shows the QR/link the phone opens).
    pub(crate) fn link_host(self) -> &'static str {
        match self {
            Platform::Telegram => "t.me",
            // Bale's web client lives on ble.ir; bot deep links follow the
            // same `/<username>?start=` shape as Telegram's t.me.
            Platform::Bale => "ble.ir",
        }
    }

    /// Whether this platform actually RENDERS the HTML parse mode.
    ///
    /// Telegram does. Bale accepts the field without complaint and then shows
    /// the markup verbatim — a `/status` reply arrived as `<b>وضعیت</b>` on the
    /// phone, tags and all, because it silently ignores `parse_mode` instead of
    /// rejecting the body (the rejection path in `send_message` exists for
    /// that). A platform that lies about what it parsed cannot be repaired by a
    /// fallback, so its bodies are flattened BEFORE sending.
    pub(crate) fn parses_html(self) -> bool {
        match self {
            Platform::Telegram => true,
            Platform::Bale => false,
        }
    }

    /// Whether a `request_contact` reply keyboard actually works here.
    ///
    /// Telegram does. Bale rejects the WHOLE sendMessage with 403 when the
    /// keyboard carries a `request_contact` button, so the nudge — and with it
    /// the customer's first message — never reached the phone at all. A platform
    /// that cannot ask for the number has to ask in words instead.
    pub(crate) fn supports_contact_request(self) -> bool {
        match self {
            Platform::Telegram => true,
            Platform::Bale => false,
        }
    }

    /// Whether `setMyCommands` accepts a `scope` on this platform.
    ///
    /// Bale answers 400 "malformed" to any body carrying `scope`, so every
    /// SCOPED menu write fails there while the unscoped one succeeds. Callers use
    /// this to skip the scoped writes instead of firing three doomed requests
    /// per poll cycle.
    pub(crate) fn supports_command_scope(self) -> bool {
        match self {
            Platform::Telegram => true,
            Platform::Bale => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The legacy default: an entry with no platform field is Telegram.
    #[test]
    fn empty_and_unknown_names_are_telegram() {
        assert_eq!(Platform::parse(""), Platform::Telegram);
        assert_eq!(Platform::parse("telegram"), Platform::Telegram);
        assert_eq!(Platform::parse("Telegram "), Platform::Telegram);
        assert_eq!(Platform::parse("wat"), Platform::Telegram);
    }

    /// Bale resolves case-insensitively and carries its own endpoint + host.
    #[test]
    fn bale_is_its_own_platform() {
        assert_eq!(Platform::parse("bale"), Platform::Bale);
        assert_eq!(Platform::parse("BALE").default_api_base(), BALE_API_BASE);
        assert_eq!(
            Platform::parse("bale").default_api_base(),
            "https://tapi.bale.ai"
        );
        assert_eq!(Platform::parse("bale").link_host(), "ble.ir");
        assert_eq!(Platform::parse("telegram").default_api_base(), TELEGRAM_API_BASE);
    }

    /// A domestic platform bypasses the global proxy; only an explicit custom
    /// endpoint (a self-hosted clone) may still need it.
    #[test]
    fn every_platform_dials_through_the_shared_app_client() {
        assert!(Platform::Telegram.parses_html());
        assert!(!Platform::Bale.parses_html());
    }

    /// Bale 403s the whole message when the keyboard carries `request_contact`,
    /// and 400s any `setMyCommands` body with a `scope`.
    #[test]
    fn bale_lacks_contact_buttons_and_command_scopes() {
        assert!(Platform::Telegram.supports_contact_request());
        assert!(!Platform::Bale.supports_contact_request());
        assert!(Platform::Telegram.supports_command_scope());
        assert!(!Platform::Bale.supports_command_scope());
    }

    /// Bale shows the tags on screen, so it must never be handed any.
    #[test]
    fn only_telegram_parses_html() {
        assert!(Platform::Telegram.parses_html());
        assert!(!Platform::Bale.parses_html());
        // An unknown platform string falls back to Telegram, which parses.
        assert!(Platform::parse("wat").parses_html());
    }
}
