//! Comparing an area of the screen with an earlier capture of the same area.
//!
//! The question a script asks here is "is this still the picture it was?" —
//! a page that did not turn, a "Next" button that no longer does anything. It
//! is answered with the same pixel-difference measure that change detection and
//! the stability check already use ([`crate::act::frames_match`]), so a caret
//! blinking or a clock ticking inside the area does not count as a change.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::act::frames_match;
use crate::model::Region;
use crate::{Error, Mekiki, Result};

/// One capture of a screen area, held in memory to compare later.
///
/// It keeps only the greyscale pixels and the rectangle: no file is written,
/// and nothing enters the image cache. Clones share the pixels.
#[derive(Clone, Debug)]
pub struct Snapshot {
    region: Region,
    luma: Arc<[f32]>,
}

impl Snapshot {
    /// The area that was captured. Later comparisons capture this same
    /// rectangle, even if the window it came from has moved.
    pub fn region(&self) -> Region {
        self.region
    }
}

impl Mekiki {
    /// Capture `region` once and keep it for [`Mekiki::changed_since`] and
    /// [`Mekiki::wait_change`].
    pub fn snapshot(&mut self, region: Region) -> Result<Snapshot> {
        let luma = self.capture.capture_rect(region.rect)?.to_luma_f32();
        Ok(Snapshot {
            region,
            luma: luma.into(),
        })
    }

    /// Capture the snapshot's rectangle again and report whether it differs.
    ///
    /// Does not wait. "Differs" uses the change-detection thresholds
    /// ([`crate::ChangeDetection`]): more than `max_changed_ratio` of the
    /// pixels moved by more than `tolerance`.
    pub fn changed_since(&mut self, snapshot: &Snapshot) -> Result<bool> {
        let current = self
            .capture
            .capture_rect(snapshot.region.rect)?
            .to_luma_f32();
        Ok(self.differs(&snapshot.luma, &current))
    }

    /// Wait until the snapshot's rectangle settles on a picture that differs
    /// from it. `false` means it did not within `timeout`.
    ///
    /// Settling uses the stability check of [`crate::Actionability`]
    /// (`stable_frames` consecutive identical captures), so a page-turn
    /// animation has finished by the time this returns and the caller can take
    /// the next snapshot straight away.
    ///
    /// A change that settles back on the snapshot's picture — a popup fading
    /// out, a hover effect going away — is not a change: the wait goes on for
    /// the rest of the timeout. If the area is still moving when the timeout
    /// runs out, the result is whether the last capture differs from the
    /// snapshot.
    ///
    /// The change is polled at `wait_scan_interval`. Paused time does not count
    /// against the timeout, and a stop request returns [`Error::Interrupted`].
    pub fn wait_change(&mut self, snapshot: &Snapshot, timeout: Duration) -> Result<bool> {
        let rect = snapshot.region.rect;
        let interval = self.settings.wait_scan_interval;
        let cfg = self.settings.actionability;
        let mut deadline = Instant::now() + timeout;

        loop {
            // Wait for the area to leave the snapshot's picture.
            let mut previous = loop {
                deadline += self.checkpoint()?;
                let current = self.capture.capture_rect(rect)?.to_luma_f32();
                if self.differs(&snapshot.luma, &current) {
                    break current;
                }
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return Ok(false);
                };
                std::thread::sleep(left.min(interval));
            };

            // Then for it to settle.
            let mut still = 0;
            while still < cfg.stable_frames {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return Ok(self.differs(&snapshot.luma, &previous));
                };
                std::thread::sleep(left.min(cfg.stable_interval));
                deadline += self.checkpoint()?;
                let current = self.capture.capture_rect(rect)?.to_luma_f32();
                if frames_match(
                    &previous,
                    &current,
                    cfg.stable_tolerance,
                    cfg.stable_max_changed_ratio,
                ) {
                    still += 1;
                } else {
                    still = 0;
                }
                previous = current;
            }

            if self.differs(&snapshot.luma, &previous) {
                return Ok(true);
            }
            // It moved and came back to where it was: not a change.
        }
    }

    fn differs(&self, before: &[f32], after: &[f32]) -> bool {
        let cfg = self.settings.change_detection;
        !frames_match(before, after, cfg.tolerance, cfg.max_changed_ratio)
    }

    /// Honour stop and pause between captures. Returns the time spent paused,
    /// which the caller adds to its deadline.
    fn checkpoint(&self) -> Result<Duration> {
        if self.interrupt.is_stopping() {
            return Err(Error::Interrupted);
        }
        let paused = self.interrupt.wait_while_paused();
        if self.interrupt.is_stopping() {
            return Err(Error::Interrupted);
        }
        Ok(paused)
    }
}
