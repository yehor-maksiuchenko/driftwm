//! `driftwm msg fit-rect`: a screen rectangle picks windows by the configured
//! rule and the view fits them whole, or fits the bare rectangle when none is
//! picked.

use driftwm::config::Action;
use smithay::utils::{Logical, Point};

use super::{Fixture, map_window, settle, window_by_app_id};
use crate::ipc::dispatch;
use crate::ipc::protocol::{Request, Response};
use crate::state::StageWindow;

/// Two 400x300 windows side by side with a 3600 px gap, viewed zoomed out so
/// both are on screen.
fn spread_and_fit(f: &mut Fixture) {
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let id = f.add_client();
    map_window(f, id, "left", (400, 300));
    map_window(f, id, "right", (400, 300));
    let left = window_by_app_id(f, "left").expect("left window");
    let right = window_by_app_id(f, "right").expect("right window");
    f.state()
        .map_window(StageWindow::Client(left), Point::from((0, 0)), false);
    f.state()
        .map_window(StageWindow::Client(right), Point::from((4000, 0)), true);
    settle(f);
    f.state().execute_action(&Action::ZoomToFit);
    settle(f);
}

/// A canvas rectangle (Y-down) as the screen rectangle slurp would print.
fn to_screen(f: &mut Fixture, x: f64, y: f64, w: f64, h: f64) -> (i32, i32, i32, i32) {
    let (camera, zoom) = (f.state().camera(), f.state().zoom());
    (
        ((x - camera.x) * zoom).round() as i32,
        ((y - camera.y) * zoom).round() as i32,
        (w * zoom).round() as i32,
        (h * zoom).round() as i32,
    )
}

fn fit(f: &mut Fixture, rect: (i32, i32, i32, i32), rule: &str) -> (usize, f64) {
    let (x, y, w, h) = rect;
    let reply = dispatch(
        Request::FitRect {
            x,
            y,
            w,
            h,
            rule: Some(rule.to_string()),
            padding: Some(0.0),
        },
        f.state(),
    );
    settle(f);
    match reply {
        Ok(Response::FitRect { windows, zoom }) => (windows, zoom),
        other => panic!("unexpected reply {other:?}"),
    }
}

fn view_center(f: &mut Fixture) -> Point<f64, Logical> {
    let (camera, zoom) = (f.state().camera(), f.state().zoom());
    Point::from((camera.x + 960.0 / zoom, camera.y + 540.0 / zoom))
}

#[test]
fn a_corner_in_the_box_fits_that_window_whole() {
    let mut f = Fixture::new();
    spread_and_fit(&mut f);
    // Covers only the left window's bottom-right corner.
    let rect = to_screen(&mut f, 300.0, 200.0, 300.0, 300.0);
    let (windows, _) = fit(&mut f, rect, "corner");
    assert_eq!(windows, 1);
    let center = view_center(&mut f);
    assert!(
        (center.x - 200.0).abs() < 2.0 && (center.y - 150.0).abs() < 2.0,
        "view centers on the left window, got {center:?}"
    );
}

#[test]
fn a_strip_through_both_windows_picks_by_rule() {
    let mut f = Fixture::new();
    spread_and_fit(&mut f);
    // Crosses both windows' middles without holding any of their corners.
    let strip = to_screen(&mut f, 100.0, 100.0, 4200.0, 100.0);

    let (windows, _) = fit(&mut f, strip, "corner");
    assert_eq!(windows, 0, "no corner lies in the strip");

    f.state().execute_action(&Action::ZoomToFit);
    settle(&mut f);
    let strip = to_screen(&mut f, 100.0, 100.0, 4200.0, 100.0);
    let (windows, zoom) = fit(&mut f, strip, "touch");
    assert_eq!(windows, 2, "touch picks both windows the strip crosses");
    let want = 1920.0 / 4400.0;
    assert!(
        (zoom - want).abs() < 1e-3,
        "fits the pair's 4400 px span, got {zoom}"
    );
    let center = view_center(&mut f);
    assert!(
        (center.x - 2200.0).abs() < 3.0,
        "centers on the pair, got {center:?}"
    );
}

#[test]
fn an_unknown_rule_is_refused() {
    let mut f = Fixture::new();
    spread_and_fit(&mut f);
    let reply = dispatch(
        Request::FitRect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
            rule: Some("corners".to_string()),
            padding: None,
        },
        f.state(),
    );
    assert!(reply.is_err(), "got {reply:?}");
}
