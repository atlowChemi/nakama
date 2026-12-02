use super::*;

fn bounds(x: f64, y: f64, width: f64, height: f64) -> Bounds {
    Bounds {
        x,
        y,
        width,
        height,
    }
}

/// A 1512 × 982 point laptop screen with a 33 point menu bar and the Dock hidden.
fn laptop() -> Screen {
    Screen {
        frame: bounds(0.0, 0.0, 1512.0, 982.0),
        work_area: bounds(0.0, 33.0, 1512.0, 949.0),
    }
}

/// The menu bar icon at `x`, 30 points wide, as tall as the menu bar.
fn icon_at(x: f64) -> Bounds {
    bounds(x, 0.0, 30.0, 33.0)
}

#[test]
fn it_opens_six_points_under_the_menu_bar_centred_on_the_icon() {
    let placed = place(icon_at(1000.0), &laptop(), 300.0);
    assert_eq!(placed, bounds(1015.0 - WIDTH / 2.0, 39.0, WIDTH, 300.0));
}

#[test]
fn it_stays_eight_points_from_the_screen_edges() {
    let right = place(icon_at(1480.0), &laptop(), 300.0);
    assert!((right.right() - (1512.0 - EDGE)).abs() < f64::EPSILON);
    let left = place(icon_at(2.0), &laptop(), 300.0);
    assert!((left.x - EDGE).abs() < f64::EPSILON);
}

#[test]
fn its_height_follows_the_rows_up_to_640_or_the_screen_minus_40() {
    let screen = laptop();
    assert!((place(icon_at(700.0), &screen, 250.0).height - 250.0).abs() < f64::EPSILON);
    assert!((place(icon_at(700.0), &screen, 2000.0).height - MAX_HEIGHT).abs() < f64::EPSILON);
    // A short screen: 600 points tall, so 560 at most, and the work area ends lower.
    let short = Screen {
        frame: bounds(0.0, 0.0, 960.0, 600.0),
        work_area: bounds(0.0, 25.0, 960.0, 575.0),
    };
    let placed = place(bounds(500.0, 0.0, 30.0, 25.0), &short, 2000.0);
    assert!((placed.height - 560.0).abs() < f64::EPSILON);
    // A Dock along the bottom shortens the work area: the popover stops 8 points above it.
    let docked = Screen {
        frame: bounds(0.0, 0.0, 960.0, 600.0),
        work_area: bounds(0.0, 25.0, 960.0, 480.0),
    };
    let placed = place(bounds(500.0, 0.0, 30.0, 25.0), &docked, 2000.0);
    assert!((placed.bottom() - (505.0 - EDGE)).abs() < f64::EPSILON);
    // Nothing reported yet, or nothing sensible: never shorter than its header and footer.
    assert!((place(icon_at(700.0), &screen, 0.0).height - MIN_HEIGHT).abs() < f64::EPSILON);
}

#[test]
fn the_click_finds_its_display_in_physical_pixels() {
    // A Retina laptop (scale 2) at the origin, and a scale 1 display to its left.
    let displays = [
        Display {
            frame: bounds(0.0, 0.0, 3024.0, 1964.0),
            work_area: bounds(0.0, 66.0, 3024.0, 1898.0),
            scale: 2.0,
        },
        Display {
            frame: bounds(-1920.0, -100.0, 1920.0, 1080.0),
            work_area: bounds(-1920.0, -75.0, 1920.0, 1055.0),
            scale: 1.0,
        },
    ];
    // The icon on the laptop: 2000 physical pixels is 1000 points.
    let (icon, screen) = locate(bounds(2000.0, 0.0, 60.0, 66.0), &displays).unwrap();
    assert_eq!(icon, icon_at(1000.0));
    assert_eq!(screen, laptop_retina());
    // The same click on the other display's menu bar.
    let (icon, screen) = locate(bounds(-800.0, -100.0, 30.0, 25.0), &displays).unwrap();
    assert_eq!(icon, bounds(-800.0, -100.0, 30.0, 25.0));
    let placed = place(icon, &screen, 300.0);
    assert!((placed.y - (-100.0 + 25.0 + GAP)).abs() < f64::EPSILON);
    assert!(placed.x >= -1920.0 + EDGE);
    // Nowhere.
    assert_eq!(locate(bounds(9000.0, 9000.0, 10.0, 10.0), &displays), None);
}

fn laptop_retina() -> Screen {
    Screen {
        frame: bounds(0.0, 0.0, 1512.0, 982.0),
        work_area: bounds(0.0, 33.0, 1512.0, 949.0),
    }
}

#[test]
fn a_left_click_toggles_the_popover_and_a_control_click_shows_the_menu() {
    use MouseButton::{Left, Middle, Right};
    use MouseButtonState::{Down, Up};

    assert_eq!(route_click(Left, Up, false), TrayAction::TogglePopover);
    assert_eq!(route_click(Left, Up, true), TrayAction::ShowMenu);
    // The press does nothing: the release decides.
    assert_eq!(route_click(Left, Down, false), TrayAction::Nothing);
    assert_eq!(route_click(Left, Down, true), TrayAction::Nothing);
    // The item shows its menu on a right click itself.
    for state in [Down, Up] {
        for control in [false, true] {
            assert_eq!(route_click(Right, state, control), TrayAction::Nothing);
            assert_eq!(route_click(Middle, state, control), TrayAction::Nothing);
        }
    }
}

#[test]
fn clicks_on_the_icon_open_and_close_it() {
    let now = Instant::now();
    let mut visibility = Visibility::default();
    assert_eq!(visibility.toggle(now), Toggle::Show);
    assert!(visibility.is_shown());
    assert_eq!(visibility.toggle(now), Toggle::Hide);
    assert!(!visibility.is_shown());
    assert_eq!(visibility.toggle(now), Toggle::Show);
}

#[test]
fn it_hides_on_blur_only_after_it_had_focus() {
    let now = Instant::now();
    let mut visibility = Visibility::default();
    visibility.toggle(now);
    // An activation macOS refused: focus lost before it was ever gained. It stays open.
    assert!(!visibility.focus(false, now));
    assert!(visibility.is_shown());
    // Focused, then a click elsewhere: it hides.
    assert!(!visibility.focus(true, now));
    assert!(visibility.focus(false, now));
    assert!(!visibility.is_shown());
    // Focus events while hidden change nothing.
    assert!(!visibility.focus(true, now));
    assert!(!visibility.focus(false, now));
}

#[test]
fn each_opening_needs_focus_again_before_a_blur_hides_it() {
    let now = Instant::now();
    let mut visibility = Visibility::default();
    visibility.toggle(now);
    visibility.focus(true, now);
    visibility.hide();
    visibility.toggle(now + Duration::from_secs(1));
    assert!(!visibility.focus(false, now + Duration::from_secs(1)));
    assert!(visibility.is_shown());
}

#[test]
fn the_icon_click_that_took_its_focus_does_not_open_it_again() {
    let start = Instant::now();
    let mut visibility = Visibility::default();
    visibility.toggle(start);
    visibility.focus(true, start);
    // The press on the icon took the popover's focus, so it hid; the release then toggles.
    assert!(visibility.focus(false, start + Duration::from_millis(100)));
    assert_eq!(
        visibility.toggle(start + Duration::from_millis(180)),
        Toggle::Stay
    );
    assert!(!visibility.is_shown());
    // The next click opens it.
    assert_eq!(
        visibility.toggle(start + Duration::from_millis(900)),
        Toggle::Show
    );
    // A blur long before a click is another click elsewhere: the icon opens it.
    visibility.focus(true, start);
    visibility.focus(false, start + Duration::from_secs(1));
    assert_eq!(
        visibility.toggle(start + Duration::from_secs(1) + BLUR_CLICK),
        Toggle::Show
    );
}
