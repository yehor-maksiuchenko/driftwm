//! `driftwm msg fit-rect`: a screen rectangle picks windows by the configured
//! rule and the view fits them whole, or fits the bare rectangle when none is
//! picked.

use driftwm::config::Action;
use smithay::utils::{Logical, Point};

use super::{Fixture, config, map_window, settle, window_by_app_id};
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

#[test]
fn a_corner_on_the_border_counts_as_the_windows_corner() {
    // The pick judges the frame the user sees, border included, not just
    // the client's content.
    let mut f = Fixture::with_config(config("[decorations]\nborder_width = 40\n"));
    spread_and_fit(&mut f);
    // Holds only the border around the left window's top-left content corner.
    let rect = to_screen(&mut f, -40.0, -40.0, 30.0, 30.0);
    let (windows, _) = fit(&mut f, rect, "corner");
    assert_eq!(windows, 1, "the border's corner is the window's corner");
}

mod drag {
    use driftwm::config::{BTN_LEFT, BTN_RIGHT};
    use smithay::utils::{Logical, Point};

    use super::super::input_backend::{
        FakeDevice, key_press, key_release, pointer_to, press, release,
    };
    use super::super::{Fixture, config, settle, window_by_app_id};
    use super::{spread_and_fit, view_center};

    const KEY_LEFTMETA: u32 = 125;

    fn bound() -> Fixture {
        let mut f =
            Fixture::with_config(config("[mouse.anywhere]\n\"mod+right\" = \"fit-rect\"\n"));
        spread_and_fit(&mut f);
        f
    }

    #[test]
    fn a_super_right_drag_shows_its_pick_then_fits_it_on_release() {
        let mut f = bound();
        let mouse = FakeDevice::mouse();
        pointer_to(&mut f, &mouse, Point::from((300.0, 200.0)));
        key_press(&mut f, KEY_LEFTMETA);
        press(&mut f, &mouse, BTN_RIGHT);
        pointer_to(&mut f, &mouse, Point::from((900.0, 700.0)));
        let picks = f
            .state()
            .fit_rect_drag
            .as_ref()
            .map(|d| d.picked().count())
            .expect("the drag draws a box");
        assert_eq!(picks, 1, "the left window's corner lies in the box");

        release(&mut f, &mouse, BTN_RIGHT);
        key_release(&mut f, KEY_LEFTMETA);
        f.pump(1);
        settle(&mut f);
        assert!(
            f.state()
                .fit_rect_drag
                .as_ref()
                .is_some_and(|d| !d.is_held()),
            "the box lets go and fades on release"
        );
        let center = view_center(&mut f);
        assert!(
            (center.x - 200.0).abs() < 2.0 && (center.y - 150.0).abs() < 2.0,
            "fits the left window, got {center:?}"
        );
    }

    #[test]
    fn a_second_press_mid_drag_starts_no_second_box() {
        let mut f = bound();
        let mouse = FakeDevice::mouse();
        let (camera, zoom) = (f.state().camera(), f.state().zoom());
        pointer_to(&mut f, &mouse, Point::from((300.0, 200.0)));
        key_press(&mut f, KEY_LEFTMETA);
        press(&mut f, &mouse, BTN_RIGHT);
        pointer_to(&mut f, &mouse, Point::from((900.0, 700.0)));
        // mod+left pans when free; mid-drag it must neither pan nor restart.
        press(&mut f, &mouse, BTN_LEFT);
        pointer_to(&mut f, &mouse, Point::from((1000.0, 800.0)));
        let start = f.state().fit_rect_drag.as_ref().map(|d| d.start);
        assert_eq!(
            start,
            Some(Point::from((300.0, 200.0))),
            "still the first box"
        );
        assert_eq!(
            (f.state().camera(), f.state().zoom()),
            (camera, zoom),
            "no pan"
        );
        release(&mut f, &mouse, BTN_LEFT);
        release(&mut f, &mouse, BTN_RIGHT);
        key_release(&mut f, KEY_LEFTMETA);
        f.pump(1);
        settle(&mut f);
        assert!(
            f.state()
                .fit_rect_drag
                .as_ref()
                .is_some_and(|d| !d.is_held())
        );
    }

    /// Super+right press and release at canvas point `at`, no drag.
    fn super_right_click(f: &mut Fixture, at: Point<f64, Logical>) {
        let mouse = FakeDevice::mouse();
        pointer_to(f, &mouse, at);
        key_press(f, KEY_LEFTMETA);
        press(f, &mouse, BTN_RIGHT);
        release(f, &mouse, BTN_RIGHT);
        key_release(f, KEY_LEFTMETA);
        f.pump(1);
        settle(f);
    }

    #[test]
    fn a_click_on_empty_canvas_fits_nothing() {
        let mut f = bound();
        let (camera, zoom) = (f.state().camera(), f.state().zoom());
        // Midway between the two windows, 3600 canvas px apart.
        super_right_click(&mut f, Point::from((2200.0, 150.0)));
        assert_eq!((f.state().camera(), f.state().zoom()), (camera, zoom));
    }

    #[test]
    fn a_click_on_a_window_goes_to_that_window() {
        let mut f = bound();
        let left = window_by_app_id(&mut f, "left").unwrap();
        let right = window_by_app_id(&mut f, "right").unwrap();
        super_right_click(&mut f, Point::from((200.0, 150.0)));
        assert_eq!(f.state().focused_window().as_ref(), Some(&left));
        assert!(f.state().window_fully_in_viewport(&left));
        assert!(
            !f.state().window_fully_in_viewport(&right),
            "only the clicked window"
        );
    }
}

mod pixels {
    use std::time::{Duration, Instant};

    use image::{Rgba, RgbaImage};
    use smithay::utils::{Physical, Point, Rectangle, Scale, Size};

    use super::super::{Fixture, config, gl};
    use crate::grabs::{FitRectDrag, Lit};

    const TOML: &str = "[background]\ntype = \"none\"\n\n[decorations]\n\
                        border_color_focused = \"#ff2020\"\ncorner_radius = 12\n";

    fn render(f: &mut Fixture, output: &smithay::output::Output) -> RgbaImage {
        let mut backend = f.state().backend.take().expect("renderer installed");
        let elements =
            crate::render::compose_frame(f.state(), backend.renderer(), output, Vec::new());
        let refs: Vec<_> = elements.iter().collect();
        let bytes = crate::render::render_elements_to_rgba(
            backend.renderer(),
            Size::<i32, Physical>::from((800, 600)),
            Scale::from(1.0),
            &refs,
        );
        f.state().backend = Some(backend);
        RgbaImage::from_raw(800, 600, bytes.unwrap()).unwrap()
    }

    fn red(p: &Rgba<u8>) -> bool {
        p[0] > 120 && p[1] < 80 && p[2] < 80
    }

    #[test]
    fn the_box_and_its_picks_draw_rounded_in_the_accent() {
        let _gl = gl::lock();
        let Some(renderer) = gl::surfaceless_renderer("fit_rect_pixels") else {
            return;
        };
        let mut f = Fixture::with_config(config(TOML));
        let output = f.add_output_scaled(1, (800, 600), 1.0);
        // Rendering caches the background and outlines per output.
        f.skip_baseline_check();
        gl::install(&mut f, renderer);
        {
            let mut os = crate::state::output_state(&output);
            os.camera = Point::from((0.0, 0.0));
            os.zoom = 1.0;
        }
        let long_ago = Instant::now() - Duration::from_secs(1);
        f.state().fit_rect_drag = Some(FitRectDrag {
            output: output.clone(),
            start: Point::from((100.0, 100.0)),
            end: Point::from((500.0, 400.0)),
            began: long_ago,
            lit: vec![Lit {
                frame: Rectangle::new((300, 250).into(), (300, 250).into()),
                radius: 40,
                since: long_ago,
                leaving: false,
            }],
            released: None,
        });
        let img = render(&mut f, &output);
        if let Ok(dir) = std::env::var("FIT_RECT_PNG") {
            img.save(format!("{dir}/fit_rect.png")).unwrap();
        }
        assert!(
            red(img.get_pixel(300, 100)),
            "the box's top edge is outlined"
        );
        assert!(
            red(img.get_pixel(450, 251)),
            "the pick's top edge is outlined"
        );
        assert!(
            !red(img.get_pixel(301, 251)),
            "the pick's corner is rounded off"
        );
        assert!(!red(img.get_pixel(700, 50)), "nothing outside");
        f.state().fit_rect_drag = None;
        gl::uninstall(&mut f);
    }
}

/// A fit-rect click, no box drawn, goes to the one window under it: focused
/// and fitted, even with a neighbour flush against it.
#[test]
fn a_click_goes_to_the_one_window_under_it() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let id = f.add_client();
    map_window(&mut f, id, "left", (1600, 900));
    map_window(&mut f, id, "right", (1600, 900));
    let left = window_by_app_id(&mut f, "left").unwrap();
    let right = window_by_app_id(&mut f, "right").unwrap();
    f.state().map_window(
        StageWindow::Client(left.clone()),
        Point::from((0, 0)),
        false,
    );
    f.state().map_window(
        StageWindow::Client(right.clone()),
        Point::from((1600, 0)),
        true,
    );
    settle(&mut f);
    f.state().execute_action(&Action::ZoomToFit);
    settle(&mut f);

    assert!(f.state().fit_rect_click(Point::from((800.0, 450.0)), 0.0));
    settle(&mut f);

    assert_eq!(f.state().focused_window().as_ref(), Some(&left));
    assert!(
        f.state().window_fully_in_viewport(&left),
        "the clicked window fits whole"
    );
    assert!(
        !f.state().window_fully_in_viewport(&right),
        "its neighbour is not fitted in"
    );
}

#[test]
fn a_click_on_empty_canvas_does_nothing() {
    let mut f = Fixture::new();
    spread_and_fit(&mut f);
    let before = (f.state().camera(), f.state().zoom());
    assert!(!f.state().fit_rect_click(Point::from((2000.0, 150.0)), 0.0));
    settle(&mut f);
    assert_eq!((f.state().camera(), f.state().zoom()), before);
}
