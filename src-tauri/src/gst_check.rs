//! Linux-only probe for the `GStreamer` libav plugin, which `WebKitGTK` needs to
//! decode H.264/HEVC inside the webview.

use log::warn;
use serde::Serialize;

const OS_RELEASE: &str = "/etc/os-release";
const INSPECT_TOOL: &str = "gst-inspect-1.0";
const INSPECT_PLUGIN: &str = "libav";
/// Reported when the plugin loads but does not print a version.
const VERSION_UNKNOWN: &str = "installed";

/// A distribution and the command that installs the plugin on it.
struct Distro {
    /// Prefix matched against `ID=` in `/etc/os-release`.
    id: &'static str,
    name: &'static str,
    install_command: &'static str,
}

const DISTROS: [Distro; 7] = [
    Distro {
        id: "ubuntu",
        name: "Ubuntu",
        install_command: "sudo apt install gstreamer1.0-libav",
    },
    Distro {
        id: "debian",
        name: "Debian",
        install_command: "sudo apt install gstreamer1.0-libav",
    },
    Distro {
        id: "fedora",
        name: "Fedora",
        install_command: "sudo dnf install gstreamer1-libav",
    },
    Distro {
        id: "arch",
        name: "Arch Linux",
        install_command: "sudo pacman -S gst-libav",
    },
    Distro {
        id: "opensuse-leap",
        name: "openSUSE Leap",
        install_command: "sudo zypper install gstreamer-libav",
    },
    Distro {
        id: "opensuse-tumbleweed",
        name: "openSUSE Tumbleweed",
        install_command: "sudo zypper install gstreamer-libav",
    },
    Distro {
        id: "alpine",
        name: "Alpine Linux",
        install_command: "sudo apk add gst-libav",
    },
];

const FALLBACK_DISTRO: (&str, &str) = ("Linux", "Please check your distro's package manager");

#[derive(Clone, Serialize)]
pub struct GstLibavInfo {
    pub installed: bool,
    pub distro: String,
    pub distro_name: String,
    pub install_command: String,
    pub plugin_version: Option<String>,
}

pub async fn status() -> GstLibavInfo {
    let distro = distro_id().await.unwrap_or_else(|| "unknown".to_owned());
    let (distro_name, install_command) = distro_hint(&distro);
    let plugin_version = plugin_version().await;

    GstLibavInfo {
        installed: plugin_version.is_some(),
        distro,
        distro_name: distro_name.to_owned(),
        install_command: install_command.to_owned(),
        plugin_version,
    }
}

async fn distro_id() -> Option<String> {
    let content = tokio::fs::read_to_string(OS_RELEASE).await.ok()?;

    content
        .lines()
        .find_map(|line| line.strip_prefix("ID="))
        .map(|id| id.trim().trim_matches('"').to_owned())
}

fn distro_hint(distro_id: &str) -> (&'static str, &'static str) {
    DISTROS
        .iter()
        .find(|distro| distro_id.starts_with(distro.id))
        .map_or(FALLBACK_DISTRO, |distro| {
            (distro.name, distro.install_command)
        })
}

async fn plugin_version() -> Option<String> {
    let output = tokio::process::Command::new(INSPECT_TOOL)
        .arg(INSPECT_PLUGIN)
        .output()
        .await
        .inspect_err(|err| warn!("Cannot run {INSPECT_TOOL}: {err}"))
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let version = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Version"))
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or(VERSION_UNKNOWN);

    Some(version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_distro_ids_by_prefix() {
        assert_eq!(distro_hint("arch").0, "Arch Linux");
        assert_eq!(distro_hint("opensuse-tumbleweed").0, "openSUSE Tumbleweed");
        assert_eq!(distro_hint("plan9").0, "Linux");
    }
}
