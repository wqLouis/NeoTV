//! Minimal safe wrapper around libmpv's client + software render API.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::Arc;

use gpui::RenderImage;
use image::Frame;
use libmpv2_sys as sys;

pub struct MpvPlayer {
    handle: *mut sys::mpv_handle,
    render: *mut sys::mpv_render_context,
    slot: (u32, u32),
    buffer: Vec<u8>,
    packed: Vec<u8>,
    pub loaded: bool,
    pub ended: bool,
    pub error: Option<String>,
    pub paused: bool,
    pub duration: f64,
    pub position: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
}

impl MpvPlayer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let handle = sys::mpv_create();
            if handle.is_null() {
                return Err("mpv_create failed".to_owned());
            }
            let opts = [
                ("config", "no"),
                ("load-scripts", "no"),
                ("ytdl", "no"),
                ("vo", "libmpv"),
                ("hwdec", "auto-safe"),
                ("idle", "yes"),
                ("keep-open", "yes"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("video-sync", "audio"),
                ("cache", "yes"),
                ("audio-display", "no"),
            ];
            for (name, value) in opts {
                let n = CString::new(name).unwrap();
                let v = CString::new(value).unwrap();
                sys::mpv_set_option_string(handle, n.as_ptr(), v.as_ptr());
            }
            if sys::mpv_initialize(handle) < 0 {
                sys::mpv_terminate_destroy(handle);
                return Err("mpv_initialize failed".to_owned());
            }
            let api = sys::MPV_RENDER_API_TYPE_SW.as_ptr() as *mut c_void;
            let mut params = [
                sys::mpv_render_param {
                    type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE,
                    data: api,
                },
                sys::mpv_render_param {
                    type_: 0,
                    data: std::ptr::null_mut(),
                },
            ];
            let mut render: *mut sys::mpv_render_context = std::ptr::null_mut();
            let rc = sys::mpv_render_context_create(&mut render, handle, params.as_mut_ptr());
            if rc < 0 {
                sys::mpv_terminate_destroy(handle);
                return Err(format!("mpv_render_context_create failed: {rc}"));
            }
            Ok(Self {
                handle,
                render,
                slot: (0, 0),
                buffer: Vec::new(),
                packed: Vec::new(),
                loaded: false,
                ended: false,
                error: None,
                paused: false,
                duration: 0.0,
                position: 0.0,
                volume: 1.0,
                muted: false,
                speed: 1.0,
            })
        }
    }

    fn command(&self, cmd: &str) -> Result<(), String> {
        let c = CString::new(cmd).map_err(|_| "invalid command".to_owned())?;
        let rc = unsafe { sys::mpv_command_string(self.handle, c.as_ptr()) };
        if rc < 0 {
            Err(format!("mpv command failed: {cmd} ({rc})"))
        } else {
            Ok(())
        }
    }

    fn set_property(&self, name: &str, value: &str) {
        let n = CString::new(name).unwrap();
        let v = CString::new(value).unwrap();
        unsafe {
            sys::mpv_set_property_string(self.handle, n.as_ptr(), v.as_ptr());
        }
    }

    pub fn set_headers(&self, headers: &std::collections::BTreeMap<String, String>) {
        let value = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join(",");
        self.set_property("http-header-fields", &value);
    }

    pub fn load(&mut self, url: &str) {
        self.loaded = false;
        self.ended = false;
        self.error = None;
        self.position = 0.0;
        self.duration = 0.0;
        let escaped = url.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = self.command(&format!("loadfile \"{escaped}\" replace"));
        self.set_paused(false);
    }

    pub fn stop(&mut self) {
        let _ = self.command("stop");
        self.loaded = false;
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.set_property("pause", if paused { "yes" } else { "no" });
    }

    pub fn toggle_pause(&mut self) {
        self.set_paused(!self.paused);
    }

    pub fn seek_absolute(&mut self, seconds: f64) {
        let seconds = seconds.max(0.0);
        let _ = self.command(&format!("seek {seconds:.3} absolute exact"));
        self.position = seconds;
    }

    pub fn seek_relative(&mut self, delta: f64) {
        let _ = self.command(&format!("seek {delta:.3} relative"));
    }

    pub fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);
        self.muted = false;
        self.set_property("mute", "no");
        self.set_property("volume", &format!("{:.1}", self.volume * 100.0));
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        self.set_property("mute", if muted { "yes" } else { "no" });
    }

    pub fn toggle_mute(&mut self) {
        self.set_muted(!self.muted);
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.clamp(0.25, 4.0);
        self.set_property("speed", &format!("{:.2}", self.speed));
    }

    pub fn set_fit(&self, fit: &str) {
        match fit {
            "cover" => {
                let _ = self.command("set video-zoom 0");
                let _ = self.command("set keepaspect-window no");
                let _ = self.command("set video-unscaled no");
            }
            "fill" => {
                let _ = self.command("set video-aspect-override 1.7778");
            }
            _ => {}
        }
    }

    fn get_double(&self, name: &str) -> Option<f64> {
        let n = CString::new(name).unwrap();
        let mut value: f64 = 0.0;
        let rc = unsafe {
            sys::mpv_get_property(
                self.handle,
                n.as_ptr(),
                sys::mpv_format_MPV_FORMAT_DOUBLE,
                &mut value as *mut f64 as *mut c_void,
            )
        };
        if rc >= 0 && value.is_finite() {
            Some(value)
        } else {
            None
        }
    }

    /// Drain mpv events (non-blocking) and refresh position/duration flags.
    pub fn pump(&mut self) {
        loop {
            let event = unsafe { sys::mpv_wait_event(self.handle, 0.0) };
            if event.is_null() {
                break;
            }
            let id = unsafe { (*event).event_id };
            if id == sys::mpv_event_id_MPV_EVENT_NONE {
                break;
            }
            if id == sys::mpv_event_id_MPV_EVENT_FILE_LOADED {
                self.loaded = true;
                self.ended = false;
            } else if id == sys::mpv_event_id_MPV_EVENT_END_FILE {
                self.ended = true;
                let data = unsafe { (*event).data as *const sys::mpv_event_end_file };
                if !data.is_null() {
                    let reason = unsafe { (*data).reason };
                    if reason == sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR {
                        let code = unsafe { (*data).error };
                        self.error = Some(sys::mpv_error_str(code as sys::mpv_error).to_owned());
                    } else if reason == sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF {
                        self.ended = true;
                    }
                }
            } else if id == sys::mpv_event_id_MPV_EVENT_SHUTDOWN {
                break;
            }
        }
        if let Some(pos) = self.get_double("time-pos") {
            self.position = pos;
        }
        if let Some(dur) = self.get_double("duration") {
            self.duration = dur;
        }
        if let Some(pause) = self.get_double("pause") {
            self.paused = pause > 0.5;
        }
    }

    /// Software-render the current frame at `width × height` (logical pixels).
    /// Returns `Some(image)` when mpv produced a new frame since the last call.
    pub fn render_frame(&mut self, width: f32, height: f32) -> Option<Arc<RenderImage>> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        unsafe {
            let flags = sys::mpv_render_context_update(self.render);
            if flags & sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME as u64 == 0 {
                return None;
            }
        }
        // Keep a sensible render budget while preserving aspect; round up to a
        // multiple of 16 so the row stride is SIMD-friendly.
        let scale = (width / 1280.0).max(height / 720.0).max(1.0);
        let w = (((width / scale).round() as u32).max(16) + 15) / 16 * 16;
        let h = ((height / scale).round().max(16.0)) as u32;
        let stride = ((w as usize * 4 + 63) / 64) * 64;
        let needed = stride * h as usize;
        if self.buffer.len() != needed {
            self.buffer = vec![0u8; needed];
        }
        self.slot = (w, h);
        let mut size = [w as c_int, h as c_int];
        let mut format = b"rgb0\0".to_vec();
        let mut stride_val: usize = stride;
        let ptr = self.buffer.as_mut_ptr() as *mut c_void;
        let mut params = [
            sys::mpv_render_param {
                type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_SIZE,
                data: size.as_mut_ptr() as *mut c_void,
            },
            sys::mpv_render_param {
                type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_FORMAT,
                data: format.as_mut_ptr() as *mut c_void,
            },
            sys::mpv_render_param {
                type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_STRIDE,
                data: &mut stride_val as *mut usize as *mut c_void,
            },
            sys::mpv_render_param {
                type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_POINTER,
                data: ptr,
            },
            sys::mpv_render_param {
                type_: 0,
                data: std::ptr::null_mut(),
            },
        ];
        let rc = unsafe { sys::mpv_render_context_render(self.render, params.as_mut_ptr()) };
        if rc < 0 {
            return None;
        }
        unsafe {
            sys::mpv_render_context_report_swap(self.render);
        }

        // Pack rows and set opaque alpha.
        let row_bytes = w as usize * 4;
        self.packed.clear();
        self.packed.reserve(row_bytes * h as usize);
        for y in 0..h as usize {
            let row = &self.buffer[y * stride..y * stride + row_bytes];
            self.packed.extend_from_slice(row);
        }
        for px in self.packed.chunks_exact_mut(4) {
            // mpv's `rgb0` is RGBA byte order; GPUI expects BGRA.
            px.swap(0, 2);
            px[3] = 255;
        }
        let buf = image::RgbaImage::from_raw(w, h, std::mem::take(&mut self.packed))?;
        let frame = Frame::new(buf);
        Some(Arc::new(RenderImage::new(smallvec::smallvec![frame])))
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        unsafe {
            if !self.render.is_null() {
                sys::mpv_render_context_free(self.render);
            }
            if !self.handle.is_null() {
                sys::mpv_terminate_destroy(self.handle);
            }
        }
    }
}

#[allow(dead_code)]
fn _quiet(_: *const c_char, _: Option<&CStr>) {}
