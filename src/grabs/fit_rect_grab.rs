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
/// shorter drag is taken for a click and fits nothing.
const MIN_SIDE_PX: f64 = 8.0;

/// The box a fit-rect drag has drawn so far, in canvas coordinates, and the
/// window frames its rule would pick. Rendered over `output` until release.
pub struct FitRectDrag {
    pub output: Output,
    pub start: Point<f64, Logical>,
    pub end: Point<f64, Logical>,
    pub picks: Vec<Rectangle<i32, Logical>>,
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
}

/// Pointer grab that drags out a fit-rect box. Only one exists at a time: the
/// binding that starts it is ignored while any grab holds the pointer, so a
/// second box can't be layered over the first.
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
            picks: Vec::new(),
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
            drag.picks = if drag.is_selection() {
                data.fit_rect_frames(rule, drag.selection())
            } else {
                Vec::new()
            };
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
            }
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, data: &mut DriftWm) {
        if data.fit_rect_drag.take().is_some() {
            data.mark_all_dirty();
        }
    }

    crate::grabs::forward_pointer_grab_methods!();
}
