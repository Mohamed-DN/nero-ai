//! Proxmox VE API v2 Read-Only Cluster & Guest Telemetry Collector.
//!
//! Authenticates strictly via `PVEAPIToken=<user>@<realm>!<tokenid>=<secret>`
//! configured through `NERO_PVE_URL` and `NERO_PVE_TOKEN`. Never stores passwords
//! in code and never performs unapproved destructive VM mutations.

use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxmoxConfig {
    pub api_url: String,
    pub api_token: String,
}

impl ProxmoxConfig {
    /// Loads Proxmox VE API coordinates from `NERO_PVE_URL` and `NERO_PVE_TOKEN`.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("NERO_PVE_URL").ok()?.trim().to_string();
        let token = std::env::var("NERO_PVE_TOKEN").ok()?.trim().to_string();
        if url.is_empty() || token.is_empty() {
            return None;
        }
        Some(Self {
            api_url: url.trim_end_matches('/').to_string(),
            api_token: token,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxmoxNodeInfo {
    pub node: String,
    pub status: String,
    pub cpu_ratio: f64,
    pub max_cpu: u32,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub uptime_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxmoxGuestInfo {
    pub vmid: u32,
    pub name: String,
    pub kind: String,
    pub node: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxmoxClusterSnapshot {
    pub configured: bool,
    pub reachable: bool,
    pub api_url: Option<String>,
    pub nodes: Vec<ProxmoxNodeInfo>,
    pub guests: Vec<ProxmoxGuestInfo>,
    pub note: String,
}

/// Async read-only Proxmox VE API v2 client.
#[derive(Debug, Clone)]
pub struct ProxmoxClient {
    cfg: ProxmoxConfig,
    http: reqwest::Client,
}

impl ProxmoxClient {
    #[must_use]
    pub fn new(cfg: ProxmoxConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { cfg, http }
    }

    #[must_use]
    pub fn from_env() -> Option<Self> {
        ProxmoxConfig::from_env().map(Self::new)
    }

    /// Parses Proxmox VE `/api2/json/nodes` JSON payload.
    #[must_use]
    pub fn parse_nodes_response(val: &serde_json::Value) -> Vec<ProxmoxNodeInfo> {
        val.get("data")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        Some(ProxmoxNodeInfo {
                            node: item.get("node")?.as_str()?.to_string(),
                            status: item
                                .get("status")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("unknown")
                                .to_string(),
                            cpu_ratio: item
                                .get("cpu")
                                .and_then(serde_json::Value::as_f64)
                                .unwrap_or(0.0),
                            max_cpu: item
                                .get("maxcpu")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(0) as u32,
                            mem_used_bytes: item
                                .get("mem")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(0),
                            mem_total_bytes: item
                                .get("maxmem")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(0),
                            uptime_secs: item
                                .get("uptime")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Parses Proxmox VE `/api2/json/nodes/{node}/{qemu|lxc}` JSON payload.
    #[must_use]
    pub fn parse_guests_response(
        node: &str,
        kind: &str,
        val: &serde_json::Value,
    ) -> Vec<ProxmoxGuestInfo> {
        val.get("data")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        Some(ProxmoxGuestInfo {
                            vmid: item.get("vmid")?.as_u64()? as u32,
                            name: item
                                .get("name")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("unnamed")
                                .to_string(),
                            kind: kind.to_string(),
                            node: node.to_string(),
                            status: item
                                .get("status")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("unknown")
                                .to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Queries the Proxmox VE cluster read-only for nodes, QEMU VMs, and LXC containers.
    pub async fn fetch_cluster_snapshot(&self) -> ProxmoxClusterSnapshot {
        let auth_hdr = format!("PVEAPIToken={}", self.cfg.api_token);
        let nodes_url = format!("{}/api2/json/nodes", self.cfg.api_url);
        let resp = match self
            .http
            .get(&nodes_url)
            .header("Authorization", &auth_hdr)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                return ProxmoxClusterSnapshot {
                    configured: true,
                    reachable: false,
                    api_url: Some(self.cfg.api_url.clone()),
                    nodes: Vec::new(),
                    guests: Vec::new(),
                    note: format!("Proxmox API returned HTTP {}", r.status()),
                };
            }
            Err(e) => {
                return ProxmoxClusterSnapshot {
                    configured: true,
                    reachable: false,
                    api_url: Some(self.cfg.api_url.clone()),
                    nodes: Vec::new(),
                    guests: Vec::new(),
                    note: format!("Proxmox API unreachable: {e}"),
                };
            }
        };

        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        let nodes = Self::parse_nodes_response(&body);
        let mut guests = Vec::new();

        for n in &nodes {
            for kind in ["qemu", "lxc"] {
                let url = format!("{}/api2/json/nodes/{}/{kind}", self.cfg.api_url, n.node);
                if let Ok(r) = self
                    .http
                    .get(&url)
                    .header("Authorization", &auth_hdr)
                    .send()
                    .await
                {
                    if r.status().is_success() {
                        if let Ok(gbody) = r.json::<serde_json::Value>().await {
                            guests.extend(Self::parse_guests_response(&n.node, kind, &gbody));
                        }
                    }
                }
            }
        }

        ProxmoxClusterSnapshot {
            configured: true,
            reachable: true,
            api_url: Some(self.cfg.api_url.clone()),
            nodes,
            guests,
            note: "Connected to Proxmox VE API v2 (read-only telemetry)".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proxmox_nodes_and_guests_json_accurately() {
        let nodes_json = serde_json::json!({
            "data": [
                {
                    "node": "pve",
                    "status": "online",
                    "cpu": 0.14,
                    "maxcpu": 16,
                    "mem": 17_179_869_184_u64,
                    "maxmem": 68_719_476_736_u64,
                    "uptime": 86_400_u64
                }
            ]
        });
        let nodes = ProxmoxClient::parse_nodes_response(&nodes_json);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].node, "pve");
        assert_eq!(nodes[0].max_cpu, 16);

        let qemu_json = serde_json::json!({
            "data": [
                { "vmid": 201, "name": "vm-control", "status": "running" },
                { "vmid": 202, "name": "vm-data", "status": "running" }
            ]
        });
        let guests = ProxmoxClient::parse_guests_response("pve", "qemu", &qemu_json);
        assert_eq!(guests.len(), 2);
        assert_eq!(guests[0].vmid, 201);
        assert_eq!(guests[1].name, "vm-data");
    }
}
