use super::*;

#[test]
fn the_earliest_scheduled_wake_up_wins() {
    let now = Instant::now();
    let earlier = now + Duration::from_millis(10);
    let later = now + Duration::from_millis(500);

    assert_eq!(earliest_instant(None, None), None);
    assert_eq!(earliest_instant(Some(earlier), None), Some(earlier));
    assert_eq!(earliest_instant(None, Some(later)), Some(later));
    assert_eq!(earliest_instant(Some(later), Some(earlier)), Some(earlier));
    assert_eq!(earliest_instant(Some(earlier), Some(later)), Some(earlier));
}

#[test]
fn default_viewport_is_used_without_saved_geometry() {
    let viewport = Geometry::default().viewport();
    assert_eq!(viewport.inner_size, Some(egui::vec2(1180.0, 760.0)));
    assert_eq!(
        viewport.min_inner_size,
        Some(egui::vec2(
            crate::settings::MIN_WINDOW_WIDTH,
            crate::settings::MIN_WINDOW_HEIGHT
        ))
    );
    assert!(viewport.icon.is_some());
    assert_eq!(viewport.position, None);
}

#[test]
fn saved_geometry_is_restored() {
    let viewport = Geometry::from(Some(WindowGeometry {
        width: 900.0,
        height: 600.0,
        x: Some(-20.0),
        y: Some(40.0),
        maximized: false,
    }))
    .viewport();
    assert_eq!(viewport.inner_size, Some(egui::vec2(900.0, 600.0)));
    assert_eq!(viewport.position, Some(egui::pos2(-20.0, 40.0)));
    assert_eq!(viewport.maximized, None);
}

#[test]
fn a_maximized_window_keeps_its_normal_size_and_position() {
    let viewport = Geometry::from(Some(WindowGeometry {
        width: 640.0,
        height: 480.0,
        x: Some(10.0),
        y: Some(20.0),
        maximized: true,
    }))
    .viewport();
    assert_eq!(viewport.inner_size, Some(egui::vec2(640.0, 480.0)));
    assert_eq!(viewport.position, Some(egui::pos2(10.0, 20.0)));
    assert_eq!(viewport.maximized, Some(true));
}
