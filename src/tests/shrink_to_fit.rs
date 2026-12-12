//! `navigation.shrink_to_fit`: going to a window too big for the usable area
//! (the output minus bars' exclusive zones and `outer_gap`) shrinks it, so no
//! bar hides its edges.

use smithay::utils::Point;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use crate::state::{NavZoom, StageWindow};

use super::client::{ClientId, LayerConfigureProps};
use super::{Fixture, adopt_last_configure, config, map_window, settle, window_by_app_id};

/// A full-width bar on `edge` reserving `tall` px, as a shell's bar does.
fn map_bar(f: &mut Fixture, id: ClientId, edge: zwlr_layer_surface_v1::Anchor, tall: u32) {
    use zwlr_layer_surface_v1::Anchor;
    let created = f
        .client(id)
        .create_layer(None, zwlr_layer_shell_v1::Layer::Top, "bar");
    let surface = created.surface.clone();
    created.set_configure_props(LayerConfigureProps {
        size: Some((0, tall)),
        anchor: Some(edge | Anchor::Left | Anchor::Right),
        exclusive_zone: Some(tall as i32),
        ..Default::default()
    });
    created.commit();
    f.roundtrip(id);
    let layer = f.client(id).layer(&surface);
    layer.set_size(1920, tall as u16);
    layer.attach_new_buffer();
    layer.ack_last_and_commit();
    f.double_roundtrip(id);
}

fn with_bars(
    shrink: bool,
) -> (
    Fixture,
    ClientId,
    wayland_client::protocol::wl_surface::WlSurface,
) {
    let mut f = Fixture::with_config(config(&format!(
        r#"
        [navigation]
        shrink_to_fit = {shrink}

        [snap]
        outer_gap = 12.0
        "#
    )));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let bars = f.add_client();
    map_bar(&mut f, bars, zwlr_layer_surface_v1::Anchor::Top, 60);
    map_bar(&mut f, bars, zwlr_layer_surface_v1::Anchor::Bottom, 60);
    let id = f.add_client();
    // Sized for the whole screen, as a window opened before the bars was.
    let surface = map_window(&mut f, id, "big", (1880, 1040));
    (f, id, surface)
}

fn go_to(f: &mut Fixture) -> StageWindow {
    let window = window_by_app_id(f, "big").unwrap();
    f.state().with_output_state(|os| {
        os.camera = Point::from((5000.0, 5000.0));
        os.camera_target = None;
        os.zoom_target = None;
        os.zoom_animation_anchor = None;
    });
    f.state().navigate_to_window(&window, NavZoom::Reset);
    StageWindow::Client(window)
}

#[test]
fn going_to_a_window_taller_than_the_space_between_the_bars_shrinks_it_inside() {
    let (mut f, id, surface) = with_bars(true);
    let usable = f.state().get_usable_area();
    assert_eq!(
        (usable.loc.y, usable.size.h),
        (60, 960),
        "precondition: the bars reserve"
    );

    let elem = go_to(&mut f);
    adopt_last_configure(&mut f, id, &surface);
    settle(&mut f);

    let rect = f.state().visual_frame_rect(&elem).unwrap();
    let camera = f.state().camera();
    let (top, bottom) = (rect.y_low - camera.y, rect.y_high - camera.y);
    let (left, right) = (rect.x_low - camera.x, rect.x_high - camera.x);
    assert!(
        top >= 60.0 + 12.0 - 1.0,
        "top edge clear of the top bar: {top}"
    );
    assert!(
        bottom <= 1020.0 - 12.0 + 1.0,
        "bottom edge clear of the bottom bar: {bottom}"
    );
    assert!(
        left >= 11.0 && right <= 1909.0,
        "and still inside the gutters across: {left}..{right}"
    );
    assert_eq!(
        rect.x_high - rect.x_low,
        1880.0,
        "a width that already fits is left alone"
    );
}

#[test]
fn without_the_option_the_window_keeps_its_size() {
    let (mut f, _id, _surface) = with_bars(false);
    let elem = go_to(&mut f);
    settle(&mut f);
    assert_eq!(f.state().requested_element_size(&elem).h, 1040);
}
