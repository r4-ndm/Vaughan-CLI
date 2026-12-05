//! Opening block-explorer pages for LP pools, pairs, and transactions.
//!
//! Only explorer hosts from the built-in network catalog are handed to the system
//! browser, and only over https, so a URL from chain data or a dApp can never make
//! the wallet open an arbitrary site.

/// On-screen name of the chain's catalog explorer, for flashes and the done screen.
///
/// Must track `explorer_url` in `vaughan_core::chains::evm::networks`.
pub(crate) fn explorer_display_name(chain_id: u64) -> &'static str {
    match chain_id {
        943 => "Look Scanner",
        369 => "Codex Scan",
        _ => "block explorer",
    }
}

/// True when `host` is the host of some built-in network's explorer — the only
/// hosts `open_explorer_url` will hand to the system browser.
pub(crate) fn is_catalog_explorer_host(host: &str) -> bool {
    vaughan_core::chains::evm::networks::builtin_networks()
        .into_iter()
        .filter_map(|n| n.explorer_url)
        .filter_map(|base| url::Url::parse(&base).ok())
        .any(|u| u.host_str() == Some(host))
}

/// Open a Vaughan-built explorer HTTPS URL in the system browser (Look Scanner, etc.).
pub(crate) fn open_explorer_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    let parsed = url::Url::parse(url).map_err(|e| format!("invalid explorer URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("explorer URL must be https".into());
    }
    let host = parsed.host_str().unwrap_or("");
    if !is_catalog_explorer_host(host) {
        return Err(format!("refusing to open non-catalog explorer host {host}"));
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("open failed: {e}"))?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .map_err(|e| format!("start failed: {e}"))?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("xdg-open failed: {e}"))?;
    }
    Ok(())
}
