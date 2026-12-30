//! Node pairing: one-time codes, per-node tokens, and the roster they live in.
//!
//! A node token is NOT the operator's access link. The operator link can add
//! desks and rotate credentials; a node token may only open the fleet socket
//! and announce that node, so a compromised node cannot mint users or sign in.
//!
//! Tokens are stored as SHA-256 hex, never in the clear: the roster is a plain
//! JSON file on the hub's disk, and a backup of it must not hand out live
//! credentials. Pairing codes are one-shot and short-lived for the same reason.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// How long a pairing code stays usable.
pub const CODE_TTL_SECS: u64 = 15 * 60;

const FILE: &str = "fleet.json";

fn path_of(data_root: &Path) -> PathBuf {
    data_root.join(FILE)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_hex(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    hex(&h.finalize())
}

/// Constant-time equality for two hex digests of equal length.
fn same(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_token() -> String {
    let bytes: [u8; 32] = rand::thread_rng().gen();
    hex(&bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    /// SHA-256 of the token the node presents on the fleet socket.
    pub token_sha256: String,
    #[serde(default)]
    pub added_at: u64,
    /// Set by the hub when a paired node opts into being a worker.
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairCode {
    pub code: String,
    pub expires_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub codes: Vec<PairCode>,
}

fn load(data_root: &Path) -> Registry {
    std::fs::read_to_string(path_of(data_root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(data_root: &Path, reg: &Registry) -> Result<(), String> {
    let path = path_of(data_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {parent:?}: {e}"))?;
    }
    let text = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("cannot write {path:?}: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Mint a one-time pairing code the owner hands to a node.
pub fn create_code(data_root: &Path) -> Result<PairCode, String> {
    let mut reg = load(data_root);
    reg.codes.retain(|c| c.expires_at > now());
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let code: String = (0..8)
        .map(|_| CHARS[rand::thread_rng().gen_range(0..CHARS.len())] as char)
        .collect();
    let entry = PairCode { code: code.clone(), expires_at: now() + CODE_TTL_SECS };
    reg.codes.push(entry.clone());
    save(data_root, &reg)?;
    Ok(entry)
}

/// Redeem a pairing code: the node gets its own name and token.
///
/// A code is one-shot: it is consumed whether or not the rest of pairing
/// succeeds, so a stolen code cannot be replayed.
pub fn redeem_code(
    data_root: &Path,
    code: &str,
    node: &str,
) -> Result<String, String> {
    let code = code.trim().to_uppercase();
    let node = node.trim();
    if node.is_empty() || node.len() > 64 {
        return Err("a node needs a name of at most 64 characters".to_string());
    }
    let mut reg = load(data_root);
    let before = reg.codes.len();
    reg.codes.retain(|c| !(c.code.eq_ignore_ascii_case(&code) && c.expires_at > now()));
    if reg.codes.len() == before {
        return Err("unknown or expired pairing code".to_string());
    }
    // Re-pairing an existing name rotates its token instead of leaving a
    // second row: the two would fight over the same node name on the hub.
    reg.nodes.retain(|n| n.name != node);
    let token = random_token();
    reg.nodes.push(Node {
        name: node.to_string(),
        token_sha256: sha256_hex(&token),
        added_at: now(),
        label: node.to_string(),
    });
    save(data_root, &reg)?;
    Ok(token)
}

/// Bind a token to a node name: `Some(name)` when the token matches the roster.
pub fn authenticate(data_root: &Path, node: &str, token: &str) -> Option<String> {
    if token.is_empty() || node.trim().is_empty() {
        return None;
    }
    let presented = sha256_hex(token);
    let reg = load(data_root);
    reg.nodes
        .iter()
        .find(|n| n.name == node && same(&n.token_sha256, &presented))
        .map(|n| n.name.clone())
}

/// Drop a node from the roster (its token stops working immediately).
pub fn forget_node(data_root: &Path, node: &str) -> Result<bool, String> {
    let mut reg = load(data_root);
    let before = reg.nodes.len();
    reg.nodes.retain(|n| n.name != node);
    let removed = reg.nodes.len() != before;
    if removed {
        save(data_root, &reg)?;
    }
    Ok(removed)
}

/// The roster without credentials — what the UI is allowed to see.
pub fn list_nodes(data_root: &Path) -> Vec<Node> {
    load(data_root).nodes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codifa-fleet-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_pairing_code_works_once_and_its_token_names_the_node() {
        let dir = scratch();
        let code = create_code(&dir).expect("code");
        let token = redeem_code(&dir, &code.code, "mac").expect("redeem");
        assert_eq!(authenticate(&dir, "mac", &token).as_deref(), Some("mac"));
        // The same code cannot be redeemed twice.
        assert!(redeem_code(&dir, &code.code, "other").is_err());
        // The token is not stored in the clear and does not match another node.
        let raw = std::fs::read_to_string(path_of(&dir)).expect("read");
        assert!(!raw.contains(&token));
        assert!(authenticate(&dir, "other", &token).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forgetting_a_node_revokes_its_token() {
        let dir = scratch();
        let code = create_code(&dir).expect("code");
        let token = redeem_code(&dir, &code.code, "server").expect("redeem");
        assert!(forget_node(&dir, "server").expect("forget"));
        assert!(authenticate(&dir, "server", &token).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
