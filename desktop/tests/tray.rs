use mpx_gui::tray::{QuickEdge, QuickWindow};
use nsh_core::{
    desktop::{Display, DisplayId},
    geometry::{Bounds, Points, point, px, size},
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

#[test]
fn pinned_terminal_uses_visible_space_on_the_last_workspace_display() {
    let main = Display::new(
        DisplayId(1),
        rect(0., 0., 1600., 1000.),
        rect(0., 30., 1600., 900.),
        true,
    );
    let other = Display::new(
        DisplayId(2),
        rect(-1200., -200., 1200., 900.),
        rect(-1200., -175., 1100., 800.),
        false,
    );
    let screens = [other, main];
    let mut prefs = QuickWindow {
        width: 50,
        height: 30,
        ..Default::default()
    };
    assert!(prefs.placement(&screens, Some(DisplayId(2))).is_none());
    for (edge, x, y) in [
        (QuickEdge::Top, -925., -175.),
        (QuickEdge::Left, -1200., 105.),
        (QuickEdge::Bottom, -925., 385.),
        (QuickEdge::Right, -650., 105.),
    ] {
        prefs.edge = edge;
        let p = prefs.placement(&screens, Some(DisplayId(2))).unwrap();
        assert_eq!(p.bounds, rect(x, y, 550., 240.));
    }
    let fallback = prefs.placement(&screens, Some(DisplayId(3))).unwrap();
    assert_eq!(fallback.bounds, rect(800., 345., 800., 270.));
    prefs.primary = true;
    assert_eq!(
        prefs.placement(&screens, Some(DisplayId(2))),
        Some(fallback)
    );
}

#[test]
fn terminal_does_not_extend_beyond_a_small_display_or_force_an_invalid_placement() {
    let area = rect(0., 20., 320., 170.);
    let mut display = Display::new(DisplayId(3), area, area, false);
    let prefs = QuickWindow {
        edge: QuickEdge::Bottom,
        width: 0,
        height: 255,
        primary: true,
    };
    assert!(prefs.placement(&[], None).is_none());
    assert_eq!(
        prefs
            .placement(std::slice::from_ref(&display), None)
            .unwrap()
            .bounds,
        area
    );
    display.visible_bounds.size.width = px(f32::NAN);
    assert!(prefs.placement(&[display], None).is_none());
}
