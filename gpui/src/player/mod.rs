//! Native video playback: libmpv with the software render API.
//!
//! libmpv's embeddable render API exposes OpenGL, Direct3D11 and a CPU software
//! target; it has no public Vulkan texture import. The software target writes
//! `rgb0` frames into memory which are handed to GPUI as `RenderImage`, so the
//! UI itself stays entirely on GPUI's GPU backend (Vulkan/wgpu on Linux, Metal
//! on macOS, DX11 on Windows) with no OpenGL context anywhere in the app.
//! Hardware decoding and HLS demuxing still run inside libmpv.

pub mod mpv;

pub use mpv::MpvPlayer;
