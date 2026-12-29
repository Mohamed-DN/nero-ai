//! Zero-Credentials-in-Sandbox Anti-SSRF Egress Proxy & Transit-Time Secret Injector (ADR-0023).
//!
//! Enforces:
//! - Strict HTTP/HTTPS scheme check (blocks file://, gopher://, etc.).
//! - Hard Anti-SSRF denial of raw IP literals, loopback, RFC 1918 private networks,
//!   and cloud/hypervisor metadata endpoints (`169.254.169.254`).
//! - Explicit per-hostname allowlist.
//! - Late-binding credential header injection strictly inside the Rust gateway
//!   so autonomous sandboxes NEVER hold or see raw API keys.

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Configured outbound allowlist rule with optional transit-time secret header injection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressRule {
    pub host: String,
    pub inject_header_name: Option<String>,
    #[serde(default, skip_serializing)]
    pub secret_value: Option<String>,
}

/// Publicly auditable egress check verdict (NEVER includes raw injected secret values!).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressDecision {
    pub allowed: bool,
    pub reason: String,
    pub target_host: String,
    pub injected_header_name: Option<String>,
}

/// Thread-safe anti-SSRF allowlist & late-binding credential injector.
#[derive(Debug, Default)]
pub struct EgressProxyEngine {
    rules: DashMap<String, EgressRule>,
}

impl EgressProxyEngine {
    /// Creates an engine pre-seeded with safe read-only documentation & package hosts.
    #[must_use]
    pub fn with_default_dev_allowlist() -> Self {
        let engine = Self::default();
        for host in [
            "crates.io",
            "static.crates.io",
            "index.crates.io",
            "docs.rs",
            "pypi.org",
            "files.pythonhosted.org",
            "huggingface.co",
            "api.github.com",
            "en.wikipedia.org",
            "www.postgresql.org",
        ] {
            engine.upsert_rule(EgressRule {
                host: host.to_string(),
                inject_header_name: None,
                secret_value: None,
            });
        }
        engine
    }

    /// Registers or updates an allowlisted host and optional transit secret binding.
    pub fn upsert_rule(&self, mut rule: EgressRule) {
        rule.host = rule.host.to_ascii_lowercase();
        self.rules.insert(rule.host.clone(), rule);
    }

    /// Lists all configured rules (secret values are skipped during serialization).
    #[must_use]
    pub fn list_rules(&self) -> Vec<EgressRule> {
        self.rules.iter().map(|e| e.value().clone()).collect()
    }

    /// Evaluates an outbound URL against Anti-SSRF invariants and the hostname allowlist.
    #[must_use]
    pub fn evaluate_url(&self, raw_url: &str) -> EgressDecision {
        let Some(host) = extract_http_host(raw_url) else {
            return EgressDecision {
                allowed: false,
                reason: "invalid_or_forbidden_scheme".to_string(),
                target_host: String::new(),
                injected_header_name: None,
            };
        };

        if is_ssrf_forbidden_host(&host) {
            return EgressDecision {
                allowed: false,
                reason: "ssrf_private_ip_or_metadata_blocked".to_string(),
                target_host: host,
                injected_header_name: None,
            };
        }

        if let Some(rule) = self.rules.get(&host) {
            return EgressDecision {
                allowed: true,
                reason: "egress_allowed_by_host_allowlist".to_string(),
                target_host: host,
                injected_header_name: rule.inject_header_name.clone(),
            };
        }

        EgressDecision {
            allowed: false,
            reason: "egress_host_not_allowlisted".to_string(),
            target_host: host,
            injected_header_name: None,
        }
    }

    /// Resolves transit-time `(header_name, header_value)` ONLY for an approved URL.
    #[must_use]
    pub fn resolve_transit_header(&self, raw_url: &str) -> Option<(String, String)> {
        let decision = self.evaluate_url(raw_url);
        if !decision.allowed {
            return None;
        }
        let rule = self.rules.get(&decision.target_host)?;
        match (&rule.inject_header_name, &rule.secret_value) {
            (Some(name), Some(val)) => Some((name.clone(), val.clone())),
            _ => None,
        }
    }
}

/// Extracts lowercase hostname from `http://` or `https://` URLs.
#[must_use]
pub fn extract_http_host(raw_url: &str) -> Option<String> {
    let rest = raw_url
        .strip_prefix("https://")
        .or_else(|| raw_url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit('@').next()?;
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    let lower = host.trim().to_ascii_lowercase();
    if lower.is_empty() {
        None
    } else {
        Some(lower)
    }
}

/// Blocks raw IP literals (RFC 1918, loopback, link-local metadata 169.254.169.254) and local DNS.
#[must_use]
pub fn is_ssrf_forbidden_host(host: &str) -> bool {
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host == "metadata.google.internal"
    {
        return true;
    }
    // Block all raw IP literals (prevents SSRF to 127.0.0.1, 10.x, 172.16.x, 192.168.x, 169.254.169.254, ::1)
    host.parse::<IpAddr>().is_ok()
}

/// Validates a DNS-resolved IP address to prevent DNS-rebinding SSRF (e.g. `127.0.0.1.nip.io`).
/// Returns `true` when the resolved IP is loopback, private, link-local, CGNAT, ULA, multicast,
/// unspecified, or an IPv4-mapped private IPv6 address.
#[must_use]
pub fn is_forbidden_resolved_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            let is_cgnat = oct[0] == 100 && (oct[1] & 0b1100_0000) == 64;
            let is_benchmark = oct[0] == 198 && (oct[1] == 18 || oct[1] == 19);
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || is_cgnat
                || is_benchmark
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_resolved_ip(IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            let is_ula = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || is_ula || is_link_local
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ssrf_metadata_rfc1918_and_non_allowlisted_hosts() {
        let proxy = EgressProxyEngine::with_default_dev_allowlist();

        for evil in [
            "http://169.254.169.254/latest/meta-data/",
            "http://127.0.0.1:8200/v1/sys/health",
            "http://10.0.0.5:5432/",
            "http://192.168.1.10:8006/",
            "http://[::1]:8181/",
            "http://localhost:8000/api/v1/overview",
            "file:///etc/passwd",
        ] {
            let res = proxy.evaluate_url(evil);
            assert!(!res.allowed, "must block SSRF URL: {evil}");
        }

        let unknown = proxy.evaluate_url("https://attacker.example/exfil");
        assert!(!unknown.allowed);
        assert_eq!(unknown.reason, "egress_host_not_allowlisted");

        // Resolved DNS anti-rebinding IP checks
        for bad_ip in [
            "127.0.0.1",
            "169.254.169.254",
            "10.0.0.1",
            "172.16.5.1",
            "192.168.1.1",
            "100.64.0.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            let parsed: IpAddr = bad_ip.parse().expect("ip");
            assert!(
                is_forbidden_resolved_ip(parsed),
                "must block resolved IP {bad_ip}"
            );
        }
        let pub_ip: IpAddr = "93.184.216.34".parse().expect("public ip");
        assert!(!is_forbidden_resolved_ip(pub_ip));
    }

    #[test]
    fn injects_transit_secret_only_for_allowlisted_host_without_exposing_secret() {
        let proxy = EgressProxyEngine::with_default_dev_allowlist();
        proxy.upsert_rule(EgressRule {
            host: "api.github.com".to_string(),
            inject_header_name: Some("Authorization".to_string()),
            secret_value: Some("Bearer ghp_super_secret_vault_lease".to_string()),
        });

        let dec = proxy.evaluate_url("https://api.github.com/repos/Mohamed-DN/nero-ai");
        assert!(dec.allowed);
        assert_eq!(dec.injected_header_name.as_deref(), Some("Authorization"));

        // Serialized rules NEVER leak secret_value!
        let json = serde_json::to_string(&proxy.list_rules()).expect("serialize");
        assert!(!json.contains("ghp_super_secret_vault_lease"));

        // Internal gateway transit resolver gets the secret strictly for approved host
        let hdr = proxy
            .resolve_transit_header("https://api.github.com/repos/Mohamed-DN/nero-ai")
            .expect("header");
        assert_eq!(hdr.0, "Authorization");
        assert!(hdr.1.starts_with("Bearer ghp_"));
    }
}
