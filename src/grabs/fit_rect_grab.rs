use std::time::{Duration, Instant};

use smithay::{
    input::{
        SeatHandler,
        pointer::{ButtonEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle},
    },
    output::Output,
    utils::{Logical, Point, Rectangle},
};

use crate::state::{DriftWm, output_state};

/// Smallest box, in screen pixels per side, that counts as a selection. A
/// shorter drag is taken for a click, which fits the one window under it.
const MIN_SIDE_PX: f64 = 8.0;
/// A frame lighting up as the box reaches it.
pub const LIGHT_IN: Duration = Duration::from_millis(160);
/// A frame going dark as the box lets go of it.
pub const LIGHT_OUT: Duration = Duration::from_millis(120);
/// Everything fading once the button is released.
pub const RELEASE_FADE: Duration = Duration::from_millis(240);

/// A picked window frame (canvas coordinates) and when it last changed state.
pub struct Lit {
    pub frame: Rectangle<i32, Logical>,
    /// The frame's outer corner radius, canvas px.
    pub radius: i32,
    pub since: Instant,
    pub leaving: bool,
}

impl Lit {
    /// 0 when dark, 1 when fully lit, eased in between.
    pub fn level(&self, now: Instant) -> f64 {
        let span = if self.leaving { LIGHT_OUT } else { LIGHT_IN };
        let t =
            ease_out(now.saturating_duration_since(self.since).as_secs_f64() / span.as_secs_f64());
        if self.leaving { 1.0 - t } else { t }
    }

    fn settled(&self, now: Instant) -> bool {
        let span = if self.leaving { LIGHT_OUT } else { LIGHT_IN };
        now.saturating_duration_since(self.since) >= span
    }
}

/// Cubic ease-out over `t` clamped to [0, 1].
pub fn ease_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The box a fit-rect drag has drawn so far, in canvas coordinates, and the
/// window frames its rule picks, each fading in or out. Rendered over `output`
/// until it has faded after release.
pub struct FitRectDrag {
    pub output: Output,
    pub start: Point<f64, Logical>,
    pub end: Point<f64, Logical>,
    pub began: Instant,
    pub lit: Vec<Lit>,
    pub released: Option<Instant>,
}

impl FitRectDrag {
    /// The box as an integer canvas rectangle, whichever way it was dragged.
    pub fn selection(&self) -> Rectangle<i32, Logical> {
        let (x0, x1) = (self.start.x.min(self.end.x), self.start.x.max(self.end.x));
        let (y0, y1) = (self.start.y.min(self.end.y), self.start.y.max(self.end.y));
        let loc = Point::from((x0.round() as i32, y0.round() as i32));
        let far = Point::<i32, Logical>::from((x1.round() as i32, y1.round() as i32));
        Rectangle::new(loc, (far - loc).to_size())
    }

    /// Whether the box is big enough on screen to act on.
    fn is_selection(&self) -> bool {
        let zoom = output_state(&self.output).zoom;
        (self.end.x - self.start.x).abs() * zoom >= MIN_SIDE_PX
            && (self.end.y - self.start.y).abs() * zoom >= MIN_SIDE_PX
    }

    /// Frames picked now (not fading out).
    #[cfg(test)]
    pub fn picked(&self) -> impl Iterator<Item = Rectangle<i32, Logical>> + '_ {
        self.lit.iter().filter(|l| !l.leaving).map(|l| l.frame)
    }

    /// Whether the box is still held (not fading after release).
    pub fn is_held(&self) -> bool {
        self.released.is_none()
    }

    /// Light up `picks`, dimming what fell out, from `now`.
    fn set_picks(&mut self, picks: Vec<(Rectangle<i32, Logical>, i32)>, now: Instant) {
        for lit in &mut self.lit {
            let wanted = picks.iter().any(|&(frame, _)| frame == lit.frame);
            if wanted == lit.leaving {
                // Turn around from wherever the fade got to.
                let level = lit.level(now);
                lit.leaving = !wanted;
                let span = if lit.leaving { LIGHT_OUT } else { LIGHT_IN };
                let done = if lit.leaving { 1.0 - level } else { level };
                lit.since = now - span.mul_f64(inverse_ease_out(done));
            }
        }
        for (frame, radius) in picks {
            if !self.lit.iter().any(|l| l.frame == frame) {
                self.lit.push(Lit {
                    frame,
                    radius,
                    since: now,
                    leaving: false,
                });
            }
        }
        self.lit.retain(|l| !(l.leaving && l.settled(now)));
    }

    /// Opacity of the whole overlay: 1 while held, fading out after release.
    pub fn fade(&self, now: Instant) -> f64 {
        match self.released {
            None => 1.0,
            Some(at) => {
                1.0 - ease_out(
                    now.saturating_duration_since(at).as_secs_f64() / RELEASE_FADE.as_secs_f64(),
                )
            }
        }
    }

    /// Whether anything is still moving and needs another frame.
    pub fn animating(&self, now: Instant) -> bool {
        self.released.is_some()
            || now.saturating_duration_since(self.began) < LIGHT_IN
            || self.lit.iter().any(|l| !l.settled(now))
    }

    /// Faded out completely after release, ready to drop.
    pub fn finished(&self, now: Instant) -> bool {
        self.released
            .is_some_and(|at| now.saturating_duration_since(at) >= RELEASE_FADE)
    }
}

/// The `t` at which [`ease_out`] reaches `level`.
fn inverse_ease_out(level: f64) -> f64 {
    1.0 - (1.0 - level.clamp(0.0, 1.0)).cbrt()
}

impl DriftWm {
    /// Whether the fit-rect overlay on `output` still animates.
    pub fn fit_rect_animating_on(&self, output: &Output) -> bool {
        self.fit_rect_drag
            .as_ref()
            .is_some_and(|d| d.output == *output && d.animating(Instant::now()))
    }
}

/// Pointer grab that drags out a fit-rect box. Only one exists at a time: while
/// the box is held, other presses go to this grab and start no binding.
pub struct FitRectGrab {
    pub start_data: GrabStartData<DriftWm>,
}

impl FitRectGrab {
    pub fn new(data: &mut DriftWm, start_data: GrabStartData<DriftWm>, output: Output) -> Self {
        let start = start_data.location;
        data.fit_rect_drag = Some(FitRectDrag {
            output,
            start,
            end: start,
            began: Instant::now(),
            lit: Vec::new(),
            released: None,
        });
        data.mark_all_dirty();
        Self { start_data }
    }
}

impl PointerGrab<DriftWm> for FitRectGrab {
    fn motion(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        _focus: Option<(<DriftWm as SeatHandler>::PointerFocus, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        let rule = data.config.zoom_fit_rect_rule;
        if let Some(mut drag) = data.fit_rect_drag.take() {
            drag.end = event.location;
            let picks = if drag.is_selection() {
                data.fit_rect_frames(rule, drag.selection())
            } else {
                Vec::new()
            };
            drag.set_picks(picks, Instant::now());
            data.fit_rect_drag = Some(drag);
            data.mark_all_dirty();
        }
        handle.motion(data, None, event);
    }

    fn button(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if handle.current_pressed().is_empty() {
            if let Some(drag) = data.fit_rect_drag.as_ref()
                && drag.is_selection()
            {
                let selection = drag.selection();
                let (rule, padding) = (
                    data.config.zoom_fit_rect_rule,
                    data.config.zoom_fit_rect_padding,
                );
                // Deferred: the fit can exit fullscreen, which warps the
                // pointer, and pointer calls from inside a grab callback would
                // deadlock on the pointer mutex.
                data.loop_handle.insert_idle(move |data| {
                    data.fit_rect(selection, rule, padding);
                });
            } else if let Some(drag) = data.fit_rect_drag.as_ref() {
                // A click, no box: go to the one window under it.
                let (point, padding) = (drag.start, data.config.zoom_fit_rect_padding);
                data.loop_handle.insert_idle(move |data| {
                    data.fit_rect_click(point, padding);
                });
            }
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, data: &mut DriftWm) {
        // Fade out rather than vanish; the renderer drops it once faded.
        if let Some(drag) = data.fit_rect_drag.as_mut()
            && drag.released.is_none()
        {
            drag.released = Some(Instant::now());
            data.mark_all_dirty();
        }
    }

    crate::grabs::forward_pointer_grab_methods!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_lights_up_over_light_in() {
        let t0 = Instant::now();
        let lit = Lit {
            frame: Rectangle::from_size((10, 10).into()),
            radius: 0,
            since: t0,
            leaving: false,
        };
        assert_eq!(lit.level(t0), 0.0);
        assert!(
            lit.level(t0 + LIGHT_IN / 2) > 0.5,
            "eased out: past half by midway"
        );
        assert_eq!(lit.level(t0 + LIGHT_IN), 1.0);
    }

    #[test]
    fn turning_around_mid_fade_keeps_the_level() {
        let t0 = Instant::now();
        let mut lit = Lit {
            frame: Rectangle::from_size((10, 10).into()),
            radius: 0,
            since: t0,
            leaving: false,
        };
        let mid = t0 + LIGHT_IN / 3;
        let before = lit.level(mid);
        let level = lit.level(mid);
        lit.leaving = true;
        lit.since = mid - LIGHT_OUT.mul_f64(inverse_ease_out(1.0 - level));
        assert!(
            (lit.level(mid) - before).abs() < 1e-6,
            "no jump when it turns"
        );
    }
}
