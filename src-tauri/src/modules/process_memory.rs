//! Windows memory pressure and working-set management for the host and its main WebView.

/// Coalescing state for the background worker that owns the WebView memory sync.
#[cfg(target_os = "windows")]
struct SyncSlot {
    running: bool,
    rerun: bool,
}

#[cfg(target_os = "windows")]
static SYNC_SLOT: std::sync::Mutex<SyncSlot> = std::sync::Mutex::new(SyncSlot {
    running: false,
    rerun: false,
});

/// Releases the slot even when the worker unwinds, so later calls are not ignored forever.
#[cfg(target_os = "windows")]
struct SyncSlotGuard;

#[cfg(target_os = "windows")]
impl Drop for SyncSlotGuard {
    fn drop(&mut self) {
        let mut slot = SYNC_SLOT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.running = false;
    }
}

/// Lower the WebView2 memory target while the window is hidden or minimized.
/// The controller remains active for frontend timers that refresh account quotas.
///
/// This never runs on the caller's thread. Window event handlers execute on the UI
/// thread while Tauri still holds its webview manager lock, and both `with_webview`
/// and `emit_to` need that lock again — doing the work inline deadlocked the whole
/// process (frozen UI, unresponsive tray icon). The work is handed to a single
/// background worker instead, and concurrent requests are coalesced into one rerun.
#[cfg(target_os = "windows")]
pub(crate) fn sync_main_webview_memory_target<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    {
        let mut slot = SYNC_SLOT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.running {
            slot.rerun = true;
            return;
        }
        slot.running = true;
        slot.rerun = false;
    }

    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("cockpit-webview-memory".to_string())
        .spawn(move || {
            let _guard = SyncSlotGuard;
            loop {
                apply_main_webview_memory_target(&app);
                let mut slot = SYNC_SLOT
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if !slot.rerun {
                    return;
                }
                slot.rerun = false;
            }
        });

    if spawned.is_err() {
        let mut slot = SYNC_SLOT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.running = false;
        slot.rerun = false;
        super::logger::log_warn("[Memory] 无法启动 WebView 内存同步线程");
    }
}

/// Body of the sync, always executed on the background worker.
///
/// The `with_webview` closure only performs native WebView2 calls and reports the
/// visibility it observed; emitting from inside it would re-enter the webview manager
/// while the dispatch is still in progress, which is what deadlocked the UI thread.
#[cfg(target_os = "windows")]
fn apply_main_webview_memory_target<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use tauri::{Emitter, EventTarget, Manager};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, IsWindowVisible},
    };
    use windows_core::Interface;

    static LAST_VISIBLE: AtomicBool = AtomicBool::new(true);
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Ok(handle) = window.hwnd() else {
        return;
    };
    let handle = handle.0 as isize;
    // Defaults to the last reported state so a failed dispatch cannot emit a stale value.
    let observed = Arc::new(AtomicBool::new(LAST_VISIBLE.load(Ordering::Relaxed)));
    let report = Arc::clone(&observed);
    let _ = window.with_webview(move |webview| {
        // Query the native window on the WebView thread. A queued resize can be
        // processed after the user has already restored or hidden the window.
        let hwnd = HWND(handle as _);
        // SAFETY: hwnd is the native handle of the main window on this UI thread.
        let visible = unsafe { !IsIconic(hwnd).as_bool() && IsWindowVisible(hwnd).as_bool() };
        report.store(visible, Ordering::Relaxed);
        // SAFETY: Wry provides the live controller on its owning UI thread.
        unsafe {
            let (target, label) = if visible {
                (COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, "normal")
            } else {
                (COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, "low")
            };
            let Ok(webview) = webview.controller().CoreWebView2() else {
                return;
            };
            // Older installed WebView2 runtimes may not expose this interface.
            let Ok(webview) = webview.cast::<ICoreWebView2_19>() else {
                return;
            };
            let mut current = COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL;
            if webview.MemoryUsageTargetLevel(&mut current).is_ok() && current != target {
                match webview.SetMemoryUsageTargetLevel(target) {
                    Ok(()) => super::logger::log_info(&format!(
                        "[Memory] Main WebView2 memory target: {label}"
                    )),
                    Err(error) => super::logger::log_warn(&format!(
                        "[Memory] Failed to set the main WebView2 memory target: {error}"
                    )),
                }
            }
        }
    });

    let visible = observed.load(Ordering::Relaxed);
    if visible != LAST_VISIBLE.load(Ordering::Relaxed)
        && app
            .emit_to(
                EventTarget::webview_window("main"),
                "main-window-content-visibility",
                visible,
            )
            .is_ok()
    {
        LAST_VISIBLE.store(visible, Ordering::Relaxed);
    }
}

/// Defer optional work before Windows exhausts system-wide commit capacity.
#[cfg(target_os = "windows")]
pub(crate) fn background_work_allowed() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};

    static PAUSED: AtomicBool = AtomicBool::new(false);
    let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut info = PERFORMANCE_INFORMATION {
        cb: size,
        ..Default::default()
    };
    // SAFETY: info is writable and size is the exact size of the Win32 structure.
    if unsafe { GetPerformanceInfo(&mut info, size) }.is_err() || info.PageSize == 0 {
        return !PAUSED.load(Ordering::Relaxed);
    }
    let remaining = info
        .CommitLimit
        .saturating_sub(info.CommitTotal)
        .saturating_mul(info.PageSize);
    let changed = PAUSED.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |paused| {
        let next = pause_for_commit(remaining, paused);
        (next != paused).then_some(next)
    });
    match changed {
        Ok(false) => {
            super::logger::log_warn(
                "[Memory] Windows commit pressure: pausing optional background work",
            );
            false
        }
        Ok(true) => {
            super::logger::log_info(
                "[Memory] Windows commit recovered: resuming optional background work",
            );
            true
        }
        Err(paused) => !paused,
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn background_work_allowed() -> bool {
    true
}

#[cfg(target_os = "windows")]
fn pause_for_commit(remaining: usize, paused: bool) -> bool {
    const MIB: usize = 1024 * 1024;
    remaining < if paused { 512 * MIB } else { 256 * MIB }
}

/// Trim process working set when possible. Safe no-op on unsupported platforms.
pub fn trim_idle_process_memory() {
    #[cfg(target_os = "windows")]
    {
        windows_trim_working_set();
    }
    #[cfg(target_os = "macos")]
    {
        // No stable public API equivalent to EmptyWorkingSet; leave as no-op.
    }
    #[cfg(target_os = "linux")]
    {
        // Hint only — malloc_trim is glibc-specific and optional.
        // SAFETY: malloc_trim is a best-effort glibc extension.
        #[cfg(target_env = "gnu")]
        unsafe {
            extern "C" {
                fn malloc_trim(pad: usize) -> i32;
            }
            let _ = malloc_trim(0);
        }
    }
}

#[cfg(target_os = "windows")]
fn windows_trim_working_set() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: EmptyWorkingSet on current process is a documented best-effort API.
    unsafe {
        let handle = GetCurrentProcess();
        let _ = EmptyWorkingSet(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::trim_idle_process_memory;

    #[test]
    fn trim_idle_process_memory_does_not_panic() {
        trim_idle_process_memory();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn commit_pressure_pauses_and_requires_headroom_to_resume() {
        use super::pause_for_commit;

        let mib = 1024 * 1024;
        assert!(pause_for_commit(0, false));
        assert!(pause_for_commit(255 * mib, false));
        assert!(!pause_for_commit(256 * mib, false));
        assert!(pause_for_commit(300 * mib, true));
        assert!(!pause_for_commit(512 * mib, true));
    }
}
