# VSR / Frame-Interpolation Architecture (draft)

Status: **draft for review** · Scope: Rust backend (`src-tauri`) + the libmpv player
migration · Owner: playback

This document answers one question: _where does an enhancement stage legally attach
in a libmpv player, and what does the Rust module look like so that Windows, macOS
and Linux each get the best backend their driver actually exposes?_

It is deliberately written before code. Several conclusions below kill plausible
plans (see [Seam analysis](#4-where-a-vsr-stage-can-attach)), so they should be
settled before the mpv migration locks in a presentation model.

---

## 1. TL;DR

1. **VSR is not portable, and the names are misleading.** "RTX VSR", "Intel VSR"
   and "AMD Video Upscaling" are three unrelated mechanisms:
   - NVIDIA: a private D3D11 video-processor stream extension (`GUID_NVIDIA_PPE`)
     **and** the public RTX Video SDK (NGX, `nvngx_vsr.dll`, Windows only).
   - Intel: a private D3D11 video-processor extension (`GUID_INTEL_VPE`), no SDK.
   - AMD: **no** video-processor extension at all — its equivalent is the AMF
     `AMFHQScaler` component with `VIDEOSR1_0`/`1_1` algorithms.
   - Apple/Linux: no vendor video-SR API. MetalFX Spatial and libplacebo/GLSL
     shaders are the only routes.
2. **libmpv cannot hand you decoded frames.** The render API (`vo=libmpv`) only
   yields _rendered_ frames, already scaled and OSD-composited, and the widely used
   `tauri-plugin-libmpv` embeds mpv by `--wid` (a native child surface above the
   webview), which exposes no pixels at all. So the vendor backends need a new seam,
   and that seam is the main architectural decision in this doc.
3. **Chosen shape:** a standalone `vsr` crate (core + per-platform backends, no
   Tauri dependency), driven by a _capability probe → plan negotiation → budget
   governor_ pipeline, attached through **two** player seams:
   - **Seam A (all platforms, ships first):** mpv user shaders / scaler options.
     One GLSL source set (fsrcnnx-class CNN, Anime4K, FSR1 EASU+RCAS), compiled by
     libplacebo for D3D11, Metal and Vulkan — no per-OS shader porting.
   - **Seam B (Windows first):** mpv renders at _source_ resolution into our FBO,
     the Rust canvas owns presentation, vendor backends run in between.
4. **Frame interpolation ("FPS boost") is a scheduling problem, not a shader
   problem.** Blend interpolation is free (mpv `--interpolation`); AI interpolation
   needs lookahead + a present clock we control, so it only lands with Seam B.
   NVIDIA Optical Flow and RIFE (ONNX Runtime/DirectML) are the two candidates.
5. **Everything degrades.** Each backend is behind a runtime probe plus a measured
   p95 frame cost; absence of a DLL, a vendor mismatch, a driver regression, battery
   power or a 4K display all fall back a tier without user-visible failure.

---

## 2. Goals and non-goals

| Goal                                                                                                         | Non-goal                                                                 |
| ------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------ |
| Real-time upscaling of _playback_ (1080p/720p → display resolution) with the best AI backend the machine has | Offline re-encode / batch upscaling (that is the FFmpeg transcode track) |
| Frame-rate boost (24/30 → 48/60) on capable GPUs, audio-synced                                               | Upscaling above the display resolution                                   |
| One settings surface, identical on all platforms, that tells the truth when unsupported                      | DRM/protected-content enhancement                                        |
| Deterministic fallback ladder with telemetry                                                                 | Shipping vendor SDK binaries in the installer where licensing forbids it |

Constraints inherited from the app:

- Tauri 2.x, `rust-version = 1.95`, Windows / macOS / Linux (+ Android, deferred).
- Frontend is Svelte; player controls are DOM. Any native video surface must be
  composited **under** a transparent webview, or leave it a reserved margin.
- `libmpv` builds shipped to users must stay **LGPL** (the app is Apache-2.0);
  the GPL build of mpv is not an option.

---

## 3. What each vendor actually exposes

Everything in this table was checked against shipped source or vendor pages, not
marketing copy. Links in [§12](#12-verified-sources).

| OS            | GPU                              | Mechanism                                          | Real entry point                                                                                                                                     | AI                                                 | Max input              | HDR                                                     | Cost                |
| ------------- | -------------------------------- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------- | ---------------------- | ------------------------------------------------------- | ------------------- |
| Win           | RTX 20+                          | Driver VP extension                                | `ID3D11VideoContext1::VideoProcessorSetStreamExtension` + `GUID_NVIDIA_PPE_INTERFACE`, payload `{version=1, method=2, enable=1}`                     | yes (driver model)                                 | ≤ 2560 px wide         | not validated for HDR                                   | **S**               |
| Win           | RTX 20+                          | RTX Video SDK (NGX)                                | `NVSDK_NGX_CUDA_Init` → `GetCapabilityParameters` → `NGX_CUDA_CREATE_VSR` → `NGX_CUDA_EVALUATE_VSR`; `nvngx_vsr.dll`, CUDA arrays + tex/surf objects | yes                                                | ~1440p                 | 10-bit input since SDK 1.1; TrueHDR is a second feature | **L**               |
| Win           | Intel Arc / Iris Xe / Core Ultra | Driver VP extension                                | `VideoProcessorSetOutputExtension` (version 3, mode preproc) + `VideoProcessorSetStreamExtension` (`GUID_INTEL_VPE_INTERFACE`, fn 0x37, param `0x2`) | yes (driver model)                                 | ≤ 2560 px wide, no HDR | no                                                      | **M**, undocumented |
| Win           | AMD, SR-capable (probed)         | AMF HQ Scaler                                      | `AMFHQScaler` component, `AMF_HQ_SCALER_ALGORITHM_VIDEOSR1_0` / `VIDEOSR1_1`; D3D11 surfaces (`amfrt64.dll`)                                         | yes                                                | driver-defined         | P010/X2BGR10 accepted                                   | **M**               |
| Win/mac/Linux | any GPU                          | libplacebo user shaders                            | mpv `--glsl-shaders`, hooks `//!HOOK MAIN/SCALED`                                                                                                    | CNN shaders (FSRCNNX, Anime4K, FSR1)               | any                    | yes, and tonemap-aware                                  | **S**               |
| macOS 13+     | Apple / AMD / Intel              | MetalFX Spatial                                    | `MTLFXSpatialScalerDescriptor` → `MTLFXSpatialScaler`, per-frame `colorTexture`/`outputTexture`                                                      | not documented as a learned model (spatial filter) | any                    | yes                                                     | **M**               |
| Linux         | any                              | libplacebo user shaders, Vulkan compute (FSR1/NIS) | mpv options / `ash` compute                                                                                                                          | shader CNNs only                                   | any                    | yes                                                     | **S–M**             |
| Android       | Adreno/Mali                      | GLES shader only                                   | deferred                                                                                                                                             | shader CNNs                                        | —                      | —                                                       | —                   |

Consequences worth stating out loud:

- **There is no "Intel VSR SDK" and no "AMD VSR API" as such.** The Intel path is an
  undocumented COM extension (Chromium's GUID, reused by Kodi); the AMD path is AMF,
  which is a different animal (an encoder/converter framework that happens to expose
  SR algorithms).
- **A vendor mismatch is not a bug, it is the normal case.** The UI must show which
  backend engaged, because "Auto" will mean shader-CNN on most laptops.
- **Battery and content class matter.** Chromium hard-disables its VP super-resolution
  toggle on battery; Kodi gates on source height and Intel HDR. We copy both rules.

### 3.1 API facts that shape the code

- The NVIDIA/Intel VP payloads are **not** in any Microsoft header. The GUIDs and
  magic numbers are only in vendor drivers: Chromium hardcodes the NVIDIA PPE GUID for
  its VP super-resolution toggle, Kodi hardcodes the same GUID plus Intel's VPE
  (`0xd43ce1b3-1f4b-48ac-baee-c3c25375e6f7`, `0xedd1d4b9-8659-4cbc-a4d6-9831a2163ac3`).
- NGX VSR is **CUDA-first**: frames enter as `CUarray` + `CUtexObject`, output as
  `CUarray` + `CUsurfObject`. On Windows that means D3D11 → CUDA interop
  (`cuGraphicsD3D11RegisterResource`), i.e. one import per surface, pooled.
- AMF HQ Scaler **only upscales** and `sr1-1` requires packed RGB (YUV is converted
  on the GPU by a `AMFVideoConverter` pre-pass — exactly what FFmpeg's `vf_sr_amf` does).
  Which SR algorithms an adapter actually offers is a runtime property of the AMF
  component, so the probe (not a GPU-name allowlist) decides.
- MetalFX Spatial is a **spatial** upscaler with no temporal component; treat it as a
  rival to FSR1, not to RTX VSR.
- NVIDIA's TrueHDR extension (`0xfdd62bb4-620b-4fd7-9ab3-1e59d0d544b3`) rides the
  same VP mechanism. Out of scope for v1, but the seam is shared.

---

## 4. Where a VSR stage can attach

Four candidate seams in a libmpv player, ordered by cost:

```text
                     ┌──────────────── mpv core ────────────────┐
 demux ─ decode ─ vf graph ─ picture chain (scale/tonemap) ─ present ─▶ window
                     ▲            ▲                    ▲          ▲
                 Seam 1       Seam 1b              Seam 0     Seam 2 ("canvas")
              (lavfi hwframes) (n/a in mpv)   (user shaders)  we own the FBO
```

| Seam   | Mechanism                                                                                | Frame access   | Vendor backends          | Effort | Verdict                                                                                              |
| ------ | ---------------------------------------------------------------------------------------- | -------------- | ------------------------ | ------ | ---------------------------------------------------------------------------------------------------- |
| **0**  | `--glsl-shaders`, `--scale`, `--tscale` options                                          | none           | none                     | S      | **Ship first.** Works through the existing plugin's `set_property`/`command`.                        |
| **1**  | `--vf=lavfi=…` with a patched FFmpeg `d3d11vpp`-style filter that calls the VP extension | D3D11 hwframes | NVIDIA + Intel + AMF     | M      | **Spike.** Cheapest real vendor path _if_ mpv's lavfi bridge passes hardware frames end-to-end.      |
| **1b** | a custom GPU `--vf`                                                                      | —              | —                        | —      | Does not exist; mpv's only GPU filter hook is the shader hook (Seam 0).                              |
| **2**  | `vo=libmpv` render API into **our** FBO sized to _source_ resolution; Rust presents      | GL texture     | all of them, via interop | L      | **Target for Windows/macOS.** Also the only way to get a full-bleed overlay UI and AI interpolation. |
| **3**  | replace mpv's picture chain (`mpv-wgpu` style)                                           | decoded planes | all                      | XL     | Rejected: re-implements subtitles, OSD, HDR, ICC.                                                    |

Why Seam 0 needs no backend work: libplacebo compiles GLSL hooks to HLSL/MSL/SPIR-V
for the active GPU API, so FSRCNNX / Anime4K / FSR1 ship once and run on D3D11,
Metal, Vulkan and OpenGL.

Why Seam 1 is worth two weeks: if `--vf=lavfi` carries `AV_PIX_FMT_D3D11` frames,
then a single patched FFmpeg filter gives us NVIDIA, Intel **and** AMD AI upscalers
with no presenter rewrite — mpv keeps its window, subtitles, HDR and seeking.
Open question (spike S1): mpv's `vf_lavfi` bridges `mp_image` ↔ `AVFrame`; hardware
frames are only preserved when mpv negotiates them through, which is version- and
`--hwdec`-mode-dependent.

Why Seam 2 is nonetheless the target: `--wid` embedding (what `tauri-plugin-libmpv`
does) puts a **native child surface above the webview**, so the DOM UI can only live
in a reserved margin (the plugin ships `set_video_margin_ratio` for exactly this),
and Wayland has no `wid` at all. Owning the FBO also gives us the present clock that
AI interpolation requires, and lets us composite the video plane under a transparent
webview (DComposition on Windows, layer-backed NSView on macOS).

**Decision:** build the `vsr` crate so that backends are seam-agnostic (they consume
and produce texture handles); ship Seam 0 in M1; run the Seam 1 spike in parallel;
commit to Seam 2 in M3 only if the spike fails.

---

## 5. Target architecture

### 5.1 Layers

```text
┌───────────────────────────── Svelte UI ─────────────────────────────┐
│ 设置 → 播放: 超分辨率 (Off/Auto/Shader/Driver) + 帧率提升 + 状态行      │
└───────────────▲──────────────────────────────┬──────────────────────┘
        vsr://status (events)          invoke(vsr_*), playback_*
┌───────────────┴──────────────────────────────▼──────────────────────┐
│ src-tauri/src/vsr/  (Tauri adapter: commands, config, events)        │
│  ┌──────────────────────────────────────────────────────────────┐   │
│  │ vsr-core: Frame · Chain · Plan · Budget · Probe · Telemetry   │   │
│  └───▲────────────▲─────────────▲───────────────▲───────────────┘   │
│      │            │             │               │                   │
│  backend/shader  backend/win   backend/apple  fps/{ofa,rife,blend}   │
└──────┬─────────────┬─────────────────┬──────────────┬───────────────┘
       │             │                 │              │
   libplacebo    D3D11 VP / NGX    MetalFX       NVOFA / ORT-DML
   hooks (mpv)   AMF HQ Scaler     Spatial       (present clock)
       │             │                 │              │
   ┌───┴─────────────┴─────────────────┴──────────────┴───┐
   │  player/ : mpv (wid mode)  |  canvas (Seam 2)         │
   └───────────────────────────────────────────────────────┘
```

`vsr-core` has **no Tauri, no windowing, no player** dependency: it is testable on a
GPU-less CI runner (passthrough + shader-source validation), and reusable later by
the FFmpeg transcode track.

### 5.2 Module tree

```text
src-tauri/src/
├── vsr/
│   ├── mod.rs              facade: VsrService, command handlers, config store
│   ├── probe.rs            GpuInventory + CapabilityReport (per-OS, cached, cheap)
│   ├── frame.rs            FrameDesc/Frame/ImageHandle/SurfacePool
│   ├── chain.rs            plan negotiation + ordered passes + fallback ladder
│   ├── budget.rs           p95 cost governor, power policy, hysteresis
│   ├── session.rs          per-playback state machine + degradation memory
│   ├── config.rs           persisted settings, presets, per-content overrides
│   ├── telemetry.rs        counters + one-line-per-session log
│   ├── backend/
│   │   ├── mod.rs          Upscaler / Pass traits, BackendId registry
│   │   ├── passthrough.rs
│   │   ├── shader/         Seam 0: emits mpv options; no frames
│   │   │   ├── mod.rs  fsr1.rs  fsrcnnx.rs  anime4k.rs
│   │   ├── win/
│   │   │   ├── mod.rs
│   │   │   ├── vp_ext.rs   NVIDIA PPE + Intel VPE stream extensions (+ AMF)
│   │   │   ├── amf_hq.rs   AMFHQScaler SR1.0/1.1 via amfrt64.dll
│   │   │   ├── ngx_vsr.rs  RTX Video SDK VSR (CUDA interop)
│   │   │   └── interop.rs  DXGI shared NT handles, cuGraphicsD3D11*, WGL_NV_DX_interop
│   │   ├── apple/metal.rs  MetalFX Spatial + CVMetalTextureCache
│   │   └── linux/vk.rs     Vulkan compute (FSR1/NIS) over VkImageView
│   └── fps/
│       ├── mod.rs          FrameInterpolator trait + policy
│       ├── blend.rs        mpv `--interpolation` (Seam 0, no frames)
│       ├── ofa.rs          NVIDIA Optical Flow (nvOpticalFlowD3D11 / Cuda)
│       └── rife.rs         RIFE v4.6 via ONNX Runtime DirectML / sidecar
├── player/
│   ├── mod.rs              engine selection: MpvWid | MpvCanvas, lifecycle
│   ├── mpv.rs              mpv options builder (incl. Seam 0 shader set)
│   └── canvas/             Seam 2: FBO size = source, own present, DComp/layer
└── ...
```

### 5.3 Core types

```rust
// vsr/frame.rs
pub struct FrameDesc {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,   // Nv12 | P010 | Rgba8 | Rgb10a2 | Rgba16F
    pub range: ColorRange,
    pub primaries: Primaries,  // Bt709 | Bt2020 | DisplayP3
    pub transfer: Transfer,    // Sdr | Pq | Hlg
    pub matrix: Matrix,
}

pub struct Frame {
    pub desc: FrameDesc,
    pub pts_ns: i64,               // player clock, never re-derived from PTS wraparound
    pub duration_ns: Option<i64>,
    pub image: ImageHandle,
    pub slot: SlotId,              // pooled surface; released on drop
}

pub enum ImageHandle {
    #[cfg(windows)] Dx11(Dx11Texture),
    #[cfg(target_os = "macos")] Metal(MetalTexture),
    #[cfg(target_os = "linux")] Vk(VkImageView),
    Cpu(CpuPixels),                // tests, RIFE fallback, screenshots
}
```

```rust
// vsr/backend/mod.rs
pub trait Upscaler: Send {
    fn id(&self) -> BackendId;
    fn caps(&self) -> UpscalerCaps;          // formats, scale bounds, hdr, min/max src, cost class
    fn configure(&mut self, req: &Request) -> Result<Plan, VsrError>;
    fn process(&mut self, src: &Frame, dst: &mut Surface, ctx: &mut PassCtx) -> Result<(), VsrError>;
    fn reset(&mut self);                     // seek / discontinuity: drop temporal state
}

pub trait FrameInterpolator: Send {
    fn caps(&self) -> InterpCaps;            // needs flow?, lookahead frames, max multiplier
    fn interpolate(&mut self, a: &Frame, b: &Frame, t: f32) -> Result<Frame, VsrError>;
}

/// Probes are cheap and side-effect free where possible: no device creation on the
/// hot path, no `LoadLibrary` of a vendor runtime just to answer "unsupported?".
pub trait Prober: Send + Sync {
    fn probe(&self, env: &GpuEnv) -> Availability;   // Available(reason) | Blocked(reason)
}
```

```rust
// vsr/chain.rs
pub enum Pass { Prepare(Normalize), Sr(Box<dyn Upscaler>), Interp(Box<dyn FrameInterpolator>), Present }

pub struct Plan { pub passes: Vec<PassKind>, pub output: FrameDesc, pub expected_cost: CostClass }

impl Chain {
    /// Pure function of (capabilities, request, budget history) — unit-testable
    /// without a GPU, which is where the fallback ladder gets its tests.
    pub fn negotiate(caps: &CapabilityReport, req: &Request, state: &SessionState) -> Plan;
    pub fn run(&mut self, frame: Frame) -> SmallVec<[Frame; 2]>;
}
```

Design rules:

- **Negotiation is pure.** `negotiate()` takes a plain-data snapshot and returns a
  plan; no I/O, no device calls. This makes the ladder (Auto → Driver → Shader-CNN →
  FSR1 → mpv scaler) exhaustively testable and reviewable.
- **Backends are cosmetically interchangeable.** A backend never presents, never
  reads the clock, never touches the window; it only reads one pooled surface and
  writes another.
- **One shared surface pool per session**, sized `in_flight = present_queue + 2`
  (interpolation adds one), so vendor interop objects are created once, not per frame.

### 5.4 Capability probe

| OS      | Enumerate                                                                                                                                                 | Vendor facts               | Backend availability                                                                                                                                                    |
| ------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows | `CreateDXGIFactory1` → `EnumAdapters1` → `DXGI_ADAPTER_DESC1` (VendorId, DeviceId, DriverVersion, DedicatedVideoMemory); `GetSystemPowerStatus` (battery) | 0x10DE / 0x1002 / 0x8086   | try `CreateVideoProcessor` + the extension call once with a dummy processor; `LoadLibraryW("nvngx_vsr.dll")`, `("amfrt64.dll")`; NGX capability params if the DLL loads |
| macOS   | `MTLCreateSystemDefaultDevice`, `MTLDevice` name + `supportsFamily`                                                                                       | Apple silicon vs Intel/AMD | MetalFX requires macOS 13+; `MTLFXSpatialScalerDescriptor.supportsDevice`; AC power via IOKit                                                                           |
| Linux   | Vulkan `vkEnumeratePhysicalDevices` (`ash`), `VkPhysicalDeviceProperties`                                                                                 | 0x10DE / 0x1002 / 0x8086   | vendor AI unavailable (RTX SDK is Windows-only, AMF HQ Scaler is Windows-only) → shader tier; note session type (Wayland/X11)                                           |

The probe returns a serialisable report, cached per process and **keyed by driver
version + adapter LUID**, so a driver update re-probes and a failure memory does not
outlive the driver that caused it.

```rust
pub struct CapabilityReport {
    pub adapters: Vec<AdapterCaps>,        // multi-GPU: mpv may decode on another device
    pub selected: AdapterId,
    pub power: PowerSource,                // Ac | Battery
    pub backends: Vec<Availability>,       // one entry per BackendId, with a reason string
    pub fps: Vec<InterpAvailability>,
}
```

### 5.5 Backend selection ladder

```text
Auto =
  If content is HDR                     → shader (tonemap-aware) unless backend says HDR ok
  If power == Battery && policy == AcOnly→ shader-low
  If Windows && NVIDIA && ≤1440p        → VP extension (S)  → NGX VSR (L) on quality=Best
  If Windows && Intel  && ≤1440p && SDR   → Intel VPE (M)
  If Windows && AMD    && AMF SR offered   → AMF HQ Scaler SR (M)
  If macOS && MetalFX available           → MetalFX Spatial (M)
  Else                                    → shader CNN → FSR1 → mpv scaler
```

Rules:

- **One step down at a time**, never skip to bilinear on the first hitch: a dropped
  frame is not evidence of a bad backend; a p95 over budget across a 3-second window is.
- **Hysteresis:** a backend that degraded stays degraded for the session (no flapping);
  it is retried on the next session, and permanently blacklisted only after N sessions.
- **Failure memory** (`DegradationMemory`) is persisted as
  `{adapter_luid, driver_version, backend, reason}` and expires with the driver.

### 5.6 Frame currency and interop (Seam 2)

Windows is the only platform where four different APIs meet, so the currency is
**D3D11 textures**, because:

- the VP extension (NVIDIA/Intel) consumes `ID3D11Texture2D` directly;
- AMF HQ Scaler accepts D3D11 surfaces natively;
- NGX needs CUDA arrays, and `cuGraphicsD3D11RegisterResource` is the mature
  D3D11→CUDA interop (register once per pooled surface, map per frame);
- mpv's render API gives a GL texture, reachable from D3D11 via `WGL_NV_DX_interop2`
  (NVIDIA) or, on other vendors, a shared NT handle path.

Interop matrix to build and to test explicitly:

| From → To           | Mechanism                                                   | Notes                                                                      |
| ------------------- | ----------------------------------------------------------- | -------------------------------------------------------------------------- |
| GL FBO → D3D11      | `wglDXRegisterObjectNV` / `wglDXLockObjectsNV`              | NVIDIA only; on AMD/Intel go via a D3D11 swapchain + shared handle instead |
| D3D11 → CUDA        | `cuGraphicsD3D11RegisterResource`, `cuGraphicsMapResources` | NGX VSR input/output arrays                                                |
| D3D11 → SDR present | DComposition visual under transparent WebView2              | full-bleed overlay UI                                                      |
| Metal → MetalFX     | `MTLFXSpatialScaler` on one command buffer                  | `CVMetalTextureCache` for decoder planes                                   |
| Vulkan → present    | `VkSwapchainKHR` on a `wl_surface`/`xcb_window`             | Linux stays Seam 0 in v1                                                   |

macOS gets `MetalTexture` as its currency (VideoToolbox → `CVMetalTextureCache` →
MetalFX), Linux `VkImageView`.

### 5.7 Frame interpolation

| Tier | Mechanism                                                                         | Seam | Latency     | Notes                                                                            |
| ---- | --------------------------------------------------------------------------------- | ---- | ----------- | -------------------------------------------------------------------------------- |
| 0    | mpv `--interpolation=yes --tscale=oversample --video-sync=display-resample`       | 0    | +1 frame    | blend, not AI; release "smooth motion"                                           |
| 1    | NVIDIA Optical Flow (`nvOpticalFlowD3D11.h` / `nvOpticalFlowCuda.h`) + warp/blend | 2    | +1–2 frames | Turing+; same D3D11/CUDA interop as NGX                                          |
| 2    | RIFE v4.6 via ONNX Runtime **DirectML** EP, or `rife-ncnn-vulkan` sidecar         | 2    | +2–3 frames | vendor-neutral last resort; model load and warm-up must be off the playback path |

Hard requirements that only Seam 2 satisfies: a present clock we own, `pts` lookahead
(mpv render API with `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME = false` +
`mpv_render_context_report_swap`), and the ability to emit 0, 1 or 2 frames per input.
Frame-rate must also match the display (`--video-sync=display-resample`, or explicit
`display-fps` override) or interpolation looks worse than judder.

Verdict: Tier 0 in M1 (cheap, honest label "Smooth motion (blend)"), Tier 1 in M4 for
Windows NVIDIA, Tier 2 behind a flag and only if Tier 1 disappoints.

### 5.8 Budget governor

```rust
pub struct Budget {
    pub frame_interval: Duration,   // from display refresh × video-sync policy
    pub max_pass_ratio: f32,        // default 0.5 of the frame interval
    pub window: SlidingWindow,      // 3 s of per-pass durations → p50/p95
}
```

- Measure per pass with GPU timestamps where available (`D3D11_QUERY_TIMESTAMP_DISJOINT`,
  Metal counter sample buffers, `VK_QUERY_TYPE_TIMESTAMP`); wall-clock otherwise.
- Degradation actions, in order: drop interpolation → reduce quality level →
  driver backend → shader CNN → shader FSR1 → mpv scaler → passthrough.
- Never enable a backend on the first frame: warm up for 30 frames (shader compile,
  model/NGX init, surface pool growth), then evaluate. Report "warm-up" in the status.
- Power/session rules: no vendor AI on battery when policy is `AcOnly` (Chromium's
  rule); no enhancement while the window is occluded or minimised (pause, don't run).

### 5.9 Presentation and UI composition

| Platform | v1 (Seam 0)                                                                      | Target (Seam 2)                                                    |
| -------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| Windows  | `wid` child surface above WebView2, controls in a bottom margin                  | DComp visual **below** a transparent WebView2 → full-bleed overlay |
| macOS    | `wid` into the NSView                                                            | layer-backed NSView under a transparent WKWebView                  |
| Linux    | `wid` on X11; Wayland has no `wid` → `vo=gpu` in a GTK GLArea or full-window mpv | stay on Seam 0 (documented limitation)                             |

This is why the mpv migration in M0 must **not** hard-code the `wid` model: the
plugin's `init` takes the window handle today, and Seam 2 needs a render-context mode.
Plan: own a thin `player` module in `src-tauri` (or a fork of
`tauri-plugin-libmpv`) with an explicit `PresentationMode::{ChildSurface, Canvas}`
switch, so the surface model is a configuration, not an architectural fork.

### 5.10 IPC contract

```rust
#[tauri::command] fn vsr_capabilities() -> CapabilityReport;      // cached, cheap, safe pre-play
#[tauri::command] fn vsr_get_config() -> VsrConfig;
#[tauri::command] fn vsr_set_config(cfg: VsrConfig) -> Result<(), String>;  // takes effect next session
#[tauri::command] fn vsr_session_stats() -> StatsSnapshot;         // p50/p95, drops, backend, scale
#[tauri::command] fn vsr_benchmark(clip_id: ClipId) -> BenchReport; // explicit, offline
// event: "vsr://status" → { backend, engaged, degraded_reason, src, dst, fps_boost }
```

Settings shape (persisted next to the existing settings, not in localStorage):

```rust
pub struct VsrConfig {
    pub mode: Mode,              // Off | Auto | Shader | Driver
    pub quality: Quality,        // Fast | Balanced | Best
    pub fps_boost: FpsBoost,     // Off | Blend | Ai
    pub on_battery: bool,        // allow vendor AI on battery (default false)
    pub max_scale: f32,          // 1.0..=2.0, default 2.0
    pub per_content: BTreeMap<ContentClass, Override>, // Live | Movie | Animation
}
```

UI: one "Enhancement" group in 设置 → 播放 with three rows (mode, fps boost, on-battery)
and an inline status line (`RTX VSR · 1080p → 2160p · 9 ms`), which is the affordance
that keeps "Auto" comprehensible when it lands on shaders. Rows hide when the probe
proves the capability absent — matching how the platform-accent row already behaves.

### 5.11 Observability

Log once per session at `info`: adapter, driver, power source, backend chosen, plan,
degradation events. Per-frame telemetry stays in-process counters (`vsr_session_stats`).
A `vsr_trace` debug switch dumps the plan and the first 120 frame timings — enough to
diagnose a driver regression without a profiler.

---

## 6. Failure modes

| Failure                                                           | Detection                                              | Behaviour                                                                                                                  |
| ----------------------------------------------------------------- | ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `VideoProcessorSetStreamExtension` succeeds, output is unenhanced | Kodi's own caveat; not detectable from HRESULT         | compare a per-session edge-energy proxy on one sampled frame; if flat → report "requested but inactive", degrade to shader |
| NGX DLL missing / not registered                                  | `LoadLibrary` + `NVSDK_NGX_Result_Fail_NotInitialized` | shader tier, no user error; log `appId` state                                                                              |
| NGX app id unregistered in production                             | `NVSDK_NGX_Result` on init                             | treat as unavailable; licensing review in M2                                                                               |
| Driver update changes the private GUID semantics                  | one-session blacklist on repeated degradation          | capability re-probe keyed by driver version                                                                                |
| Interop object creation fails per surface                         | pool allocation error                                  | shrink pool, drop NGX first (it needs the most surfaces)                                                                   |
| 4K source on a 4K display                                         | probe (`src.width >= display.width`)                   | no-op: VSR off, row disabled with reason                                                                                   |
| HDR source on Intel / VP path                                     | probe + `FrameDesc.transfer`                           | skip vendor backend, keep shader chain that preserves the transfer function                                                |
| Seek / discontinuity                                              | mpv `PlaybackRestart`                                  | `reset()` every temporal backend (interpolation, NGX history)                                                              |
| Occluded window                                                   | window event                                           | suspend the chain; resume on show                                                                                          |

---

## 7. Milestones

| #   | Deliverable                                                                                                   | Depends on       | Exit criteria                                                                                                          |
| --- | ------------------------------------------------------------------------------------------------------------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------- |
| M0  | mpv player behind `PresentationMode::{ChildSurface, Canvas}`, LGPL build wired, options builder, playback IPC | —                | HLS stream plays through mpv on all three OSes; mode is a config switch                                                |
| M1  | `vsr-core` + probe + shader backend (Seam 0) + settings UI + status event                                     | M0               | 1080p → display upscale via FSRCNNX on Windows/macOS/Linux; `Auto` reports the backend; GPU-less CI passes             |
| M2  | Vendor legality & runtime plumbing: dynamic DLL loading, NGX/AMF init, licensing decision                     | M1               | App runs with and without vendor DLLs; no link-time dependency; legal sign-off recorded                                |
| M3  | Seam 2 canvas (Windows), D3D11 VP extensions (NVIDIA + Intel), DComp composition + overlay UI                 | M0, M2, spike S1 | 1080p→4K RTX VSR engaged with `p95 < 0.5 × frame interval`; UI overlays video; fallback proven by forcing each failure |
| M4  | AMF HQ Scaler SR, MetalFX Spatial, budget governor + degradation memory                                       | M3               | One ladder shared by 3 vendors, exercised in tests; battery policy honoured                                            |
| M5  | FPS boost: blend (already in M1) → NVOFA → RIFE/ORT-DML                                                       | M3               | 24 → 48/60 fps on a 60 Hz display with audio still in sync over a 10-minute soak                                       |

Spikes to run **before** committing M3 (each ≤ 1 week):

- **S1 — lavfi hardware frames:** does `--hwdec=d3d11va --vf=lavfi=[…]` hand a
  `d3d11vpp`-style filter real D3D11 frames, and does the result reach the vo without a
  copy? If yes, M3 shrinks: vendor backends land inside mpv and Seam 2 becomes optional.
- **S2 — GL→D3D11→CUDA round trip** at 1080p60 with an mpv render-API FBO: measure
  end-to-end cost of register/map/sync per frame.
- **S3 — transparent WebView2 over DComp:** confirm Tauri window transparency +
  DComp visual ordering on Windows 10 and 11 (and that WebView2 repaints don't force
  a video re-composite).
- **S4 — NGX VSR quality/limits** on a 10-bit HDR clip and a 720p anime clip, versus
  Anime4K: does the SDK path beat the shader path enough to justify CUDA interop?

---

## 8. Risks

| Risk                                                           | Impact                                   | Mitigation                                                                                                      |
| -------------------------------------------------------------- | ---------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Private D3D11 GUIDs are undocumented and can change            | vendor backend silently stops working    | runtime probe + edge-energy check + per-driver memory; shader fallback always present                           |
| RTX Video SDK licence/app-id/redistribution                    | cannot ship DLLs, may refuse to init     | dynamic load from driver-provided DLL, register for an app id, keep the VP extension as the primary NVIDIA path |
| NGX requires CUDA interop, not D3D11                           | large Windows-only effort for one vendor | VP extension first; NGX only if S4 shows a real quality win                                                     |
| Multiple GPUs / hybrid laptops (iGPU display, dGPU decode)     | interop across adapters fails            | select the adapter mpv decodes on; if display is on another adapter, allow shader tier only                     |
| Seam 2 means owning present timing                             | audio drift, judder, VRR bugs            | keep mpv's `display-resample` semantics, derive clock from `audio-pts`, soak test 10 min                        |
| Wayland has no `wid`                                           | Linux player model differs               | Linux stays Seam 0; document it; revisit with `wl_subsurface` if needed                                         |
| Shader sets raise licensing questions (FSRCNNX, Anime4K, FSR1) | redistribution                           | audit licences per shader (FSR1 = MIT), ship only permissive ones, credit in NOTICE                             |
| 4K60 + HDR + interpolation exceeds budget on mid GPUs          | regressions on mainstream hardware       | budget governor with tiers; default `Auto` = balanced                                                           |

---

## 9. Testing

- **Ladder tests (no GPU):** `negotiate()` is pure, so every capability permutation,
  power state and content class gets a table test. A GPU-less CI job must pass with
  only `passthrough` and `shader` available.
- **Golden frames:** three clips (8-bit SDR 1080p live action, 10-bit HDR, 720p anime
  line art), one frame each, per backend; compare PSNR/SSIM against a stored reference
  to catch a driver changing its output; also store a "must not be identical to
  bilinear" check so a silently inactive extension fails the test.
- **Soak:** 10 minutes 1080p60 with interpolation on; assert zero leaks
  (surface pool, interop registrations, CUDA arrays), bounded queue depth, no drift
  between `audio-pts` and video.
- **Failure injection:** env switches (`NEOTV_VSR_FORCE=off|shader|vp|ngx|amf`,
  `NEOTV_VSR_FAIL=ngx_init|interop|budget`) so every rung of the ladder is reachable
  on a laptop, without unplugging a GPU.
- **GPU CI:** Windows self-hosted with RTX (VP + NGX), macOS runner (MetalFX), Linux
  with Vulkan (shader compute). Optional skip markers keep forked PRs green.

---

## 10. Licensing notes

- **libmpv**: LGPL build only, dynamically linked (`libmpv-2.dll`, `libmpv.so.2`,
  `libmpv.dylib`). The plugin already ships a `mpv-dev-lgpl` distribution path; keep it.
  用 GPL 构建会传染到 Apache-2.0 的 NeoTV.
- **NVIDIA**: RTX Video SDK is a gated download with its own agreement and requires an
  application id for NGX init; `nvngx_vsr.dll` presence and redistribution terms must be
  confirmed in writing before M4. The D3D11 extension path needs no SDK.
- **Intel / AMD**: the VP GUIDs are reverse-engineered (Chromium/Kodi precedent) — no
  licence grant, but also no SDK to ship. AMF headers are MIT (GPUOpen); `amfrt64.dll`
  ships with the driver, load it dynamically and degrade if absent.
- **Apple**: MetalFX is part of the OS SDK.
- **Shaders**: FSR1 (MIT), FSRCNNX (MIT), Anime4K (MIT) — record each in `NOTICE` and
  keep the source files in-tree rather than fetching at runtime.

---

## 11. Decision log

| #   | Decision                            | Alternative considered                 | Why                                                                                                    |
| --- | ----------------------------------- | -------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| D1  | Keep mpv as the player core         | own FFmpeg + present (Seam 3)          | subtitles/HDR/seek/network are years of work                                                           |
| D2  | `vsr` as a Tauri-free crate         | module inside `src-tauri`              | testable, reusable by the transcode track, clean feature gates                                         |
| D3  | Ship Seam 0 first                   | wait for Seam 2                        | delivers value on every OS in one milestone                                                            |
| D4  | D3D11 as the Windows frame currency | D3D12 / wgpu everywhere                | VP extensions and AMF are D3D11-native; CUDA interop is mature there; wgpu has no shared-handle import |
| D5  | Pure `negotiate()`                  | runtime trial-and-error selection      | fallback logic must be reviewable and ci-testable                                                      |
| D6  | VP extension before NGX on NVIDIA   | NGX first                              | S effort vs L, no SDK licence, same driver model                                                       |
| D7  | Interpolation gated on Seam 2       | blend only, never AI                   | blend looks like smeared motion at 24 fps; AI needs the present clock                                  |
| D8  | Linux stays Seam 0                  | GTK GLArea render context              | Wayland/X11 split and WebKit overlay make it a project of its own                                      |
| D9  | Probe cheaply, never block playback | probe at startup and gate the UI on it | capability discovery must not add a cold-start cost                                                    |

---

## 12. Verified sources

- NVIDIA, _RTX Video SDK_ — features, requirements (Win10+, DX11/DX12/Vulkan/CUDA,
  RTX 20 series+, 10-bit SR since 1.1): <https://developer.nvidia.com/rtx-video-sdk>
- NGX VSR call sequence and parameters (`NVSDK_NGX_CUDA_Init`, `NGX_CUDA_CREATE_VSR`,
  `NGX_CUDA_EVALUATE_VSR`, `VSR.ModelStrength`, `NVSDK_NGX_VSR_QualityLevel`), CUDA
  array/texture-object input:
  <https://github.com/rigaya/NVEnc/blob/master/NVEncNVSDKNGX/NVEncNVSDKNGX.cpp>
- NVIDIA PPE / Intel VPE private D3D11 extensions, VSR suitability limits (≤2560 px,
  Intel no HDR):
  <https://github.com/xbmc/xbmc/blob/master/xbmc/cores/VideoPlayer/VideoRenderers/HwDecRender/DXVAHD.cpp>
- Chromium's VP super-resolution toggle (NVIDIA only, disabled on battery) and the
  TrueHDR GUID:
  <https://github.com/chromium/chromium/blob/main/ui/gl/swap_chain_presenter.cc>
- AMD AMF HQ Scaler SR algorithms and the D3D11/packed-RGB constraints:
  <https://github.com/FFmpeg/FFmpeg/blob/master/libavfilter/vf_sr_amf.c>
- NVIDIA Optical Flow: `nvOpticalFlowCuda.h` / `nvOpticalFlowD3D11.h`,
  `NvOFAPICreateInstanceCuda|D3D11` (e.g. <https://github.com/NVIDIA/DALI>).
- MetalFX spatial scaler: `MTLFXSpatialScaler` (Apple SDK; Rust bindings in
  <https://github.com/yury/cidre>).
- mpv render API / `vo=libmpv` / `--glsl-shaders` / `--interpolation`:
  <https://mpv.io/manual/master/>
- Existing Rust seams: `tauri-plugin-libmpv` (wid embedding, uses the `wid` handle and
  a wrapper C API), `mpv-engine` (render seams), `mpv-wgpu` (picture-chain replacement),
  `nvngx-rs` (NGX dynamic-loading pattern).
