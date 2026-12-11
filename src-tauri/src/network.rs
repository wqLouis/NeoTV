//! Identification of the current network, used to keep speed-test results per
//! network instead of globally.

/// Returns a stable identifier for the active network.
///
/// On Linux this is the Wi-Fi SSID, as reported by `iw` or `nmcli`. Other
/// platforms use a single shared bucket.
pub async fn id() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Some(ssid) = ssid_with_iw().await {
            return ssid;
        }
        if let Some(ssid) = ssid_with_nmcli().await {
            return ssid;
        }
        "unknown".to_owned()
    }

    #[cfg(not(target_os = "linux"))]
    {
        "default".to_owned()
    }
}

/// Runs `program` and returns its stdout, or `None` when it is missing or fails.
#[cfg(target_os = "linux")]
async fn stdout_of(program: &str, args: &[&str]) -> Option<String> {
    let output = tokio::process::Command::new(program)
        .args(args)
        .output()
        .await
        .ok()?;

    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(target_os = "linux")]
async fn ssid_with_iw() -> Option<String> {
    let stdout = stdout_of("iw", &["dev", "-M", "link"]).await?;

    stdout
        .lines()
        .filter_map(|line| line.trim().strip_prefix("SSID:"))
        .map(str::trim)
        .find(|ssid| !ssid.is_empty())
        .map(str::to_owned)
}

#[cfg(target_os = "linux")]
async fn ssid_with_nmcli() -> Option<String> {
    let stdout = stdout_of("nmcli", &["-t", "-f", "ACTIVE,SSID", "dev", "wifi"]).await?;

    stdout.lines().find_map(|line| {
        let (active, ssid) = line.split_once(':')?;
        let ssid = ssid.trim();
        (active == "yes" && !ssid.is_empty()).then(|| ssid.to_owned())
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_programs_are_not_fatal() {
        let result = stdout_of("definitely-not-a-real-binary-neotv", &["--version"]).await;
        assert!(result.is_none());
    }
}
