#[cfg(target_os = "macos")]
struct NativeDisplayRefresh {
    link: rterm_native::macos_display_link::DisplayLink,
    pulse_pending: Arc<std::sync::atomic::AtomicBool>,
    generation: Arc<std::sync::atomic::AtomicU64>,
    diagnostics: Option<DisplayRefreshDiagnostics>,
    late_admission_enabled: bool,
    reserved_target: Option<f64>,
    requested: bool,
    visible: bool,
    last_target: Option<f64>,
}

#[cfg(target_os = "macos")]
struct DisplayRefreshDiagnostics {
    window_id: u64,
    started: Instant,
    pulses: Arc<std::sync::atomic::AtomicU64>,
    arms: u64,
    coalesced_arms: u64,
    unavailable_arms: u64,
    events: u64,
    stale_events: u64,
    idle_events: u64,
    queued_redraw_events: u64,
    throttled_events: u64,
    redraw_requests: u64,
    redraw_acks: u64,
    visibility_changes: u64,
    late_frame_checks: u64,
    late_frames_admitted: u64,
    late_clock_unavailable: u64,
    reserved_events: u64,
}

#[cfg(target_os = "macos")]
impl Drop for NativeDisplayRefresh {
    fn drop(&mut self) {
        if let Some(diagnostics) = &self.diagnostics {
            use std::sync::atomic::Ordering;
            eprintln!(
                "RTERM_DISPLAY_LINK_DIAGNOSTICS={}",
                serde_json::json!({
                    "window_id": diagnostics.window_id,
                    "elapsed_ms": diagnostics.started.elapsed().as_millis(),
                    "pulses": diagnostics.pulses.load(Ordering::Relaxed),
                    "arms": diagnostics.arms,
                    "coalesced_arms": diagnostics.coalesced_arms,
                    "unavailable_arms": diagnostics.unavailable_arms,
                    "events": diagnostics.events,
                    "stale_events": diagnostics.stale_events,
                    "idle_events": diagnostics.idle_events,
                    "queued_redraw_events": diagnostics.queued_redraw_events,
                    "throttled_events": diagnostics.throttled_events,
                    "redraw_requests": diagnostics.redraw_requests,
                    "redraw_acks": diagnostics.redraw_acks,
                    "visibility_changes": diagnostics.visibility_changes,
                    "late_frame_checks": diagnostics.late_frame_checks,
                    "late_frames_admitted": diagnostics.late_frames_admitted,
                    "late_clock_unavailable": diagnostics.late_clock_unavailable,
                    "reserved_events": diagnostics.reserved_events,
                })
            );
        }
    }
}

#[cfg(target_os = "macos")]
fn display_refresh_pulse_budget(value: Option<&std::ffi::OsStr>) -> u32 {
    if value == Some(std::ffi::OsStr::new("1")) {
        3
    } else {
        1
    }
}

#[cfg(target_os = "macos")]
fn v2_redraw_early_deadline(
    last: Option<Instant>,
    now: Instant,
    interval: Duration,
) -> Option<Instant> {
    let deadline = last?.checked_add(interval)?;
    let remaining = deadline.checked_duration_since(now)?;
    (!remaining.is_zero() && remaining <= interval / 6).then_some(deadline)
}

#[cfg(target_os = "macos")]
fn v2_unqueued_early_redraw_deadline(
    queued: bool,
    last: Option<Instant>,
    now: Instant,
    interval: Duration,
) -> Option<Instant> {
    if queued {
        return None;
    }
    v2_redraw_early_deadline(last, now, interval)
}

#[cfg(target_os = "macos")]
impl NativeDisplayRefresh {
    fn install(
        window: &Window,
        proxy: EventLoopProxy<WindowUserEvent>,
        id: rterm_core::WindowId,
    ) -> Option<Self> {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        let pulse_pending = Arc::new(AtomicBool::new(false));
        let pending = Arc::clone(&pulse_pending);
        let generation = Arc::new(AtomicU64::new(0));
        let current_generation = Arc::clone(&generation);
        let diagnostics_enabled = std::env::var_os("RTERM_MACOS_DISPLAY_LINK_DIAGNOSTICS")
            .as_deref()
            == Some(std::ffi::OsStr::new("1"));
        let pulses = Arc::new(AtomicU64::new(0));
        let callback_pulses = Arc::clone(&pulses);
        let pulse_budget = display_refresh_pulse_budget(
            std::env::var_os("RTERM_MACOS_DISPLAY_LINK_BURST").as_deref(),
        );
        let late_admission_enabled = std::env::var_os("RTERM_MACOS_DISPLAY_LINK_LATE").as_deref()
            == Some(std::ffi::OsStr::new("1"));
        let link = rterm_native::macos_display_link::DisplayLink::install(
            window,
            pulse_budget,
            move |target| {
                if diagnostics_enabled {
                    callback_pulses.fetch_add(1, Ordering::Relaxed);
                }
                if !pending.swap(true, Ordering::AcqRel)
                    && proxy
                        .send_event(WindowUserEvent::DisplayRefresh {
                            window_id: id,
                            generation: current_generation.load(Ordering::Acquire),
                            target,
                        })
                        .is_err()
                {
                    pending.store(false, Ordering::Release);
                }
            },
        )?;
        Some(Self {
            link,
            pulse_pending,
            generation,
            diagnostics: diagnostics_enabled.then(|| DisplayRefreshDiagnostics {
                window_id: id.get(),
                started: Instant::now(),
                pulses,
                arms: 0,
                coalesced_arms: 0,
                unavailable_arms: 0,
                events: 0,
                stale_events: 0,
                idle_events: 0,
                queued_redraw_events: 0,
                throttled_events: 0,
                redraw_requests: 0,
                redraw_acks: 0,
                visibility_changes: 0,
                late_frame_checks: 0,
                late_frames_admitted: 0,
                late_clock_unavailable: 0,
                reserved_events: 0,
            }),
            late_admission_enabled,
            reserved_target: None,
            requested: false,
            visible: true,
            last_target: None,
        })
    }

    fn arm(&mut self, fps: usize) -> bool {
        use std::sync::atomic::Ordering;
        if !self.visible {
            if let Some(diagnostics) = &mut self.diagnostics {
                diagnostics.unavailable_arms += 1;
            }
            return false;
        }
        if self.requested || self.pulse_pending.load(Ordering::Acquire) {
            if let Some(diagnostics) = &mut self.diagnostics {
                diagnostics.coalesced_arms += 1;
            }
            return true;
        }
        let armed = self.link.arm(fps);
        if let Some(diagnostics) = &mut self.diagnostics {
            if armed {
                diagnostics.arms += 1;
            } else {
                diagnostics.unavailable_arms += 1;
            }
        }
        armed
    }
}

#[cfg(target_os = "macos")]
fn display_target_due(last: Option<f64>, target: f64, max_fps: usize) -> bool {
    if !target.is_finite() || target <= 0.0 {
        return true;
    }
    let Some(last) = last.filter(|last| *last <= target) else {
        return true;
    };
    #[allow(clippy::cast_precision_loss)]
    let interval = 1.0 / max_fps.max(1) as f64;
    // Display timestamps may differ by a few microseconds despite representing
    // adjacent refresh slots. This tolerance is far smaller than a frame.
    target - last + (interval * 0.001).min(0.00005) >= interval
}

#[cfg(target_os = "macos")]
fn display_pulse_reserved(reserved: Option<f64>, target: f64) -> bool {
    reserved.is_some_and(|slot| target >= slot - 0.100 && target <= slot + 0.00005)
}

#[cfg(target_os = "macos")]
fn late_display_target(
    last: Option<f64>,
    now: f64,
    previous: f64,
    target: f64,
    max_fps: usize,
) -> Option<f64> {
    const ADMISSION_WINDOW: f64 = 0.002;
    const MIN_DISPLAY_PERIOD: f64 = 0.002;
    const MAX_DISPLAY_PERIOD: f64 = 0.100;
    let last = last?;
    if !now.is_finite() || !previous.is_finite() || !target.is_finite() || !last.is_finite() {
        return None;
    }
    let period = target - previous;
    if !(MIN_DISPLAY_PERIOD..=MAX_DISPLAY_PERIOD).contains(&period)
        || now < previous
        || (target - now).abs() > ADMISSION_WINDOW
        || (target - last).abs() > 2.0 * period
    {
        return None;
    }

    let mut slot = if now >= target {
        target + period
    } else {
        target
    };
    // A previously requested frame reserved `last`. Only one later slot can be
    // reserved early; stale clocks never trigger a backlog of submissions.
    let epsilon = (period * 0.001).min(0.00005);
    if slot <= last + epsilon {
        slot += period;
    }
    if slot <= last + epsilon
        || slot - now > period + ADMISSION_WINDOW + epsilon
        || !display_target_due(Some(last), slot, max_fps)
    {
        return None;
    }
    Some(slot)
}

#[cfg(target_os = "macos")]
impl NativeWindowApp {
    fn v2_redraw_tolerance_active(&self) -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            std::env::var_os("RTERM_MACOS_REDRAW_TOLERANCE").as_deref()
                != Some(std::ffi::OsStr::new("0"))
        }) && self.display_refresh.is_none()
            && self.presentation_owner == PresentationOwner::GpuActive
            && self.max_fps >= 120
            && self.frame_limit.is_none()
            && self.window.is_some()
    }

    fn request_early_v2_redraw(&mut self, now: Instant) {
        if !self.v2_redraw_tolerance_active()
            || (!self.frame_needs_full_repaint && self.pending_frame_damage.is_empty())
        {
            return;
        }
        let Some(deadline) = v2_unqueued_early_redraw_deadline(
            self.cadence_redraw_queued,
            self.last_redraw_request_at,
            now,
            self.redraw_request_interval(),
        ) else {
            return;
        };
        self.last_redraw_request_at = Some(deadline);
        self.cadence_redraw_queued = true;
        if let Some(window) = &self.window {
            #[cfg(feature = "native-frame-trace")]
            rterm_runtime::frame_trace::record("redraw_early", self.runtime.terminal(), Duration::ZERO);
            window.request_redraw();
        }
    }

    fn late_runtime_admission_enabled(&self) -> bool {
        self.display_refresh
            .as_ref()
            .is_some_and(|refresh| refresh.late_admission_enabled)
    }

    fn install_display_refresh(&mut self) {
        if std::env::var_os("RTERM_MACOS_DISPLAY_LINK").as_deref()
            != Some(std::ffi::OsStr::new("1"))
        {
            return;
        }
        if let (Some(window), Some(proxy)) = (&self.window, self.event_proxy.clone()) {
            self.display_refresh =
                NativeDisplayRefresh::install(window.as_ref(), proxy, self.app_window_id);
        }
    }

    fn arm_display_refresh(&mut self) -> bool {
        let frame_limit = self.frame_limit;
        let max_fps = self.max_fps;
        let Some(refresh) = &mut self.display_refresh else {
            return false;
        };
        if frame_limit.is_some() || !refresh.arm(max_fps) {
            return false;
        }
        if !self.frame_needs_full_repaint && self.pending_frame_damage.is_empty() {
            self.frame_needs_full_repaint = true;
        }
        true
    }

    fn handle_display_refresh(&mut self, generation: u64, target: f64) {
        use std::sync::atomic::Ordering;
        let needs_redraw = self.frame_needs_full_repaint || !self.pending_frame_damage.is_empty();
        let max_fps = self.max_fps;
        let Some(refresh) = &mut self.display_refresh else {
            return;
        };
        if let Some(diagnostics) = &mut refresh.diagnostics {
            diagnostics.events += 1;
        }
        if refresh.generation.load(Ordering::Acquire) != generation {
            if let Some(diagnostics) = &mut refresh.diagnostics {
                diagnostics.stale_events += 1;
            }
            return;
        }
        refresh.pulse_pending.store(false, Ordering::Release);
        if !refresh.visible || !needs_redraw {
            if let Some(diagnostics) = &mut refresh.diagnostics {
                diagnostics.idle_events += 1;
            }
            return;
        }
        if refresh.requested {
            if let Some(diagnostics) = &mut refresh.diagnostics {
                diagnostics.queued_redraw_events += 1;
            }
            return;
        }
        let reserved = refresh.reserved_target;
        let reserved_pulse = display_pulse_reserved(reserved, target);
        if reserved_pulse && reserved.is_some_and(|slot| target >= slot - 0.00005) {
            refresh.reserved_target = None;
        } else if !reserved_pulse {
            refresh.reserved_target = None;
        }
        if reserved_pulse || !display_target_due(refresh.last_target, target, max_fps) {
            if let Some(diagnostics) = &mut refresh.diagnostics {
                diagnostics.throttled_events += 1;
                if reserved_pulse {
                    diagnostics.reserved_events += 1;
                }
            }
            if !refresh.arm(max_fps) {
                // Visibility can change between arming and the callback.
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            return;
        }
        refresh.last_target = target.is_finite().then_some(target);
        refresh.requested = true;
        if let Some(diagnostics) = &mut refresh.diagnostics {
            diagnostics.redraw_requests += 1;
        }
        self.last_redraw_request_at = Some(Instant::now());
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn admit_late_runtime_frame(&mut self) {
        let needs_redraw = self.frame_needs_full_repaint || !self.pending_frame_damage.is_empty();
        let max_fps = self.max_fps;
        let frame_limit = self.frame_limit;
        let Some(refresh) = &mut self.display_refresh else {
            return;
        };
        if !refresh.late_admission_enabled
            || !refresh.visible
            || refresh.requested
            || !needs_redraw
            || frame_limit.is_some()
        {
            return;
        }
        if let Some(diagnostics) = &mut refresh.diagnostics {
            diagnostics.late_frame_checks += 1;
        }
        let Some((now, previous, target)) = refresh.link.clock() else {
            if let Some(diagnostics) = &mut refresh.diagnostics {
                diagnostics.late_clock_unavailable += 1;
            }
            return;
        };
        let Some(slot) = late_display_target(refresh.last_target, now, previous, target, max_fps)
        else {
            return;
        };
        refresh.last_target = Some(slot);
        refresh.reserved_target = Some(slot);
        refresh.requested = true;
        if let Some(diagnostics) = &mut refresh.diagnostics {
            diagnostics.late_frames_admitted += 1;
            diagnostics.redraw_requests += 1;
        }
        self.last_redraw_request_at = Some(Instant::now());
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn acknowledge_display_redraw(&mut self) {
        if let Some(refresh) = &mut self.display_refresh {
            if refresh.requested
                && let Some(diagnostics) = &mut refresh.diagnostics
            {
                diagnostics.redraw_acks += 1;
            }
            refresh.requested = false;
        }
    }

    fn set_display_refresh_visibility(&mut self, visible: bool) {
        use std::sync::atomic::Ordering;
        if let Some(refresh) = &mut self.display_refresh {
            if let Some(diagnostics) = &mut refresh.diagnostics {
                diagnostics.visibility_changes += 1;
            }
            refresh.link.pause();
            refresh.generation.fetch_add(1, Ordering::AcqRel);
            refresh.pulse_pending.store(false, Ordering::Release);
            refresh.requested = false;
            refresh.visible = visible;
            refresh.last_target = None;
            refresh.reserved_target = None;
            if visible && (self.frame_needs_full_repaint || !self.pending_frame_damage.is_empty()) {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
        }
    }
}
