//! RimeBridge runtime state: live JVM telemetry, session summary,
//! hot-reload skin generation counter, idle-RAM GC trigger, and in-game notices.

use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const MAX_HISTORY_SAMPLES: usize = 120;
const MAX_PENDING_NOTICES: usize = 16;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TelemetrySample {
    #[serde(default)]
    pub ts_ms: u64,
    #[serde(default)]
    pub fps: f32,
    #[serde(default)]
    pub fps_1pct_low: f32,
    #[serde(default)]
    pub fps_01pct_low: f32,
    #[serde(default)]
    pub avg_frame_ms: f32,
    #[serde(default)]
    pub max_spike_ms: f32,
    #[serde(default)]
    pub stutters_33ms: u32,
    #[serde(default)]
    pub heap_used_mb: u32,
    #[serde(default)]
    pub heap_committed_mb: u32,
    #[serde(default)]
    pub heap_max_mb: u32,
    #[serde(default)]
    pub non_heap_mb: u32,
    #[serde(default)]
    pub alloc_rate_mbs: f32,
    #[serde(default)]
    pub gc_name: String,
    #[serde(default)]
    pub gc_count_delta: u32,
    #[serde(default)]
    pub gc_pause_ms_delta: u32,
    #[serde(default)]
    pub jvm_cpu_pct: f32,
    #[serde(default)]
    pub live_threads: u32,
    #[serde(default)]
    pub gl_renderer: String,
    #[serde(default)]
    pub scene: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SessionPerfSummary {
    pub profile: String,
    pub mc_version: String,
    pub loader: String,
    pub duration_secs: u64,
    pub sample_count: u64,
    pub avg_fps: f32,
    pub avg_1pct_low: f32,
    pub avg_01pct_low: f32,
    pub peak_heap_mb: u32,
    pub heap_max_mb: u32,
    pub avg_alloc_rate_mbs: f32,
    pub total_gc_count: u64,
    pub total_gc_pause_ms: u64,
    pub total_stutters: u64,
    pub gc_name: String,
    pub gl_renderer: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InGameNotice {
    pub title: String,
    pub body: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BridgeControlReply {
    pub skin_gen: u64,
    pub gc_seq: u64,
    pub telemetry_enabled: bool,
    pub in_game_ui_enabled: bool,
    pub auto_gc_enabled: bool,
    pub interval_ms: u32,
    pub notices: Vec<InGameNotice>,
}

#[derive(Serialize, Clone, Debug)]
pub struct BridgeStatus {
    pub connected: bool,
    pub skin_gen: u64,
    pub latest: Option<TelemetrySample>,
    pub history: Vec<TelemetrySample>,
    pub last_summary: Option<SessionPerfSummary>,
}

#[derive(Default)]
struct SessionAccumulator {
    active: bool,
    profile: String,
    mc_version: String,
    loader: String,
    started_at_ms: u64,
    sample_count: u64,
    fps_sum: f64,
    low1_sum: f64,
    low01_sum: f64,
    alloc_sum: f64,
    peak_heap_mb: u32,
    heap_max_mb: u32,
    total_gc_count: u64,
    total_gc_pause_ms: u64,
    total_stutters: u64,
    gc_name: String,
    gl_renderer: String,
    renderer_saved: bool,
}

struct BridgeState {
    connected: bool,
    latest: Option<TelemetrySample>,
    history: VecDeque<TelemetrySample>,
    acc: SessionAccumulator,
    last_summary: Option<SessionPerfSummary>,
    notices: VecDeque<InGameNotice>,
}

impl Default for BridgeState {
    fn default() -> Self {
        Self {
            connected: false,
            latest: None,
            history: VecDeque::with_capacity(MAX_HISTORY_SAMPLES),
            acc: SessionAccumulator::default(),
            last_summary: None,
            notices: VecDeque::with_capacity(MAX_PENDING_NOTICES),
        }
    }
}

static SKIN_GEN: AtomicU64 = AtomicU64::new(1);
static GC_SEQ: AtomicU64 = AtomicU64::new(0);
static STATE: OnceLock<Mutex<BridgeState>> = OnceLock::new();
static APP_HANDLE: OnceLock<Mutex<Option<tauri::AppHandle>>> = OnceLock::new();

fn state() -> &'static Mutex<BridgeState> {
    STATE.get_or_init(|| Mutex::new(BridgeState::default()))
}

fn app_slot() -> &'static Mutex<Option<tauri::AppHandle>> {
    APP_HANDLE.get_or_init(|| Mutex::new(None))
}

pub fn register_app_handle(app: tauri::AppHandle) {
    if let Ok(mut g) = app_slot().lock() {
        *g = Some(app);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn current_skin_gen() -> u64 {
    SKIN_GEN.load(Ordering::SeqCst)
}

pub fn current_gc_seq() -> u64 {
    GC_SEQ.load(Ordering::SeqCst)
}

pub fn bump_skin_gen(notice_title: Option<&str>, notice_body: Option<&str>) -> u64 {
    let gen = SKIN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    if let (Some(t), Some(b)) = (notice_title, notice_body) {
        queue_notice(t, b);
    }
    gen
}

pub fn queue_notice(title: &str, body: &str) {
    if let Ok(mut st) = state().lock() {
        if st.notices.len() >= MAX_PENDING_NOTICES {
            st.notices.pop_front();
        }
        st.notices.push_back(InGameNotice {
            title: title.to_string(),
            body: body.to_string(),
        });
    }
}

pub fn reset_for_launch(profile: &str, mc_version: &str, loader: &str) {
    if let Ok(mut st) = state().lock() {
        st.connected = false;
        st.latest = None;
        st.history.clear();
        st.notices.clear();
        st.acc = SessionAccumulator {
            active: true,
            profile: profile.to_string(),
            mc_version: mc_version.to_string(),
            loader: loader.to_string(),
            started_at_ms: now_ms(),
            ..SessionAccumulator::default()
        };
    }
}

pub fn record_telemetry(mut sample: TelemetrySample) -> BridgeControlReply {
    if sample.ts_ms == 0 {
        sample.ts_ms = now_ms();
    }
    let settings = store::Settings::load();
    let has_metrics = settings.bridge_telemetry
        && (sample.heap_max_mb > 0
            || (sample.fps.is_finite() && sample.fps > 0.0)
            || sample.heap_used_mb > 0);
    let mut renderer_to_save: Option<&'static str> = None;

    let notices = if let Ok(mut st) = state().lock() {
        st.connected = true;
        if has_metrics {
            if st.acc.active {
                st.acc.sample_count += 1;
                if sample.fps.is_finite() && sample.fps >= 0.0 {
                    st.acc.fps_sum += sample.fps as f64;
                }
                if sample.fps_1pct_low.is_finite() && sample.fps_1pct_low >= 0.0 {
                    st.acc.low1_sum += sample.fps_1pct_low as f64;
                }
                if sample.fps_01pct_low.is_finite() && sample.fps_01pct_low >= 0.0 {
                    st.acc.low01_sum += sample.fps_01pct_low as f64;
                }
                if sample.alloc_rate_mbs.is_finite() && sample.alloc_rate_mbs >= 0.0 {
                    st.acc.alloc_sum += sample.alloc_rate_mbs as f64;
                }
                st.acc.peak_heap_mb = st.acc.peak_heap_mb.max(sample.heap_used_mb);
                if sample.heap_max_mb > 0 {
                    st.acc.heap_max_mb = sample.heap_max_mb;
                }
                st.acc.total_gc_count += sample.gc_count_delta as u64;
                st.acc.total_gc_pause_ms += sample.gc_pause_ms_delta as u64;
                st.acc.total_stutters += sample.stutters_33ms as u64;
                if !sample.gc_name.is_empty() {
                    st.acc.gc_name = sample.gc_name.clone();
                }
                if !sample.gl_renderer.is_empty() {
                    st.acc.gl_renderer = sample.gl_renderer.clone();
                    if !st.acc.renderer_saved {
                        st.acc.renderer_saved = true;
                        let low = sample.gl_renderer.to_ascii_lowercase();
                        if low.contains("llvmpipe")
                            || low.contains("softpipe")
                            || low.contains("swrast")
                            || low.contains("microsoft basic render")
                        {
                            renderer_to_save = Some("software");
                        } else {
                            renderer_to_save = Some("hardware");
                        }
                    }
                }
            }
            st.latest = Some(sample.clone());
            if st.history.len() >= MAX_HISTORY_SAMPLES {
                st.history.pop_front();
            }
            st.history.push_back(sample.clone());
        }
        st.notices.drain(..).collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    if let Some(kind) = renderer_to_save {
        store::Settings::update(|s| {
            s.last_renderer = Some(kind.into());
        });
    }

    if has_metrics {
        if let Ok(g) = app_slot().lock() {
            if let Some(app) = g.as_ref() {
                let _ = app.emit("bridge-telemetry", &sample);
            }
        }
    }

    BridgeControlReply {
        skin_gen: SKIN_GEN.load(Ordering::SeqCst),
        gc_seq: GC_SEQ.load(Ordering::SeqCst),
        telemetry_enabled: settings.bridge_enabled && settings.bridge_telemetry,
        in_game_ui_enabled: settings.bridge_enabled && settings.bridge_ingame_ui,
        auto_gc_enabled: settings.bridge_enabled && settings.bridge_auto_gc,
        interval_ms: settings.bridge_interval_ms.clamp(500, 2000),
        notices,
    }
}

pub fn finalize_session(app: &tauri::AppHandle) -> Option<SessionPerfSummary> {
    let summary = if let Ok(mut st) = state().lock() {
        st.connected = false;
        if st.acc.active && st.acc.sample_count > 0 {
            let n = st.acc.sample_count as f64;
            let dur = now_ms().saturating_sub(st.acc.started_at_ms) / 1000;
            let sum = SessionPerfSummary {
                profile: st.acc.profile.clone(),
                mc_version: st.acc.mc_version.clone(),
                loader: st.acc.loader.clone(),
                duration_secs: dur,
                sample_count: st.acc.sample_count,
                avg_fps: (st.acc.fps_sum / n) as f32,
                avg_1pct_low: (st.acc.low1_sum / n) as f32,
                avg_01pct_low: (st.acc.low01_sum / n) as f32,
                peak_heap_mb: st.acc.peak_heap_mb,
                heap_max_mb: st.acc.heap_max_mb,
                avg_alloc_rate_mbs: (st.acc.alloc_sum / n) as f32,
                total_gc_count: st.acc.total_gc_count,
                total_gc_pause_ms: st.acc.total_gc_pause_ms,
                total_stutters: st.acc.total_stutters,
                gc_name: st.acc.gc_name.clone(),
                gl_renderer: st.acc.gl_renderer.clone(),
            };
            st.acc.active = false;
            st.last_summary = Some(sum.clone());
            Some(sum)
        } else {
            st.acc.active = false;
            None
        }
    } else {
        None
    };

    if let Some(ref s) = summary {
        let _ = app.emit("bridge-session-summary", s);
    }
    summary
}

#[tauri::command]
pub fn get_bridge_status() -> BridgeStatus {
    if let Ok(st) = state().lock() {
        BridgeStatus {
            connected: st.connected,
            skin_gen: SKIN_GEN.load(Ordering::SeqCst),
            latest: st.latest.clone(),
            history: st.history.iter().cloned().collect(),
            last_summary: st.last_summary.clone(),
        }
    } else {
        BridgeStatus {
            connected: false,
            skin_gen: SKIN_GEN.load(Ordering::SeqCst),
            latest: None,
            history: Vec::new(),
            last_summary: None,
        }
    }
}

#[tauri::command]
pub fn bridge_trigger_gc() -> u64 {
    GC_SEQ.fetch_add(1, Ordering::SeqCst) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_accumulates_and_drains_notices() {
        reset_for_launch("TestProfile", "1.21.11", "fabric");
        let _ = record_telemetry(TelemetrySample::default());
        let st_zero = get_bridge_status();
        assert!(st_zero.connected, "heartbeat still marks bridge connected");
        assert!(
            st_zero.history.is_empty(),
            "all-zero heartbeat must not pollute telemetry history"
        );
        assert!(st_zero.latest.is_none(), "all-zero heartbeat must not set latest sample");

        let gen_before = current_skin_gen();
        let gen_after = bump_skin_gen(Some("RimeLauncher"), Some("Skin updated"));
        assert_eq!(gen_after, gen_before + 1);

        let reply = record_telemetry(TelemetrySample {
            fps: 180.0,
            fps_1pct_low: 132.0,
            fps_01pct_low: 95.0,
            heap_used_mb: 1450,
            heap_max_mb: 4096,
            alloc_rate_mbs: 62.5,
            gc_count_delta: 2,
            gc_pause_ms_delta: 14,
            stutters_33ms: 1,
            gc_name: "G1 Young Generation".into(),
            gl_renderer: "AMD Radeon RX 6600".into(),
            ..TelemetrySample::default()
        });

        assert_eq!(reply.skin_gen, gen_after);
        assert_eq!(reply.notices.len(), 1);
        assert_eq!(reply.notices[0].body, "Skin updated");

        let reply2 = record_telemetry(TelemetrySample {
            fps: 200.0,
            fps_1pct_low: 148.0,
            heap_used_mb: 1600,
            ..TelemetrySample::default()
        });
        assert!(reply2.notices.is_empty());

        let status = get_bridge_status();
        assert!(status.connected);
        assert!(status.history.len() >= 2);
        assert_eq!(status.latest.unwrap().fps, 200.0);
    }

    #[test]
    fn trigger_gc_increments_monotonically() {
        let a = bridge_trigger_gc();
        let b = bridge_trigger_gc();
        assert!(b > a);
    }
}
