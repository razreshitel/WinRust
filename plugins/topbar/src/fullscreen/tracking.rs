use super::*;

#[derive(Default)]
pub(super) enum TrackingUpdate {
    #[default]
    Keep,
    Replace,
    ClearMonitors,
}

#[derive(Default)]
pub(super) struct FgObservation {
    pub(super) monitors: Vec<RECT>,
    pub(super) tracking: TrackingUpdate,
    pub(super) remember: bool,
    #[cfg(feature = "fullscreen-diagnostics")]
    pub(super) reason: u32,
}

impl FgObservation {
    pub(super) fn fullscreen(monitors: Vec<RECT>, remember: bool) -> Self {
        Self { monitors, tracking: TrackingUpdate::Replace, remember, ..Default::default() }
    }

    #[cfg(feature = "fullscreen-diagnostics")]
    pub(super) fn reason(mut self, reason: u32) -> Self { self.reason = reason; self }

    #[cfg(not(feature = "fullscreen-diagnostics"))]
    pub(super) fn reason(self, _reason: u32) -> Self { self }

    pub(super) unsafe fn commit(self, fg: HWND) -> Vec<RECT> {
        match self.tracking {
            TrackingUpdate::Keep => {},
            TrackingUpdate::Replace => {
                FS_WND.set(fg as isize);
                FS_MON.with_borrow_mut(|v| *v = self.monitors.iter().map(|r| [r.left, r.top, r.right, r.bottom]).collect());
            },
            TrackingUpdate::ClearMonitors => FS_MON.with_borrow_mut(|v| v.clear()),
        }
        if self.remember { super::shrunk::note_fullscreen(fg); }
        self.monitors
    }
}
