//! Parser for the validator and peer information exposed by stellar-core.
//!
//! The HTTP endpoint has changed field names between stellar-core releases, so
//! this parser accepts the stable concepts (node id, status, and peer id) while
//! tolerating the common `nodeID`/`node_id` and `publicKey`/`public_key` forms.
//! The dashboard consumes the resulting topology over its WebSocket transport.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Validator {
    pub id: String,
    pub status: String,
    #[serde(default = "default_health")]
    pub health: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerLink {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidatorTopology {
    pub validators: Vec<Validator>,
    pub links: Vec<PeerLink>,
}

fn default_health() -> f32 { 1.0 }

/// Parse a stellar-core SCP/peer response into the dashboard topology model.
pub fn parse_scp_topology(payload: &str) -> Result<ValidatorTopology, serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(payload)?;
    let entries = value
        .get("validators")
        .or_else(|| value.get("peers"))
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut validators = Vec::new();
    let mut links = Vec::new();
    for entry in entries {
        let id = string_field(&entry, &["id", "nodeID", "node_id", "publicKey", "public_key"]);
        let Some(id) = id else { continue };
        let status = string_field(&entry, &["status", "state", "health"])
            .unwrap_or_else(|| "unknown".to_string());
        let health = entry.get("health").and_then(serde_json::Value::as_f64)
            .map(|value| value.clamp(0.0, 1.0) as f32).unwrap_or(1.0);
        validators.push(Validator { id: id.clone(), status, health });
        if let Some(peers) = entry.get("peers").and_then(serde_json::Value::as_array) {
            for peer in peers {
                if let Some(to) = peer.as_str().map(ToOwned::to_owned)
                    .or_else(|| string_field(peer, &["id", "nodeID", "node_id", "publicKey", "public_key"])) {
                    links.push(PeerLink { from: id.clone(), to });
                }
            }
        }
    }
    Ok(ValidatorTopology { validators, links })
}

fn string_field(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| value.get(*key).and_then(serde_json::Value::as_str).map(ToOwned::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_current_and_legacy_node_id_fields() {
        let topology = parse_scp_topology(r#"{"validators":[{"nodeID":"A","status":"synced","peers":["B"]},{"node_id":"B","state":"partitioned"}]}"#).unwrap();
        assert_eq!(topology.validators.len(), 2);
        assert_eq!(topology.validators[0].id, "A");
        assert_eq!(topology.validators[1].status, "partitioned");
        assert_eq!(topology.links, vec![PeerLink { from: "A".into(), to: "B".into() }]);
    }

    #[test]
    fn accepts_peer_list_and_clamps_health() {
        let topology = parse_scp_topology(r#"{"peers":[{"publicKey":"A","health":2.0},{"public_key":"B","health":-1.0}]}"#).unwrap();
        assert_eq!(topology.validators[0].health, 1.0);
        assert_eq!(topology.validators[1].health, 0.0);
    }

    #[test]
    fn ignores_entries_without_identity() {
        let topology = parse_scp_topology(r#"{"validators":[{"status":"synced"}]}"#).unwrap();
        assert!(topology.validators.is_empty());
    }
}
