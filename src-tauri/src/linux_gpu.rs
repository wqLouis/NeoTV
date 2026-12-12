//! Which WebKitGTK render path this host should use.
//!
//! `webkit2gtk-nvidia-quirk` exists because WebKitGTK and the proprietary
//! NVIDIA driver do not always survive each other: it disables the DMABUF
//! renderer on X11 and on tiling Wayland compositors, and disables NVIDIA
//! explicit sync on strict/older Wayland hosts. Without it the window can be
//! blank or die on a protocol error — but the DMABUF arm has a cost nobody sees
//! in the environment: WebKitGTK then hands its frames over through shared
//! memory, so **every frame is a full-window CPU copy**. On a maximised 4K
//! window that is ~33 MB per frame, well past the frame budget; no amount of
//! CSS makes that window smooth.
//!
//! The arm was written against a stack that no longer exists. WebKitGTK's
//! missing acquire point (bug #280210) is fixed since 2.48, and from driver 560
//! on the driver ships the `egl-wayland2` platform, which is the DMA-BUF path
//! that *works*. Where both hold, this module keeps the zero-copy path instead
//! of copying frames, and leaves the workaround for the hosts that still need
//! it:
//!
//! - X11 keeps the workaround — the DMABUF export is still broken there.
//! - Older drivers or older WebKitGTK keep the workaround.
//! - Compositors whose explicit-sync rules are strict are left to the crate,
//!   which only turns explicit sync off where it must.
//!
//! Escapes, for support and for anyone whose compositor disagrees:
//! `--disable-dmabuf-renderer` (or `NEOTV_WEBKIT=shm`) forces the safe shared
//! memory path, `--keep-dmabuf` (or `NEOTV_WEBKIT=dmabuf`) keeps the GPU path
//! unconditionally, and `--disable-nv-explicit-sync` forces that arm.

use std::path::{Path, PathBuf};

use log::info;
use webkit2gtk_nvidia_quirk::{self as quirk, ApplyWorkaroundOptions};

/// WebKitGTK sets the Wayland acquire point from this release on.
const DMABUF_MIN_WEBKIT: (u32, u32) = (2, 48);
/// First driver release with a usable `egl-wayland2` platform.
const DMABUF_MIN_DRIVER: u64 = 560;

/// Facts about the host that decide the path. Filled from the live system, but
/// pure so the rules can be tested.
struct Host {
    nvidia: bool,
    wayland: bool,
    tiling_compositor: bool,
    webkit: (u32, u32),
    driver_major: Option<u64>,
    egl_wayland2: bool,
}

impl Host {
    /// `Ok` when the zero-copy DMABUF path is safe here, `Err(reason)` when the
    /// crate's session-aware workaround should decide instead.
    fn zero_copy_ok(&self) -> Result<(), String> {
        if !self.nvidia {
            return Err("no NVIDIA GPU".into());
        }
        if !self.wayland {
            return Err("not a Wayland session".into());
        }
        if !self.tiling_compositor {
            return Err("compositor keeps its own explicit-sync rule".into());
        }
        if !webkit_at_least(self.webkit, DMABUF_MIN_WEBKIT) {
            return Err(format!(
                "WebKitGTK {}.{} is older than {}.{} (acquire point)",
                self.webkit.0, self.webkit.1, DMABUF_MIN_WEBKIT.0, DMABUF_MIN_WEBKIT.1
            ));
        }
        match self.driver_major {
            Some(major) if major >= DMABUF_MIN_DRIVER && self.egl_wayland2 => Ok(()),
            Some(major) if major < DMABUF_MIN_DRIVER => Err(format!(
                "NVIDIA driver {major} is older than {DMABUF_MIN_DRIVER} (no egl-wayland2)"
            )),
            _ => Err("no egl-wayland2 platform is selected".into()),
        }
    }
}

/// Set the environment WebKitGTK reads when it initialises, and say which way
/// it went. Must run before the webview (and GTK) start.
pub(crate) fn prepare() {
    // SAFETY: called from `run()` before any other thread touches the env.
    unsafe {
        std::env::set_var("WEBKIT_GST_ENABLE_HLS_SUPPORT", "1");
    }

    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let mode = std::env::var("NEOTV_WEBKIT").ok();
    let mode = mode.as_deref().map(str::trim);

    if has("--disable-nv-explicit-sync") {
        quirk::nv_disable_explicit_sync(true);
        info!("NVIDIA workaround: explicit sync disabled on request");
        return;
    }
    if has("--disable-dmabuf-renderer") || mode == Some("shm") {
        quirk::set_webkit_disable_dmabuf_renderer(true);
        info!("NVIDIA workaround: DMABUF renderer disabled on request (shared memory frames)");
        return;
    }
    if has("--keep-dmabuf") || mode == Some("dmabuf") {
        info!("DMABUF renderer kept on request; no NVIDIA workaround applied");
        return;
    }

    let host = host();
    match host.zero_copy_ok() {
        Ok(()) => info!(
            "DMABUF renderer kept: zero-copy frames (WebKitGTK {}.{}, NVIDIA driver {})",
            host.webkit.0,
            host.webkit.1,
            host.driver_major
                .map_or_else(|| "?".to_string(), |m| m.to_string())
        ),
        Err(reason) => {
            quirk::apply_workaround_with_options(ApplyWorkaroundOptions::default());
            info!(
				"NVIDIA workaround applied: {reason} — {:?}, WEBKIT_DISABLE_DMABUF_RENDERER={:?}, __NV_DISABLE_EXPLICIT_SYNC={:?}",
				quirk::needs_workaround(),
				std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").ok(),
				std::env::var("__NV_DISABLE_EXPLICIT_SYNC").ok()
			);
        }
    }
}

fn host() -> Host {
    Host {
        nvidia: quirk::is_primary_gpu_nvidia(),
        wayland: quirk::is_wayland_session(),
        tiling_compositor: quirk::is_tiling_compositor(),
        webkit: webkit_version(),
        driver_major: nvidia_driver_major(Path::new("/proc/driver/nvidia/version")),
        egl_wayland2: egl_wayland2_selected(&egl_platform_manifests()),
    }
}

/// The WebKitGTK actually loaded, not the one this was compiled against: a
/// bundled or distro-upgraded library is exactly what the rule has to read.
fn webkit_version() -> (u32, u32) {
    // SAFETY: plain C getters, no arguments, safe to call from any thread.
    unsafe {
        (
            webkit2gtk_sys::webkit_get_major_version(),
            webkit2gtk_sys::webkit_get_minor_version(),
        )
    }
}

fn webkit_at_least(v: (u32, u32), min: (u32, u32)) -> bool {
    v >= min
}

/// `NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  620.85.02 …`
fn parse_driver_major(contents: &str) -> Option<u64> {
    contents.split_whitespace().find_map(|token| {
        token
            .split('.')
            .next()
            .filter(|_| token.contains('.'))?
            .parse()
            .ok()
    })
}

fn nvidia_driver_major(path: &Path) -> Option<u64> {
    let contents = std::fs::read_to_string(path).ok()?;
    parse_driver_major(&contents)
}

/// Manifest files the EGL loader will read, in load order.
fn egl_platform_manifests() -> Vec<(PathBuf, String)> {
    let files: Vec<PathBuf> = match std::env::var("__EGL_EXTERNAL_PLATFORM_CONFIG_FILENAMES") {
        Ok(list) => list.split(':').map(PathBuf::from).collect(),
        Err(_) => {
            let dirs: Vec<PathBuf> = match std::env::var("__EGL_EXTERNAL_PLATFORM_CONFIG_DIRS") {
                Ok(dirs) => dirs.split(':').map(PathBuf::from).collect(),
                Err(_) => vec![
                    PathBuf::from("/etc/egl/egl_external_platform.d"),
                    PathBuf::from("/usr/share/egl/egl_external_platform.d"),
                ],
            };
            let mut files: Vec<PathBuf> = dirs
                .iter()
                .flat_map(|dir| match std::fs::read_dir(dir) {
                    Ok(entries) => entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                        .collect(),
                    Err(_) => Vec::new(),
                })
                .collect();
            files.sort();
            files
        }
    };

    files
        .into_iter()
        .filter_map(|path| {
            let contents = std::fs::read_to_string(&path).ok()?;
            Some((path, contents))
        })
        .collect()
}

/// The EGL loader takes the first Wayland platform it finds, so this mirrors
/// that order instead of scanning everything: a classic `egl-wayland` manifest
/// that wins the race means the `wayland2` file is not in play.
fn egl_wayland2_selected(manifests: &[(PathBuf, String)]) -> bool {
    manifests
        .iter()
        .find_map(|(_, contents)| {
            let library = library_path(contents)?;
            if !library.contains("wayland") {
                return None;
            }
            Some(library.contains("wayland2"))
        })
        .unwrap_or(false)
}

/// `"library_path" : "libnvidia-egl-wayland2.so.1"` → the value, unquoted.
fn library_path(manifest: &str) -> Option<&str> {
    let key = manifest.find("\"library_path\"")?;
    let rest = &manifest[key + "\"library_path\"".len()..];
    let value = rest.split('"').nth(1)?;
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Host {
        Host {
            nvidia: true,
            wayland: true,
            tiling_compositor: true,
            webkit: (2, 54),
            driver_major: Some(620),
            egl_wayland2: true,
        }
    }

    #[test]
    fn current_stack_keeps_gpu_frames() {
        assert!(host().zero_copy_ok().is_ok());
    }

    #[test]
    fn x11_keeps_the_workaround() {
        let mut h = host();
        h.wayland = false;
        assert!(h.zero_copy_ok().is_err());
    }

    #[test]
    fn old_webkit_keeps_the_workaround() {
        let mut h = host();
        h.webkit = (2, 46);
        assert!(h.zero_copy_ok().is_err());
    }

    #[test]
    fn old_driver_or_missing_platform_keeps_the_workaround() {
        let mut h = host();
        h.driver_major = Some(550);
        assert!(h.zero_copy_ok().is_err());

        let mut h = host();
        h.egl_wayland2 = false;
        assert!(h.zero_copy_ok().is_err());
    }

    #[test]
    fn unknown_driver_version_keeps_the_workaround() {
        let mut h = host();
        h.driver_major = None;
        assert!(h.zero_copy_ok().is_err());
    }

    #[test]
    fn strict_compositors_stay_with_the_crate() {
        let mut h = host();
        h.tiling_compositor = false;
        assert!(h.zero_copy_ok().is_err());
    }

    #[test]
    fn reads_the_kernel_module_version() {
        let text = "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  620.85.02  Release Build  (root@)\n";
        assert_eq!(parse_driver_major(text), Some(620));
        assert_eq!(parse_driver_major(""), None);
    }

    #[test]
    fn first_wayland_manifest_wins() {
        let classic = (
            PathBuf::from("/usr/share/egl/egl_external_platform.d/10_nvidia_wayland.json"),
            "{\"ICD\": {\"library_path\": \"libnvidia-egl-wayland.so.1\"}}".to_string(),
        );
        let modern = (
            PathBuf::from("/usr/share/egl/egl_external_platform.d/09_nvidia_wayland2.json"),
            "{\"ICD\": {\"library_path\": \"libnvidia-egl-wayland2.so.1\"}}".to_string(),
        );

        assert!(egl_wayland2_selected(&[modern.clone(), classic.clone()]));
        /* The loader would take the classic one first, so wayland2 is not in play. */
        assert!(!egl_wayland2_selected(&[classic, modern.clone()]));
        assert!(!egl_wayland2_selected(&[]));
    }
}
