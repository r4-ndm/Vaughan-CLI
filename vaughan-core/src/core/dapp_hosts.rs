//! Which hosts a trusted dApp entry lets in: the dApp browser's navigation
//! allowlist and Operator auto-connect both match these as host suffixes.
//!
//! Only Vaughan's built-in, vetted dApps also trust their parent domain
//! (`app.pulsex.com` → `pulsex.com`, for the site's own redirects). A site the
//! user adds, a built-in test page and every `extra_hosts` entry trust their
//! exact host only. Before 2026-12-10 every entry trusted its parent, so adding
//! `metamask.github.io` trusted all of `github.io` — any page anyone publishes
//! there — and the same held for other shared hosts (`vercel.app`,
//! `mypinata.cloud`, …). Naming the parent of a vetted site is fine; guessing it
//! for an unknown one is not.

use url::Url;

use crate::core::persistence::{core_trusted_dapps, seed_only_trusted_dapps, TrustedDapp};

/// Host suffixes for `vaughan-dapp-browser --allow-host` from all trusted dApps.
pub fn trusted_dapp_allow_hosts(dapps: &[TrustedDapp]) -> Vec<String> {
    let vetted = vetted_hosts();
    let mut out = Vec::new();
    for d in dapps {
        if let Some(host) = url_host(&d.url) {
            let with_parent = vetted.contains(&host);
            push_host(&mut out, &host, with_parent);
        }
        for h in &d.extra_hosts {
            push_host(&mut out, h, false);
        }
    }
    out
}

/// Suffixes for one URL host (e.g. a page an agent opens): the parent only
/// when the host belongs to a built-in, vetted dApp.
pub fn host_allow_suffixes(host: &str) -> Vec<String> {
    let mut out = Vec::new();
    let with_parent = vetted_hosts().contains(&normalize(host));
    push_host(&mut out, host, with_parent);
    out
}

/// URL hosts of the built-in dApps whose parent domain may be trusted.
fn vetted_hosts() -> Vec<String> {
    core_trusted_dapps()
        .into_iter()
        .chain(seed_only_trusted_dapps())
        .filter_map(|d| url_host(&d.url))
        .collect()
}

fn url_host(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(normalize)
}

fn normalize(host: &str) -> String {
    host.trim().trim_start_matches('.').to_ascii_lowercase()
}

fn push_host(out: &mut Vec<String>, host: &str, with_parent: bool) {
    let host = normalize(host);
    if host.is_empty() {
        return;
    }
    let parent = with_parent.then(|| parent_domain(&host)).flatten();
    for s in std::iter::once(host).chain(parent) {
        if !out.contains(&s) {
            out.push(s);
        }
    }
}

/// `app.pulsex.com` → `pulsex.com`; `None` for a two-label host.
fn parent_domain(host: &str) -> Option<String> {
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    (parts.len() >= 3).then(|| format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::persistence::default_trusted_dapps;

    fn dapp(url: &str, extra: &[&str]) -> TrustedDapp {
        TrustedDapp {
            name: "x".into(),
            url: url.into(),
            extra_hosts: extra.iter().map(|h| h.to_string()).collect(),
        }
    }

    #[test]
    fn user_site_on_shared_host_trusts_only_itself() {
        let hosts = trusted_dapp_allow_hosts(&[dapp("https://metamask.github.io/test-dapp/", &[])]);
        assert_eq!(hosts, vec!["metamask.github.io".to_string()]);
        let hosts = trusted_dapp_allow_hosts(&[dapp("https://my-app.vercel.app/", &[])]);
        assert!(!hosts.iter().any(|h| h == "vercel.app"));
    }

    #[test]
    fn built_in_site_keeps_its_parent_for_redirects() {
        let hosts = trusted_dapp_allow_hosts(&default_trusted_dapps());
        assert!(hosts.iter().any(|h| h == "app.pulsex.com"));
        assert!(hosts.iter().any(|h| h == "pulsex.com"));
        assert!(hosts.iter().any(|h| h == "hyperliquid.xyz"));
    }

    #[test]
    fn no_default_dapp_trusts_a_shared_host() {
        let hosts = trusted_dapp_allow_hosts(&default_trusted_dapps());
        for shared in ["github.io", "mypinata.cloud", "pinata.cloud", "vercel.app"] {
            assert!(!hosts.iter().any(|h| h == shared), "{shared} trusted");
        }
        assert!(hosts.iter().any(|h| h == "pulsex.mypinata.cloud"));
    }

    #[test]
    fn extra_hosts_are_exact() {
        let hosts = trusted_dapp_allow_hosts(&[dapp("https://example.com/", &["a.b.example.org"])]);
        assert_eq!(
            hosts,
            vec!["example.com".to_string(), "a.b.example.org".to_string()]
        );
    }

    #[test]
    fn single_host_parent_only_when_vetted() {
        assert_eq!(
            host_allow_suffixes("evil.github.io"),
            vec!["evil.github.io".to_string()]
        );
        assert!(host_allow_suffixes("app.pulsex.com").contains(&"pulsex.com".to_string()));
    }
}
